# -*- coding: utf-8 -*-
"""TC-X5 系列：重跑 a1..a8 / b1..b8 / 版本 c1..c8 / 终止 d1..d8 / 重试 e1..e4（X5 变体统一复用口径）"""
import time

import pytest

from conftest import (FIXTURES, import_zip, import_yaml, wait_for, next_minute_wait,
                      seed_ops, seed_prompt_client, create_job, create_workflow, node,
                      api_request, op_id_of, client_id_of, wf_id_of, job_id_of,
                      wait_terminal, db_inject)

# ---------- 源构造（X5 变体 → 数据来源映射） ----------

def setup_source(ctx, variant, slow=False):
    """构造各类来源 Run；返回 (run_id, source_kind)"""
    seed_ops(ctx, {'tc_o2_01.yaml', 'tc_o2_06.yaml', 'op_sleep3.yaml'})
    import_yaml(ctx, ctx.base, '/api/ops/import', FIXTURES + '/tc_j2/op_always_fail.yaml')
    seed_prompt_client(ctx)
    from conftest import BASH_PATH
    st, bash = ctx.api('/api/clients', 'POST', {'name': 'bash-x5', 'type': 'bash', 'binaryPath': BASH_PATH, 'exitCodeSuccess': [0]})
    if st != 200:
        bash = [c for c in ctx.api('/api/clients?pageSize=1000')[1]['items'] if c['name'] == 'bash-x5'][0]
    bash_id = bash['clientId']
    st, ops = ctx.api('/api/ops?pageSize=1000')
    opmap = {o['name']: o for o in ops['items']}

    if variant == 'op':                      # a1/c1/d1/e1: 单 OP（virtual）
        st, r = ctx.api('/api/ops/%s/execute' % opmap['op_bash_clean']['opId'], 'POST',
                        {'clientId': bash_id, 'inputs': {}, 'workspace': '/path/to/workspace'})
        return r['runId']
    if variant == 'op-fail':                 # b1: 单 OP 失败
        st, r = ctx.api('/api/ops/%s/execute' % opmap['op_always_fail']['opId'], 'POST',
                        {'clientId': bash_id, 'inputs': {}, 'workspace': '/path/to/workspace'})
        return r['runId']
    if variant == 'wf':                      # a2: 单 Workflow 成功
        wf = _import_zip(ctx, 'tc_w3/tc_w3_01.zip')
        st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST',
                        {'inputs': {}, 'workspace': '/path/to/workspace'})
        return r['runId']
    if variant == 'wf-fail':                 # b2: Workflow 失败
        wf = _import_zip(ctx, 'tc_x3/wf_tc_fail.zip')
        st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST',
                        {'inputs': {}, 'workspace': '/path/to/workspace'})
        return r['runId']
    if variant == 'wf-slow':                 # d2/d4/d6/d8: 长跑 Workflow
        wf = _import_zip(ctx, 'tc_x3/wf_tc_slow.zip')
        st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST',
                        {'inputs': {}, 'workspace': '/path/to/workspace'})
        return r['runId']
    if variant == 'op-slow':                 # d1/d3/d5/d7: 长跑 OP
        st, r = ctx.api('/api/ops/%s/execute' % opmap['op_sleep3']['opId'], 'POST',
                        {'clientId': bash_id, 'inputs': {}, 'workspace': '/path/to/workspace'})
        return r['runId']
    if variant in ('job-manual-op', 'job-manual-wf'):
        wf_id = (_import_zip(ctx, 'tc_x3/wf_tc_slow.zip') if slow else _import_zip(ctx, 'tc_w3/tc_w3_01.zip'))['workflowId']
        op_choice = opmap['op_sleep3']['opId'] if slow else opmap['op_bash_clean']['opId']
        target = ({'kind': 'op', 'opId': op_choice, 'opVersion': 1, 'clientId': bash_id}
                  if variant == 'job-manual-op' else
                  {'kind': 'workflow', 'workflowId': wf_id, 'workflowVersion': 1})
        job = create_job(ctx, 'job_%s' % variant, target, {'kind': 'manual'})
        st, r = ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
        return r['runId']
    if variant in ('job-sched-op', 'job-sched-wf'):
        wf_id = (_import_zip(ctx, 'tc_x3/wf_tc_slow.zip') if slow else _import_zip(ctx, 'tc_w3/tc_w3_01.zip'))['workflowId']
        op_choice = opmap['op_sleep3']['opId'] if slow else opmap['op_bash_clean']['opId']
        target = ({'kind': 'op', 'opId': op_choice, 'opVersion': 1, 'clientId': bash_id}
                  if variant == 'job-sched-op' else
                  {'kind': 'workflow', 'workflowId': wf_id, 'workflowVersion': 1})
        job = create_job(ctx, 'job_%s' % variant, target, {'kind': 'schedule', 'cron': '* * * * *'})
        next_minute_wait()
        wait_for(lambda: any(rr['jobId'] == job['jobId'] and rr['triggeredBy'] == 'schedule'
                             for rr in ctx.api('/api/runs')[1]['items']), timeout=9000, desc='auto run')
        mine = [rr for rr in ctx.api('/api/runs')[1]['items'] if rr['jobId'] == job['jobId']]
        mine.sort(key=lambda rr: int(rr['createdAtMs'] or 0))
        return mine[-1]['runId']
    if variant in ('job-manual-op-fail', 'job-manual-wf-fail'):
        _import_zip(ctx, 'tc_x3/wf_tc_fail.zip')   # 自足包：含 op_always_fail / op_bash_clean
        fail_id = op_id_of(ctx, 'op_always_fail')
        target = ({'kind': 'op', 'opId': fail_id, 'opVersion': 1, 'clientId': bash_id}
                  if variant == 'job-manual-op-fail' else
                  {'kind': 'workflow', 'workflowId': wf_id_of(ctx, 'wf_tc_fail'), 'workflowVersion': 1})
        job = create_job(ctx, 'job_%s' % variant, target, {'kind': 'manual'})
        st, r = ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
        return r['runId']
    if variant in ('job-sched-op-fail', 'job-sched-wf-fail'):
        _import_zip(ctx, 'tc_x3/wf_tc_fail.zip')
        fail_id = op_id_of(ctx, 'op_always_fail')
        target = ({'kind': 'op', 'opId': fail_id, 'opVersion': 1, 'clientId': bash_id}
                  if variant == 'job-sched-op-fail' else
                  {'kind': 'workflow', 'workflowId': wf_id_of(ctx, 'wf_tc_fail'), 'workflowVersion': 1})
        job = create_job(ctx, 'job_%s' % variant, target, {'kind': 'schedule', 'cron': '* * * * *'})
        next_minute_wait()
        wait_for(lambda: any(rr['jobId'] == job['jobId'] for rr in ctx.api('/api/runs')[1]['items']), timeout=9000)
        mine = [rr for rr in ctx.api('/api/runs')[1]['items'] if rr['jobId'] == job['jobId']]
        mine.sort(key=lambda rr: int(rr['createdAtMs'] or 0))
        return mine[-1]['runId']
    raise ValueError(variant)


def _import_zip(ctx, rel):
    st, wf = import_zip(ctx, ctx.base, '/api/workflows/import', FIXTURES + '/' + rel)
    assert st == 200, (rel, st, wf)
    return wf


# ---------- a 系列：成功后重跑 ----------
@pytest.mark.parametrize('variant', [
    'op', 'wf', 'job-sched-op', 'job-sched-wf', 'job-manual-op', 'job-manual-wf',
])
def test_tc_x5a_rerun(page, server, ctx, variant):
    run_id = setup_source(ctx, variant)
    body = wait_terminal(page.context, server.base, run_id)
    assert body['status'] == 'success'
    st, r = ctx.api('/api/runs/%s/rerun' % run_id, 'POST')
    assert st == 200, (st, r)
    new = wait_terminal(page.context, server.base, r['runId'])
    assert new['triggeredBy'] == 'manual'
    assert new['runId'] != run_id
    assert new['status'] == 'success'
    if variant.startswith('job'):
        assert new['jobKind'] == 'persistent'


# ---------- b 系列：失败后重跑 ----------
@pytest.mark.parametrize('variant', [
    'op-fail', 'wf-fail', 'job-manual-op-fail', 'job-manual-wf-fail',
    'job-sched-op-fail', 'job-sched-wf-fail',
])
def test_tc_x5b_rerun_failed(page, server, ctx, variant):
    run_id = setup_source(ctx, variant)
    body = wait_terminal(page.context, server.base, run_id)
    assert body['status'] == 'failed'
    st, r = ctx.api('/api/runs/%s/rerun' % run_id, 'POST')
    assert st == 200
    new = wait_terminal(page.context, server.base, r['runId'])
    assert new['triggeredBy'] == 'manual'
    assert new['status'] == 'failed'   # 未修复仍失败


# ---------- c 系列：版本更新后重跑（无版本限制、用最新版本） ----------
@pytest.mark.parametrize('variant', [
    'op', 'wf', 'job-manual-op', 'job-manual-wf', 'job-sched-op', 'job-sched-wf',
])
def test_tc_x5c_rerun_latest_version(page, server, ctx, variant):
    run_id = setup_source(ctx, variant)
    body = wait_terminal(page.context, server.base, run_id)
    assert body['status'] == 'success'
    old = ctx.api('/api/runs/%s' % run_id)[1]
    old_ver = old['target']['opVersion'] if old['target']['kind'] == 'op' else old['target']['workflowVersion']

    # 发布新版本
    if old['target']['kind'] == 'op':
        st, op = ctx.api('/api/ops/%s' % old['target']['opId'])
        ctx.api('/api/ops/%s' % old['target']['opId'], 'PUT',
                {'op': {k: op[k] for k in ('name', 'type', 'description', 'content', 'timeoutSeconds', 'inputs', 'outputs')},
                 'bumpVersion': True})
    else:
        st, wf = ctx.api('/api/workflows/%s' % old['target']['workflowId'])
        ctx.api('/api/workflows/%s' % old['target']['workflowId'], 'PUT', {'workflow': wf, 'bumpVersion': True})

    st, r = ctx.api('/api/runs/%s/rerun' % run_id, 'POST')
    assert st == 200, '重跑无版本限制'
    new = wait_terminal(page.context, server.base, r['runId'])
    new_ver = new['target']['opVersion'] if new['target']['kind'] == 'op' else new['target']['workflowVersion']
    assert new_ver == old_ver + 1, (new_ver, old_ver)   # 用最新版本
    # 原记录版本快照不变
    old_after = ctx.api('/api/runs/%s' % run_id)[1]
    old_ver2 = old_after['target']['opVersion'] if old_after['target']['kind'] == 'op' else old_after['target']['workflowVersion']
    assert old_ver2 == old_ver


# ---------- d 系列：终止 ----------
@pytest.mark.parametrize('variant,kind', [
    ('op-slow', 'op'), ('job-manual-op', 'op'), ('job-sched-op', 'op'),
    ('wf-slow', 'workflow'), ('job-manual-wf', 'workflow'), ('job-sched-wf', 'workflow'),
])
def test_tc_x5d_terminate(page, server, ctx, variant, kind):
    run_id = setup_source(ctx, variant, slow=True)
    if variant.startswith('job-sched'):
        # schedule 自动触发：等本分钟 Run 出现后取最新
        pass
    wait_for(lambda: ctx.api('/api/runs/%s/status' % run_id)[1]['status'] == 'running',
             timeout=10000, desc='run running')
    # 2. OP 运行中 → 409；Workflow → terminating
    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST')
    if kind == 'op':
        assert st == 409 and r['error']['code'] == 'RUN_NOT_TERMINABLE'
        body = wait_terminal(page.context, server.base, run_id)   # 等自然结束
        assert body['status'] == 'success'
        return
    assert st == 200
    st, s = ctx.api('/api/runs/%s/status' % run_id)
    assert s['status'] == 'terminating'
    body = wait_terminal(page.context, server.base, run_id)
    assert body['status'] == 'cancelled'
    # 后续节点不执行
    st, d = ctx.api('/api/runs/%s' % run_id)
    assert all(s0['status'] != 'success' for s0 in d['steps'][1:])   # node_b 未成功

    # 3. waiting 阶段终止 → 直接 cancelled（等效 DB 注入口径）
    run2 = 'rwait-%s' % variant
    db_inject_run_waiting(server.run_dir, run2)
    st, r = ctx.api('/api/runs/%s/terminate' % run2, 'POST')
    assert st == 200
    st, s = ctx.api('/api/runs/%s/status' % run2)
    assert s['status'] == 'cancelled'


def db_inject_run_waiting(run_dir, run_id):
    import sqlite3, os
    conn = sqlite3.connect(os.path.join(run_dir, 'data', 'data.db'))
    now = str(int(time.time() * 1000))
    conn.execute("INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)"
                 " VALUES(?,'jw','virtual',NULL,'single_op','op','ow',1,'op_wait','op_wait','{}','/w','waiting',?,?)", (run_id, now, now))
    conn.commit(); conn.close()


# ---------- e 系列：重试 ----------
def _wf_fail_run(ctx, variant_base):
    """构造含失败节点的 Workflow Run：node_ok(成功) → node_fail(失败)"""
    seed_ops(ctx, {'tc_o2_06.yaml'})   # wf_tc_fail 依赖 op_bash_clean
    wf = _import_zip(ctx, 'tc_x3/wf_tc_fail.zip')
    st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST',
                    {'inputs': {}, 'workspace': '/path/to/workspace'})
    return r['runId'], wf


@pytest.mark.parametrize('op_updated', [False, True])
@pytest.mark.parametrize('variant', ['direct', 'job-manual', 'job-sched', 'auto'])
def test_tc_x5e_retry(page, server, ctx, variant, op_updated):
    seed_ops(ctx, {'tc_o2_06.yaml'})
    st, _f = import_yaml(ctx, ctx.base, '/api/ops/import', FIXTURES + '/tc_j2/op_always_fail.yaml')
    assert st == 200, _f
    seed_prompt_client(ctx)
    from conftest import BASH_PATH
    st, bx = ctx.api('/api/clients', 'POST', {'name': 'bash-e2', 'type': 'bash', 'binaryPath': BASH_PATH, 'exitCodeSuccess': [0]})
    if st != 200:
        bx = [c for c in ctx.api('/api/clients?pageSize=1000')[1]['items'] if c['name'] == 'bash-e2'][0]
    bash_id = bx['clientId']
    fail_op_id = op_id_of(ctx, 'op_always_fail')

    wf = _import_zip(ctx, 'tc_x3/wf_tc_fail.zip')
    job = None
    if variant in ('job-manual', 'job-sched', 'auto'):
        trigger = ({'kind': 'schedule', 'cron': '* * * * *'} if variant in ('job-sched', 'auto')
                   else {'kind': 'manual'})
        job = create_job(ctx, 'job_e_%s_%s' % (variant, op_updated),
                         {'kind': 'workflow', 'workflowId': wf['workflowId'], 'workflowVersion': 1},
                         trigger)
        if variant in ('job-sched', 'auto'):
            next_minute_wait()
        else:
            ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    else:
        ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST',
                {'inputs': {}, 'workspace': '/path/to/workspace'})

    # 等待失败 Run（job 来源时 run.name = job 名；direct 时 = wf 名）
    def _failed_run():
        return next((r for r in ctx.api('/api/runs')[1]['items']
                     if r['status'] == 'failed'
                     and ((job and r['jobId'] == job['jobId']) or (not job and r['name'] == 'wf_tc_fail'))),
                    None)
    wait_for(lambda: _failed_run() is not None, timeout=15000, desc='failed run')
    old = _failed_run()

    if op_updated:
        # 发布 v2 → needsUpdate → can-retry=false
        st, op = ctx.api('/api/ops/%s' % fail_op_id)
        ctx.api('/api/ops/%s' % fail_op_id, 'PUT',
                {'op': {k: op[k] for k in ('name', 'type', 'description', 'content', 'timeoutSeconds', 'inputs', 'outputs')},
                 'bumpVersion': True})
        st, op2 = ctx.api('/api/ops/%s' % fail_op_id)   # 重取：bump 后 version+1
        st, cr = ctx.api('/api/runs/%s/can-retry' % old['runId'])
        assert cr['canRetry'] is False
        assert '需要更新' in cr['reason']
        # 修复引用（节点锁定新版本）
        st, wfd = ctx.api('/api/workflows/%s' % wf['workflowId'])
        for n in wfd['nodes']:
            if n['kind'] == 'op' and n['opId'] == fail_op_id:
                n['opVersion'] = op2['version']
        ctx.api('/api/workflows/%s' % wf['workflowId'], 'PUT', {'workflow': wfd, 'bumpVersion': False})

    # 重试
    st, cr = ctx.api('/api/runs/%s/can-retry' % old['runId'])
    assert cr['canRetry'] is True, cr
    assert cr['retryAnchors'] and cr['retryAnchors'][0]['reason'] == 'failed_no_outgoing', cr
    assert cr['retryStepIds'] == [cr['retryAnchors'][0]['stepId']], cr
    st, r = ctx.api('/api/runs/%s/retry' % old['runId'], 'POST')
    assert st == 200, (st, r)
    new = wait_terminal(page.context, server.base, r['runId'])
    assert new['triggeredBy'] == 'retry'
    assert new['retryFromRunId'] == old['runId']
    assert new['retryFromStepIds'] == cr['retryStepIds']
    # 已成功节点不重复执行：node_ok 仅旧 run 的 1 条
    st, d = ctx.api('/api/runs/%s' % r['runId'])
    ok_recs = [s for s in d['steps'] if s['stepId'] == _node_ok_id(d, wf)]
    assert len(ok_recs) == 1 and ok_recs[0]['status'] == 'success'
    # 失败节点重跑
    fail_recs = [s for s in d['steps'] if s['stepId'] == _node_fail_id(d, wf)]
    assert len(fail_recs) == 1 and fail_recs[0]['status'] == 'failed'


def _node_ok_id(d, wf):
    for s in d['steps']:
        if s['opName'] == 'op_bash_clean':
            return s['stepId']
    return None


def _node_fail_id(d, wf):
    for s in d['steps']:
        if s['opName'] == 'op_always_fail':
            return s['stepId']
    return None
