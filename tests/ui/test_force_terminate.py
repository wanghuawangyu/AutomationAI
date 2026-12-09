# -*- coding: utf-8 -*-
"""强制终止：API 契约、进程树回收与 OP 详情二次确认交互。"""
import glob
import json
import os
import shutil
import subprocess

from conftest import (client_id_of, create_op, create_workflow, node,
                      seed_clients_exec, wait_for)


def _start_sleep_op(ctx, name='op_ft_sleep', script='sleep 30'):
    return _start_script_op(ctx, name, script)


def _start_script_op(ctx, name, script, workspace='/path/to/workspace'):
    seed_clients_exec(ctx)
    bash_id = client_id_of(ctx, 'bash-build')
    op = create_op(ctx, name, 'bash', script, timeout_seconds=60)
    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                    {'clientId': bash_id, 'inputs': {}, 'workspace': workspace})
    assert st == 200, (st, r)
    run_id = r['runId']
    wait_for(lambda: ctx.api('/api/runs/%s/status' % run_id)[1]['status'] == 'running',
             timeout=10000, desc='run running')
    return run_id


def _run(ctx, run_id):
    st, body = ctx.api('/api/runs/%s' % run_id)
    assert st == 200, (st, body)
    return body


def test_ft_api_force_kills_running_op(ctx, server):
    run_id = _start_sleep_op(ctx)
    # 普通终止仍保持原口径：OP 正在运行 → 409，不杀进程
    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST')
    assert st == 409 and r['error']['code'] == 'RUN_NOT_TERMINABLE'

    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})
    assert st == 200, (st, r)

    body = _run(ctx, run_id)
    assert body['status'] == 'cancelled'
    assert body['terminatedBy'] == 'cancelled'
    step = body['steps'][0]
    assert step['status'] == 'cancelled'
    assert step['error'] == '强制终止'
    assert step['timedOut'] is False

    proc_dir = os.path.join(server.run_dir, '.ai_auto_proc')
    wait_for(lambda: not [f for f in os.listdir(proc_dir) if f.endswith('.json')]
             if os.path.isdir(proc_dir) else True,
             timeout=5000, desc='process registry cleaned')


def test_ft_api_force_preserves_partial_output_and_cleans_workspace(ctx):
    """API-FT-11/12：kill 前 stdout/stderr 回写，结果目录与 workspace 临时文件清理。"""
    run_id = _start_script_op(
        ctx, 'op_ft_partial',
        'echo partial-out\necho partial-err >&2\nsleep 30\n',
        workspace='/ft-partial-ws')

    def partial_ready():
        for d in glob.glob(os.path.join(ctx.run_dir, '.ai_auto_result-%s_*' % run_id)):
            p = os.path.join(d, 'stdout')
            if os.path.exists(p):
                with open(p, encoding='utf-8', errors='replace') as f:
                    if 'partial-out' in f.read():
                        return True
        return False

    wait_for(partial_ready, timeout=10000, desc='partial stdout written')

    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})
    assert st == 200, (st, r)
    body = _run(ctx, run_id)
    step = body['steps'][0]
    assert body['status'] == 'cancelled'
    assert 'partial-out' in (step['rawOutput'] or '')
    assert 'partial-err' in (step['error'] or '')
    assert (step['error'] or '').endswith('强制终止')

    ws = os.path.join(ctx.run_dir, 'workspaces', 'ft-partial-ws')
    wait_for(lambda: not glob.glob(os.path.join(ws, '.main-*')) and
             not glob.glob(os.path.join(ws, '.origin-*')),
             timeout=5000, desc='workspace temp files cleaned')
    wait_for(lambda: not glob.glob(os.path.join(ctx.run_dir, '.ai_auto_result-%s_*' % run_id)),
             timeout=5000, desc='result dir cleaned')


def test_ft_api_normal_execution_cleans_workspace_files(ctx):
    """REG-FT-04：正常执行结束后不残留 .main/.origin 与结果目录。"""
    run_id = _start_script_op(ctx, 'op_ft_clean', 'echo clean\n', workspace='/ft-clean-ws')
    wait_for(lambda: _run(ctx, run_id)['status'] == 'success', timeout=15000, desc='run success')
    ws = os.path.join(ctx.run_dir, 'workspaces', 'ft-clean-ws')
    wait_for(lambda: not glob.glob(os.path.join(ws, '.main-*')) and
             not glob.glob(os.path.join(ws, '.origin-*')),
             timeout=5000, desc='workspace temp files cleaned')
    wait_for(lambda: not glob.glob(os.path.join(ctx.run_dir, '.ai_auto_result-%s_*' % run_id)),
             timeout=5000, desc='result dir cleaned')


def test_ft_api_force_is_not_swallowed_by_terminating(ctx):
    run_id = _start_sleep_op(ctx, 'op_ft_sleep_t')
    # 直接把 Run 置为 terminating，模拟普通终止后的中间态（OP 普通终止本身仍返回 409）
    import sqlite3
    conn = sqlite3.connect(os.path.join(ctx.run_dir, 'data', 'data.db'), timeout=10)
    try:
        conn.execute("UPDATE job_runs SET status='terminating' WHERE run_id=?", (run_id,))
        conn.commit()
    finally:
        conn.close()
    assert _run(ctx, run_id)['status'] == 'terminating'

    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})
    assert st == 200, (st, r)
    body = _run(ctx, run_id)
    assert body['status'] == 'cancelled'
    assert body['steps'][0]['error'] == '强制终止'


def test_ft_api_force_body_validation_and_terminal(ctx):
    run_id = _start_sleep_op(ctx, 'op_ft_sleep_v')
    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': 'YES'})
    assert st == 400 and r['error']['code'] == 'VALIDATION_ERROR'
    # 非法请求不产生终止副作用
    assert _run(ctx, run_id)['status'] == 'running'

    st, _ = ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})
    assert st == 200
    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})
    assert st == 400 and r['error']['code'] == 'VALIDATION_ERROR'


def test_ft_api_workflow_parallel_kill(ctx):
    seed_clients_exec(ctx)
    bash_id = client_id_of(ctx, 'bash-build')
    o1 = create_op(ctx, 'op_ft_par_1', 'bash', 'sleep 30', timeout_seconds=60)
    o2 = create_op(ctx, 'op_ft_par_2', 'bash', 'sleep 30', timeout_seconds=60)
    sid, eid = 'n_start', 'n_end'
    wf = create_workflow(ctx, 'wf_ft_parallel', [
        node(sid, 'start', 'start'),
        node('n_op1', 'op1', 'op', opId=o1['opId'], opVersion=o1.get('version', 1), clientId=bash_id),
        node('n_op2', 'op2', 'op', opId=o2['opId'], opVersion=o2.get('version', 1), clientId=bash_id),
        node(eid, 'end', 'end'),
    ], [
        {'from': sid, 'to': 'n_op1', 'condition': 'on_success'},
        {'from': sid, 'to': 'n_op2', 'condition': 'on_success'},
        {'from': 'n_op1', 'to': eid, 'condition': 'on_success'},
        {'from': 'n_op2', 'to': eid, 'condition': 'on_success'},
    ])
    st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST',
                    {'inputs': {}, 'workspace': '/path/to/workspace'})
    assert st == 200, (st, r)
    run_id = r['runId']
    wait_for(lambda: len([s for s in _run(ctx, run_id)['steps'] if s['status'] == 'running']) == 2,
             timeout=15000, desc='two parallel ops running')

    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})
    assert st == 200, (st, r)
    body = _run(ctx, run_id)
    assert body['status'] == 'cancelled'
    running_steps = [s for s in body['steps'] if s['status'] != 'waiting']
    assert len(running_steps) == 2
    assert all(s['status'] == 'cancelled' and s['error'] == '强制终止' for s in running_steps)


def test_ft_api_kill_failure_does_not_fake_cancel(ctx):
    run_id = _start_sleep_op(ctx, 'op_ft_sleep_fail')
    proc_dir = os.path.join(ctx.run_dir, '.ai_auto_proc')
    wait_for(lambda: [f for f in os.listdir(proc_dir) if f.endswith('.json')]
             if os.path.isdir(proc_dir) else False, timeout=5000, desc='registry ready')
    meta_path = os.path.join(proc_dir, [f for f in os.listdir(proc_dir) if f.endswith('.json')][0])
    meta = json.loads(open(meta_path, encoding='utf-8').read())
    os.remove(meta_path)

    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})
    assert st == 409 and r['error']['code'] == 'FORCE_TERMINATE_FAILED', (st, r)
    failed = r['error']['details']['failedSteps']
    assert failed and failed[0]['reason'] == 'PROCESS_NOT_FOUND'
    body = _run(ctx, run_id)
    assert body['status'] == 'running'
    assert body['steps'][0]['status'] == 'running'
    # 清掉本次测试的孤儿进程
    subprocess.run([shutil.which('taskkill'), '/PID', str(meta['pid']), '/T', '/F'],
                   capture_output=True)


def test_ft_windows_grandchild_tree_and_heartbeat(ctx, server):
    """T7.6（Windows）：长 OP 派生孙进程，强制终止后父子均退出、心跳停止、注册清理。"""
    if os.name != 'nt':
        import pytest
        pytest.skip('Windows-only manual acceptance')
    seed_clients_exec(ctx)
    bash_id = client_id_of(ctx, 'bash-build')
    d = server.run_dir.replace('\\', '/')
    script = (
        'sleep 300 &\n'
        'echo $! > "%s/ft_grandchild.pid"\n'
        'echo $$ > "%s/ft_wrapper.pid"\n'
        'while true; do echo tick >> "%s/ft_heartbeat.txt"; sleep 1; done\n'
    ) % (d, d, d)
    op = create_op(ctx, 'op_ft_tree', 'bash', script, timeout_seconds=120)
    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                    {'clientId': bash_id, 'inputs': {}, 'workspace': server.run_dir})
    assert st == 200, (st, r)
    run_id = r['runId']
    wait_for(lambda: os.path.exists(os.path.join(server.run_dir, 'ft_grandchild.pid')).__bool__() and
             os.path.exists(os.path.join(server.run_dir, 'ft_heartbeat.txt')),
             timeout=15000, desc='grandchild and heartbeat ready')
    wait_for(lambda: os.path.getsize(os.path.join(server.run_dir, 'ft_heartbeat.txt')) > 0,
             timeout=5000, desc='heartbeat writing')
    child_pid = int(open(os.path.join(server.run_dir, 'ft_grandchild.pid')).read().strip())
    proc_dir = os.path.join(server.run_dir, '.ai_auto_proc')
    wait_for(lambda: [f for f in os.listdir(proc_dir) if f.endswith('.json')]
             if os.path.isdir(proc_dir) else False, timeout=5000, desc='registry ready')
    meta_path = os.path.join(proc_dir, [f for f in os.listdir(proc_dir) if f.endswith('.json')][0])
    parent_pid = json.loads(open(meta_path, encoding='utf-8').read())['pid']
    st, r = ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})
    assert st == 200, (st, r)

    def gone(pid):
        out = subprocess.run(['tasklist', '/FI', 'PID eq %d' % pid, '/NH'],
                             capture_output=True, text=True).stdout
        return str(pid) not in out

    wait_for(lambda: gone(parent_pid) and gone(child_pid), timeout=8000, desc='tree gone')
    size = os.path.getsize(os.path.join(server.run_dir, 'ft_heartbeat.txt'))
    import time
    time.sleep(2.5)
    assert os.path.getsize(os.path.join(server.run_dir, 'ft_heartbeat.txt')) == size
    body = _run(ctx, run_id)
    assert body['status'] == 'cancelled' and body['steps'][0]['error'] == '强制终止'
    wait_for(lambda: not [f for f in os.listdir(proc_dir) if f.endswith('.json')]
             if os.path.isdir(proc_dir) else True, timeout=5000, desc='registry cleaned')


def test_ft_ui_normal_terminate_sends_no_body(page, ctx):
    run_id = _start_sleep_op(ctx, 'op_ft_sleep_nobody')
    page.goto(ctx.url('index.html'))
    page.wait_for_timeout(500)
    requests = []
    page.on('request', lambda r: requests.append(r) if '/terminate' in r.url else None)
    page.on('dialog', lambda d: d.accept())
    # 模拟列表上的普通终止：目标按 Workflow 处理，实际请求仍打真实 OP Run
    page.evaluate(
        "(id) => { currentActionRunId = id; RUN_BY_ID[id] = {target:{kind:'workflow'}, steps:[]}; doTerminate(); }",
        run_id)
    wait_for(lambda: requests, timeout=5000, desc='normal terminate request')
    assert requests[0].post_data is None
    assert _run(ctx, run_id)['status'] == 'running'
    ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})


def test_ft_ui_force_cancel_sends_no_request(page, ctx):
    run_id = _start_sleep_op(ctx, 'op_ft_sleep_cancel')
    body = _run(ctx, run_id)
    step = body['steps'][0]
    page.goto(ctx.url('index.html') + '?runId=%s&stepId=%s&activationSeq=%s&retrySeq=%s'
              % (run_id, step['stepId'], step['activationSeq'], step['retrySeq']))
    wait_for(lambda: page.locator('#opActionButtons button').count() == 1, desc='terminate button')
    page.click('#opActionButtons button')
    page.click('#forceTerminateBtn')
    wait_for(lambda: page.locator('#forceTerminateModal.active').count() == 1, desc='force modal')

    requests = []
    page.on('request', lambda req: requests.append(req) if '/terminate' in req.url else None)
    page.click('#forceCancelBtn')
    wait_for(lambda: page.locator('#forceTerminateModal.active').count() == 0, desc='force modal closed')
    assert not requests
    assert page.locator('#terminateModal.active').count() == 1
    assert _run(ctx, run_id)['status'] == 'running'
    ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})


def test_ft_ui_terminating_direct_force(page, ctx):
    run_id = _start_sleep_op(ctx, 'op_ft_sleep_term')
    import sqlite3
    conn = sqlite3.connect(os.path.join(ctx.run_dir, 'data', 'data.db'), timeout=10)
    try:
        conn.execute("UPDATE job_runs SET status='terminating' WHERE run_id=?", (run_id,))
        conn.commit()
    finally:
        conn.close()

    page.goto(ctx.url('index.html'))
    page.fill('#searchInput', 'op_ft_sleep_term')
    page.wait_for_timeout(500)
    row = page.locator('tbody tr', has_text='op_ft_sleep_term').first
    row.locator('button:has-text("强制终止")').click()
    wait_for(lambda: page.locator('#forceTerminateModal.active').count() == 1, desc='direct force modal')
    assert page.locator('#terminateModal.active').count() == 0
    page.click('#forceCancelBtn')
    ctx.api('/api/runs/%s/terminate' % run_id, 'POST', {'force': True})


def test_ft_ui_op_detail_force_confirm(page, ctx):
    run_id = _start_sleep_op(ctx, 'op_ft_sleep_ui')
    body = _run(ctx, run_id)
    step = body['steps'][0]
    page.goto(ctx.url('index.html') + '?runId=%s&stepId=%s&activationSeq=%s&retrySeq=%s'
              % (run_id, step['stepId'], step['activationSeq'], step['retrySeq']))
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1, desc='op detail')
    wait_for(lambda: page.locator('#opActionButtons button').count() == 1, desc='terminate button')

    page.click('#opActionButtons button')
    wait_for(lambda: page.locator('#terminateModal.active').count() == 1, desc='terminate modal')
    assert page.locator('#normalTerminateBtn').is_disabled()
    assert page.locator('#forceTerminateBtn').inner_text() == '强制终止'
    assert page.locator('#forceTerminateBtn').evaluate(
        "el => el.getBoundingClientRect().left < document.getElementById('normalTerminateBtn').getBoundingClientRect().left")

    page.click('#forceTerminateBtn')
    wait_for(lambda: page.locator('#forceTerminateModal.active').count() == 1, desc='force modal')
    assert page.locator('#forceConfirmBtn').is_disabled()
    page.fill('#forceConfirmInput', 'yes')
    assert page.locator('#forceConfirmBtn').is_disabled()
    page.fill('#forceConfirmInput', 'YES')
    assert page.locator('#forceConfirmBtn').is_enabled()
    requests = []
    page.on('request', lambda r: requests.append(r) if '/terminate' in r.url else None)
    page.click('#forceConfirmBtn')
    assert page.locator('#forceConfirmBtn').is_disabled()
    assert requests and json.loads(requests[0].post_data) == {'force': True}

    wait_for(lambda: _run(ctx, run_id)['status'] == 'cancelled', timeout=10000, desc='cancelled')
    assert _run(ctx, run_id)['steps'][0]['error'] == '强制终止'
    wait_for(lambda: page.locator('#forceTerminateModal.active').count() == 0, desc='force modal closed')
    assert page.locator('#view-list.active').count() == 1


def test_ft_ui_force_failure_keeps_detail(page, ctx):
    run_id = _start_sleep_op(ctx, 'op_ft_sleep_uifail')
    proc_dir = os.path.join(ctx.run_dir, '.ai_auto_proc')
    wait_for(lambda: [f for f in os.listdir(proc_dir) if f.endswith('.json')]
             if os.path.isdir(proc_dir) else False, timeout=5000, desc='registry ready')
    meta_path = os.path.join(proc_dir, [f for f in os.listdir(proc_dir) if f.endswith('.json')][0])
    meta = json.loads(open(meta_path, encoding='utf-8').read())
    body = _run(ctx, run_id)
    step = body['steps'][0]
    page.goto(ctx.url('index.html') + '?runId=%s&stepId=%s&activationSeq=%s&retrySeq=%s'
              % (run_id, step['stepId'], step['activationSeq'], step['retrySeq']))
    wait_for(lambda: page.locator('#opActionButtons button').count() == 1, desc='terminate button')
    page.click('#opActionButtons button')
    page.click('#forceTerminateBtn')
    page.fill('#forceConfirmInput', 'YES')
    assert page.locator('#forceConfirmInput').input_value() == 'YES'
    assert page.locator('#forceConfirmBtn').is_enabled()
    os.remove(meta_path)
    alerts = []
    page.on('dialog', lambda d: (alerts.append(d.message), d.accept()))
    with page.expect_response(lambda r: '/terminate' in r.url, timeout=15000) as resp_info:
        page.click('#forceConfirmBtn')
    assert resp_info.value.status == 409, resp_info.value.status
    page.wait_for_timeout(500)
    assert alerts and '强制终止失败' in alerts[0]
    assert page.locator('#forceTerminateModal.active').count() == 0
    assert page.locator('#view-op-detail.active').count() == 1
    assert _run(ctx, run_id)['status'] == 'running'
    subprocess.run([shutil.which('taskkill'), '/PID', str(meta['pid']), '/T', '/F'],
                   capture_output=True)
