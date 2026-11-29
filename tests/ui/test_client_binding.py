# -*- coding: utf-8 -*-
"""CB-1..CB-4 op 节点 Client 绑定校验（执行前 400）与引擎兜底失败标记

修复：节点未绑 Client 时引擎曾静默回退为 bash 执行（python/powershell 正文被 bash 解释报语法错）。
现口径：workflow_execute / job_run 执行前校验 → 400 VALIDATION_ERROR（缺失与不存在分别提示，含节点 label）；
调度路径（绕过 handler 校验）由引擎兜底：该 step 直接 failed，绝不执行。
"""
from conftest import (create_op, create_workflow, node, seed_clients_exec,
                      wait_terminal, wait_for, next_minute_wait)


def _op(ctx, name):
    return create_op(ctx, name, 'bash', 'echo bind-test')


def _wf_nodes(op, client_id=None):
    opnode = node('n-op1', 'cb-op', 'op', opId=op['opId'], opVersion=op['version'])
    if client_id:
        opnode['clientId'] = client_id
    ns = [node('n-start', 'Start', 'start'), opnode, node('n-end', 'End', 'end')]
    edges = [{'from': 'n-start', 'to': 'n-op1'}, {'from': 'n-op1', 'to': 'n-end'}]
    return ns, edges


def test_cb1_workflow_execute_requires_client_binding(ctx):
    """CB-1 未绑 Client 的 op 节点 → execute 400，错误含节点 label"""
    op = _op(ctx, 'cb_op1')
    ns, edges = _wf_nodes(op)
    wf = create_workflow(ctx, 'cb_wf_unbound', ns, edges)
    st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST', {'inputs': {}, 'workspace': '/w'})
    assert st == 400 and r['error']['code'] == 'VALIDATION_ERROR', (st, r)
    assert '未绑定 Client' in r['error']['message'] and 'cb-op' in r['error']['message'], r


def test_cb2_workflow_execute_unknown_client_400(ctx):
    """CB-2 绑定了不存在的 Client → execute 400"""
    op = _op(ctx, 'cb_op2')
    ns, edges = _wf_nodes(op, client_id='deadbeefdeadbeefdeadbeefdeadbeef')
    wf = create_workflow(ctx, 'cb_wf_unknown', ns, edges)
    st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST', {'inputs': {}, 'workspace': '/w'})
    assert st == 400 and 'Client 不存在' in r['error']['message'], (st, r)


def test_cb3_job_run_workflow_unbound_400(ctx):
    """CB-3 job 手动运行未绑定的 workflow → 400（不产生运行记录）"""
    seed_clients_exec(ctx)
    op = _op(ctx, 'cb_op3')
    ns, edges = _wf_nodes(op)   # 未绑定
    wf = create_workflow(ctx, 'cb_wf_job', ns, edges)
    st, job = ctx.api('/api/jobs', 'POST', {
        'name': 'cb_job', 'description': '',
        'target': {'kind': 'workflow', 'workflowId': wf['workflowId'], 'workflowVersion': wf['version']},
        'workspace': '/w', 'inputs': {}, 'trigger': {'kind': 'manual'},
        'concurrency': 'skip', 'enabled': True})
    assert st == 200, (st, job)
    st, r = ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    assert st == 400 and '未绑定 Client' in r['error']['message'], (st, r)
    st, runs = ctx.api('/api/runs')
    assert not [x for x in runs['items'] if x['jobId'] == job['jobId']], '不应产生运行记录'


def test_cb4_schedule_unbound_engine_fails_step(page, server, ctx):
    """CB-4 cron 调度路径（绕过 handler 校验）→ 引擎兜底：step failed、run failed，不执行 bash"""
    seed_clients_exec(ctx)
    op = _op(ctx, 'cb_op4')
    ns, edges = _wf_nodes(op)   # 未绑定
    wf = create_workflow(ctx, 'cb_wf_sched', ns, edges)
    st, job = ctx.api('/api/jobs', 'POST', {
        'name': 'cb_job_sched', 'description': '',
        'target': {'kind': 'workflow', 'workflowId': wf['workflowId'], 'workflowVersion': wf['version']},
        'workspace': '/w', 'inputs': {}, 'trigger': {'kind': 'schedule', 'cron': '* * * * *'},
        'concurrency': 'skip', 'enabled': True})
    assert st == 200, (st, job)
    next_minute_wait()
    wait_for(lambda: any(rr['jobId'] == job['jobId'] for rr in ctx.api('/api/runs')[1]['items']), desc='scheduled run')
    run = [rr for rr in ctx.api('/api/runs')[1]['items'] if rr['jobId'] == job['jobId']][0]
    body = wait_terminal(page.context, server.base, run['runId'])
    assert body['status'] == 'failed', body
    st, d = ctx.api('/api/runs/%s' % run['runId'])
    step = d['steps'][-1]
    assert step['status'] == 'failed' and '未绑定 Client' in (step['error'] or ''), step
