# -*- coding: utf-8 -*-
"""TC-X1 OP 版本级联 / TC-X2a..d 执行 OP / TC-X3 执行 Workflow / TC-X4a·b·c Job 执行"""
import os
import time

import pytest

from conftest import (FIXTURES, import_zip, rows_text, rows_text_runs, wait_for, next_minute_wait,
                      seed_ops, seed_prompt_client, create_job, create_workflow, node,
                      api_request, op_id_of, client_id_of, wf_id_of, job_id_of,
                      wait_terminal)


def test_tc_x1_version_cascade(page, server, ctx):
    seed_ops(ctx, {'tc_o2_01.yaml'})
    seed_prompt_client(ctx)
    st, wf = import_zip(ctx, ctx.base, '/api/workflows/import', FIXTURES + '/tc_w3/tc_w3_01.zip')
    assert st == 200
    cid = client_id_of(ctx, 'Claude Code')
    job = create_job(ctx, 'job_x1', {'kind': 'workflow', 'workflowId': wf['workflowId'], 'workflowVersion': 1},
                     {'kind': 'manual'})
    op_id = op_id_of(ctx, 'op_prompt_review')

    # 2.1 对照：不升版本 → 无级联
    st, op = ctx.api('/api/ops/%s' % op_id)
    ctx.api('/api/ops/%s' % op_id, 'PUT', {'op': {k: op[k] for k in ('name', 'type', 'description', 'content', 'timeoutSeconds', 'inputs', 'outputs')}, 'bumpVersion': False})
    st, nu = ctx.api('/api/workflows/%s/needs-update' % wf['workflowId'])
    assert nu['needsUpdate'] is False

    # 2. 升版 v2 → v2
    ctx.api('/api/ops/%s' % op_id, 'PUT', {'op': op, 'bumpVersion': True})
    st, op2 = ctx.api('/api/ops/%s' % op_id)
    assert op2['version'] == 2

    # 3. Workflow needsUpdate
    st, nu = ctx.api('/api/workflows/%s/needs-update' % wf['workflowId'])
    assert nu['needsUpdate'] is True
    assert nu['outdatedNodes'] == [n['workflowNodeId'] for n in wf['nodes'] if n['kind'] == 'op']

    # 4. UI：列表标记「需要更新」
    page.goto(server.url('workflow.html'))
    wait_for(lambda: '需要更新' in page.locator('tbody tr', has_text='wf_deploy_prod').first.inner_text())
    # 展开画布 → 受影响节点 ⚠
    page.locator('tbody tr', has_text='wf_deploy_prod').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible .dag-node.outdated').count() == 1)

    # 5. Job needsUpdate 级联
    st, jnu = ctx.api('/api/jobs/%s/needs-update' % job['jobId'])
    assert jnu['needsUpdate'] is True
    page.goto(server.url('job.html'))
    wait_for(lambda: '需要更新' in page.locator('tbody tr', has_text='job_x1').first.inner_text())

    # 6. 修复路径：Workflow 节点锁定新版本 → 已同步；Job 重存 → 已同步可运行
    st, wfd = ctx.api('/api/workflows/%s' % wf['workflowId'])
    for n in wfd['nodes']:
        if n['kind'] == 'op':
            n['opVersion'] = 2
    ctx.api('/api/workflows/%s' % wf['workflowId'], 'PUT', {'workflow': wfd, 'bumpVersion': False})
    st, nu = ctx.api('/api/workflows/%s/needs-update' % wf['workflowId'])
    assert nu['needsUpdate'] is False
    # Job 修复：target.workflowVersion 重存
    st, jd = ctx.api('/api/jobs/%s' % job['jobId'])
    jd['target']['workflowVersion'] = wf['version']
    ctx.api('/api/jobs/%s' % job['jobId'], 'PUT', {'job': jd, 'bumpVersion': False})
    st, jnu = ctx.api('/api/jobs/%s/needs-update' % job['jobId'])
    assert jnu['needsUpdate'] is False
    st, r = ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    assert st == 200
    wait_terminal(page.context, server.base, r['runId'])


@pytest.mark.parametrize('ctype', ['prompt', 'bash', 'python', 'powershell'])
def test_tc_x2_execute_op(page, server, ctx, ctype):
    seed_ops(ctx, {'tc_o2_01.yaml', 'tc_o2_06.yaml', 'tc_o2_08.yaml', 'tc_o2_10.yaml'})
    seed_prompt_client(ctx)
    from conftest import BASH_PATH, PY_PATH, PS_PATH
    binmap = {'bash': BASH_PATH, 'python': PY_PATH, 'powershell': PS_PATH}
    if ctype == 'prompt':
        client = seed_prompt_client(ctx, 'cc-x2')
        op_name = 'op_prompt_review'
    else:
        st, client = ctx.api('/api/clients', 'POST', {'name': 'c-x2-%s' % ctype, 'type': ctype,
                                                      'binaryPath': binmap[ctype], 'exitCodeSuccess': [0]})
        assert st == 200
        op_name = {'bash': 'op_bash_clean', 'python': 'op_python_report', 'powershell': 'op_ps_restart'}[ctype]
    st, r = ctx.api('/api/ops?pageSize=1000')
    op = [o for o in r['items'] if o['name'] == op_name][0]
    st, op_detail = ctx.api('/api/ops/' + op['opId'])
    other_type = 'bash' if ctype != 'bash' else 'prompt'

    # 1. UI 执行对话框 Client 下拉按类型过滤（11 个 OP 跨 2 页 → 先切 pageSize=50）
    page.goto(server.url('op.html'))
    page.locator('#pageSize').first.select_option('50')
    wait_for(lambda: any(op_name in t for t in rows_text(page)))
    page.locator('tbody tr', has_text=op_name).first.locator('button:has-text("执行")').click()
    wait_for(lambda: page.locator('#execClientSelect').count() > 0)
    labels = page.evaluate("[...document.getElementById('execClientSelect').options].map(o=>o.text)")
    exp_names = [c['name'] for c in ctx.api('/api/clients?pageSize=1000')[1]['items'] if c['type'] == ctype]
    for l in labels:
        got = [c for c in ctx.api('/api/clients?pageSize=1000')[1]['items'] if c['name'] == l][0]
        assert got['type'] == ctype, (l, got['type'])
    # 填 required 入参 + 工作区
    if ctype == 'prompt':
        page.fill('#execInputs input[data-name="code"]', 'x2-code')
    page.fill('#execWorkspace', '/path/to/workspace')

    # 1.1 接口层：不匹配 clientId → 400 CLIENT_TYPE_MISMATCH
    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                    {'clientId': 'deadbeefdeadbeefdeadbeefdeadbeef', 'inputs': {}, 'workspace': '/tmp'})
    assert st in (400, 404)
    # 用错类型 Client 更精确：创建 opposite type client
    st, wrong = ctx.api('/api/clients', 'POST', {'name': 'wrong-%s' % ctype, 'type': other_type,
                                                 'binaryPath': 'C:/x.exe', 'command': 'x', 'inputMode': 'stdin',
                                                 'exitCodeSuccess': [0]})
    assert st == 200
    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                    {'clientId': wrong['clientId'], 'inputs': {}, 'workspace': '/tmp'})
    assert st == 400 and r['error']['code'] == 'CLIENT_TYPE_MISMATCH', (st, r)

    # 2. UI 执行 → 跳转运行历史
    page.locator('#execClientSelect').select_option(label=client['name'])
    page.click('#view-execute button:has-text("执行")')   # 打开二次确认
    wait_for(lambda: page.locator('#confirmModal').is_visible())
    page.click('#confirmModal button:has-text("确认执行")')
    page.wait_for_url('**/index.html', timeout=6000)
    # 3. 运行历史进入详情
    st, runs = ctx.api('/api/runs')
    run = [r0 for r0 in runs['items'] if r0['target']['name'] == op_name and r0['triggeredBy'] == 'single_op'][0]
    assert run['jobKind'] == 'virtual'
    body = wait_terminal(page.context, server.base, run['runId'])
    assert body['status'] == 'success'
    # 详情断言（UI）
    page.reload()
    wait_for(lambda: any(op_name in t for t in rows_text_runs(page)))
    page.locator('tbody tr', has_text=op_name).first.locator('a.run-name').click()
    wait_for(lambda: '执行详情' in page.locator('#view-op-detail').inner_text() and
             page.locator('#view-op-detail').is_visible())
    # 正文默认折叠，断言内容前先展开
    page.locator('#opBodyToggleIcon').click()
    wait_for(lambda: page.locator('#opBodyBlock').is_visible())
    detail = page.locator('#view-op-detail').inner_text()
    assert op_detail['content'] in detail                  # 正文快照
    assert page.locator('#opHistorySelect').count() == 1
    # 执行历史下拉：默认选最后一条
    sel_count = page.evaluate("document.getElementById('opHistorySelect').options.length")
    assert sel_count == 1
    # 出参（按 OP.outputs 解析）
    st, detail = ctx.api('/api/runs/%s' % run['runId'])
    step = detail['steps'][-1]
    exp_out_keys = {o['name'] for o in op_detail['outputs']}
    assert exp_out_keys <= set((step['outputs'] or {}).keys()), (step['outputs'], exp_out_keys)


def test_tc_x3_execute_workflow(page, server, ctx):
    seed_prompt_client(ctx)
    st, wf = import_zip(ctx, ctx.base, '/api/workflows/import', FIXTURES + '/tc_x3/tc_x3_multi.zip')
    assert st == 200, (st, wf)
    page.goto(server.url('workflow.html'))
    wait_for(lambda: any('wf_tc_x3_multi' in t for t in rows_text(page)))
    page.on('dialog', lambda d: d.accept())

    # 1~2. 执行（无 required 入参）→ 跳转运行历史
    page.locator('tbody tr', has_text='wf_tc_x3_multi').first.locator('button:has-text("执行")').click()
    page.fill('#view-execute input[type=text]', '/path/to/workspace')
    page.click('#view-execute button:has-text("执行")')
    wait_for(lambda: page.locator('#confirmModal').is_visible())
    page.click('#confirmModal button:has-text("确认执行")')
    page.wait_for_url('**/index.html', timeout=6000)

    st, runs = ctx.api('/api/runs')
    run = [r0 for r0 in runs['items'] if r0['name'] == 'wf_tc_x3_multi'][0]
    body = wait_terminal(page.context, server.base, run['runId'])
    assert body['status'] == 'success'

    # 3. Workflow 执行详情：只读画布按结果着色
    page.reload()
    wait_for(lambda: any('wf_tc_x3_multi' in t for t in rows_text_runs(page)))
    page.locator('tbody tr', has_text='wf_tc_x3_multi').first.locator('a.run-name').click()
    wait_for(lambda: page.locator('#view-wf-detail').is_visible())
    assert page.locator('#view-wf-detail .dag-node.st-success').count() >= 3
    assert page.locator('#view-wf-detail .node-panel').count() == 0   # 无右侧面板
    # 入参/出参：与 OP 执行详情统一为 section + 两列 kv 表格；入参默认折叠
    assert page.locator('#wfInputSection').get_attribute('class').find('is-collapsed') >= 0
    assert page.locator('#wfInputSection .section-body').is_hidden()
    assert page.locator('#wfInputToggleIcon').inner_text().strip() == '▶'
    assert page.locator('#wfInputSection table thead').count() == 0
    assert page.locator('#wfOutputSection table thead').count() == 0
    assert page.locator('#wfOutputSection').is_visible()
    page.locator('#wfInputSection .section-title-toggle').click()
    wait_for(lambda: page.locator('#wfDetailInputs').is_visible())
    assert page.locator('#wfInputToggleIcon').inner_text().strip() == '▼'

    # 4. 点击 OP 节点下钻（触发=Workflow）
    page.locator('#view-wf-detail .dag-node', has_text='op_bash_clean').click()
    wait_for(lambda: page.locator('#view-op-detail').is_visible())
    assert 'Workflow' in page.locator('#opInfoTrigger').inner_text()
    # 节点点击后 URL 同步到该节点及当前执行记录
    q = page.evaluate("Object.fromEntries(new URLSearchParams(location.search))")
    assert q['runId'] == run['runId']
    assert q['stepId'] in [s['stepId'] for s in body['steps']]
    assert any(str(s['activationSeq']) == q['activationSeq'] and str(s['retrySeq']) == q['retrySeq']
               for s in body['steps'] if s['stepId'] == q['stepId'])

    # 5. needsUpdate → 409
    st, opid = None, [o for o in ctx.api('/api/ops?pageSize=1000')[1]['items'] if o['name'] == 'op_prompt_review'][0]
    st, op_def = ctx.api('/api/ops/' + opid['opId'])
    ctx.api('/api/ops/%s' % opid['opId'], 'PUT',
            {'op': {k: op_def[k] for k in ('name', 'type', 'description', 'content', 'timeoutSeconds', 'inputs', 'outputs')},
             'bumpVersion': True})
    st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST',
                    {'inputs': {}, 'workspace': '/path/to/workspace'})
    assert st == 409 and r['error']['code'] == 'WORKFLOW_NEEDS_UPDATE'


def _import_and_run_job(page, server, ctx, zip_name, job_name):
    seed_prompt_client(ctx)
    st, job = import_zip(ctx, ctx.base, '/api/jobs/import', FIXTURES + '/' + zip_name)
    assert st == 200, (st, job)
    # schedule Job（cron 每分钟）：先等过一次边界让其自动触发并跑完（~200ms），
    # 再手动运行 —— 避开 concurrency=skip 的 409（设计 1.1 边界，非本用例主流程）
    next_minute_wait()
    page.goto(server.url('job.html'))
    wait_for(lambda: any(job_name in t for t in rows_text(page)))
    page.on('dialog', lambda d: d.accept())
    page.locator('tbody tr', has_text=job_name).first.locator('button:has-text("运行")').click()
    wait_for(lambda: page.locator('#view-run').is_visible())
    page.click('#view-run button:has-text("确认执行")')
    page.wait_for_url('**/index.html', timeout=6000)
    return job


def test_tc_x4a1_schedule_op_job_manual(page, server, ctx):
    job = _import_and_run_job(page, server, ctx, 'tc_j3/tc_j3_schedule.zip', 'tc_j3_schedule')
    st, runs = ctx.api('/api/runs')
    run = [r for r in runs['items'] if r['jobId'] == job['jobId']][0]
    assert run['triggeredBy'] == 'manual' and run['jobKind'] == 'persistent' and run['target']['kind'] == 'op'
    body = wait_terminal(page.context, server.base, run['runId'])
    assert body['status'] == 'success'
    st, d = ctx.api('/api/runs/%s' % run['runId'])
    assert d['steps'][0]['bodySnapshot']            # 正文快照
    assert d['steps'][0]['inputs'].get('code') == 'sample'


def test_tc_x4a2_schedule_wf_job_manual(page, server, ctx):
    job = _import_and_run_job(page, server, ctx, 'tc_x4/tc_x4_schedule_workflow.zip', 'tc_x4_schedule_workflow')
    st, runs = ctx.api('/api/runs')
    run = [r for r in runs['items'] if r['jobId'] == job['jobId']][0]
    assert run['triggeredBy'] == 'manual' and run['target']['kind'] == 'workflow'
    body = wait_terminal(page.context, server.base, run['runId'])
    assert body['status'] == 'success'
    # Workflow 详情 + 下钻
    page.reload()
    wait_for(lambda: any('tc_x4_schedule_workflow' in t for t in rows_text_runs(page)))
    page.locator('tbody tr', has_text='tc_x4_schedule_workflow').first.locator('a.run-name').click()
    wait_for(lambda: page.locator('#view-wf-detail').is_visible())
    assert page.locator('#view-wf-detail .dag-node.st-success').count() >= 3
    page.locator('#view-wf-detail .dag-node', has_text='op_prompt_review').click()
    wait_for(lambda: page.locator('#view-op-detail').is_visible())
    assert 'Workflow' in page.locator('#opInfoTrigger').inner_text()


def test_tc_x4b1_schedule_op_job_auto(page, server, ctx):
    seed_prompt_client(ctx)
    st, job = import_zip(ctx, ctx.base, '/api/jobs/import', FIXTURES + '/tc_j3/tc_j3_schedule.zip')
    assert st == 200
    # 等到 cron 到点（每分钟）
    next_minute_wait()
    wait_for(lambda: any(r['triggeredBy'] == 'schedule' and r['jobId'] == job['jobId']
                         for r in ctx.api('/api/runs')[1]['items']), timeout=9000, desc='auto schedule run')
    st, runs = ctx.api('/api/runs')
    run = [r for r in runs['items'] if r['triggeredBy'] == 'schedule'][0]
    body = wait_terminal(page.context, server.base, run['runId'])
    assert body['status'] == 'success'


def test_tc_x4b2_schedule_wf_job_auto(page, server, ctx):
    seed_prompt_client(ctx)
    st, job = import_zip(ctx, ctx.base, '/api/jobs/import', FIXTURES + '/tc_x4/tc_x4_schedule_workflow.zip')
    next_minute_wait()
    wait_for(lambda: any(r['triggeredBy'] == 'schedule' and r['jobId'] == job['jobId']
                         for r in ctx.api('/api/runs')[1]['items']), timeout=9000)
    st, runs = ctx.api('/api/runs')
    run = [r for r in runs['items'] if r['triggeredBy'] == 'schedule'][0]
    body = wait_terminal(page.context, server.base, run['runId'])
    assert body['status'] == 'success'
    page.goto(server.url('index.html'))
    wait_for(lambda: any('tc_x4_schedule_workflow' in t for t in rows_text_runs(page)))
    page.locator('tbody tr', has_text='tc_x4_schedule_workflow').first.locator('a.run-name').click()
    wait_for(lambda: page.locator('#view-wf-detail').is_visible())
    page.locator('#view-wf-detail .dag-node', has_text='op_prompt_review').click()
    wait_for(lambda: page.locator('#view-op-detail').is_visible())


def test_tc_x4c1_manual_op_job(page, server, ctx):
    job = _import_and_run_job(page, server, ctx, 'tc_x4/tc_x4_manual_op.zip', 'tc_x4_manual_op')
    st, runs = ctx.api('/api/runs')
    run = [r for r in runs['items'] if r['jobId'] == job['jobId']][0]
    assert run['triggeredBy'] == 'manual'
    body = wait_terminal(page.context, server.base, run['runId'])
    assert body['status'] == 'success'
    assert body['inputs'].get('code') == 'manual-sample'


def test_tc_x4c2_manual_wf_job(page, server, ctx):
    job = _import_and_run_job(page, server, ctx, 'tc_x4/tc_x4_manual_workflow.zip', 'tc_x4_manual_workflow')
    st, runs = ctx.api('/api/runs')
    run = [r for r in runs['items'] if r['jobId'] == job['jobId']][0]
    body = wait_terminal(page.context, server.base, run['runId'])
    assert body['status'] == 'success'
    page.goto(server.url('index.html'))
    wait_for(lambda: any('tc_x4_manual_workflow' in t for t in rows_text_runs(page)))
    page.locator('tbody tr', has_text='tc_x4_manual_workflow').first.locator('a.run-name').click()
    wait_for(lambda: page.locator('#view-wf-detail').is_visible())
    page.locator('#view-wf-detail .dag-node', has_text='op_prompt_review').click()
    wait_for(lambda: page.locator('#view-op-detail').is_visible())


def test_tc_x5_workflow_exec_detail_high_node_not_clipped(page, server, ctx):
    """执行详情画布按节点 y 增长；高节点可见，参数区不挤压画布"""
    inputs = [{'name': 'in_%02d' % i, 'type': 'string', 'description': '参数说明 %02d' % i}
              for i in range(1, 16)]
    outputs = [{'name': 'out_%02d' % i, 'type': 'string', 'description': '输出说明 %02d' % i}
               for i in range(1, 16)]
    sid = 'b7' + '0' * 30
    eid = 'b7' + '1' + '0' * 29
    wf = create_workflow(ctx, 'wf_exec_high_node', [
        node(sid, 'node_start', 'start', 20, 120),
        node(eid, 'node_end', 'end', 500, 700),
    ], [
        {'from': sid, 'to': eid, 'condition': 'on_success'},
    ], inputs=inputs, outputs=outputs)
    st, run = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST',
                      {'inputs': {}, 'workspace': '/tmp'})
    assert st == 200
    wait_terminal(page.context, server.base, run['runId'])

    page.goto(server.url('index.html?runId=%s' % run['runId']))
    wait_for(lambda: page.locator('#view-wf-detail').is_visible(), desc='workflow exec detail')
    canvas = page.locator('#execCanvas')
    scroller = page.locator('.exec-dag-scroll')
    assert canvas.evaluate('el => el.offsetHeight') >= 700 + 46
    assert scroller.evaluate('el => el.clientHeight') == canvas.evaluate('el => el.offsetHeight')
    assert scroller.evaluate('el => el.scrollHeight') == scroller.evaluate('el => el.clientHeight')
    end_node = page.locator('.dag-node[data-node="%s"]' % eid)
    assert end_node.is_visible()
    sb = scroller.bounding_box()
    nb = end_node.bounding_box()
    assert nb['y'] + nb['height'] <= sb['y'] + sb['height'] + 1

    dag = page.locator('.exec-dag')
    before = dag.evaluate('el => el.offsetHeight')
    page.evaluate("""() => {
      const mk = (p) => Array.from({length: 15}, (_, i) =>
        '<tr><td style="padding:6px 10px">' + p + '_' + (i + 1) + '</td>' +
        '<td style="padding:6px 10px">参数说明 ' + (i + 1) + '</td></tr>').join('');
      document.getElementById('wfDetailInputs').innerHTML = mk('in');
      document.getElementById('wfDetailOutputs').innerHTML = mk('out');
      const sec = document.getElementById('wfInputSection');
      sec.classList.remove('is-collapsed');
      const icon = document.getElementById('wfInputToggleIcon');
      if (icon) icon.textContent = '▼';
      sec.querySelector('.section-title').setAttribute('aria-expanded', 'true');
    }""")
    page.wait_for_timeout(200)
    assert page.locator('#wfInputSection').evaluate('el => el.offsetHeight') > 400
    assert page.locator('#wfOutputSection').evaluate('el => el.offsetHeight') > 400
    assert dag.evaluate('el => el.offsetHeight') == before
    assert canvas.evaluate('el => el.offsetHeight') >= 700 + 46


def test_tc_x6_detail_terminate_button_clears_on_terminal(page, server, ctx):
    """TC-X6 执行详情自动刷新到终态后，头部「终止」按钮必须消失（OP 与 Workflow 详情）：
    running 时渲染终止按钮 → 自动刷新为终态后按钮区更新（OP：清空；WF：切换为重试/重跑）。"""
    from conftest import seed_clients_exec, create_op
    clients = seed_clients_exec(ctx)
    bash_id = clients['bash-build']['clientId']
    slow_op = create_op(ctx, 'x6_slow_op', 'bash', 'sleep 3', timeout_seconds=60)

    # ---------- OP 详情 ----------
    st, r = ctx.api('/api/ops/%s/execute' % slow_op['opId'], 'POST',
                    {'inputs': {}, 'workspace': '/tmp', 'clientId': bash_id})
    assert st == 200, (st, r)
    run_id = r['runId']
    st, run = ctx.api('/api/runs/%s' % run_id)
    assert st == 200 and run['steps'], (st, run)
    step_id = run['steps'][0]['stepId']

    page.goto(server.url('index.html?runId=%s&stepId=%s' % (run_id, step_id)))
    wait_for(lambda: page.locator('#view-op-detail').is_visible(), desc='op exec detail')
    # running 时终止按钮存在（若打开瞬间已终态则等待不到 → sleep 3s 保证窗口）
    wait_for(lambda: page.locator('#opActionButtons button', has_text='终止').count() == 1,
             desc='terminate button while running')
    wait_terminal(page.context, server.base, run_id, statuses=('success',))
    # 自动刷新到终态后：终止按钮消失，状态徽标更新
    wait_for(lambda: page.locator('#opActionButtons button').count() == 0,
             desc='op detail: terminate button cleared on terminal')
    wait_for(lambda: '成功' in page.locator('#opInfoStatus').inner_text(),
             desc='op status badge refreshed to success')

    # ---------- Workflow 详情 ----------
    sid, nid, eid = 'f1' + '0' * 30, 'f1' + 'a' + '0' * 29, 'f1' + '1' + '0' * 29
    wf = create_workflow(ctx, 'wf_x6_slow', [
        node(sid, 'node_start', 'start', 20, 120),
        node(nid, 'node_slow', 'op', opId=slow_op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node(eid, 'node_end', 'end', 500, 120),
    ], [
        {'from': sid, 'to': nid, 'condition': 'on_success'},
        {'from': nid, 'to': eid, 'condition': 'on_success'},
    ])
    st, r2 = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST',
                     {'inputs': {}, 'workspace': '/tmp'})
    assert st == 200, (st, r2)
    wf_run_id = r2['runId']
    page.goto(server.url('index.html?runId=%s' % wf_run_id))
    wait_for(lambda: page.locator('#view-wf-detail').is_visible(), desc='wf exec detail')
    wait_for(lambda: page.locator('#wfActionButtons button', has_text='终止').count() == 1,
             desc='wf terminate button while running')
    wait_terminal(page.context, server.base, wf_run_id, statuses=('success',))
    # 自动刷新到终态后：终止按钮消失，切换为终态动作（重跑等），不再出现终止
    wait_for(lambda: page.locator('#wfActionButtons button', has_text='终止').count() == 0,
             desc='wf detail: terminate button cleared on terminal')
    wait_for(lambda: page.locator('#wfActionButtons button').count() >= 1,
             desc='wf detail: terminal actions rendered')
    wait_for(lambda: '成功' in page.locator('#wfInfoStatus').inner_text(),
             desc='wf status badge refreshed to success')

    # ---------- from-wf：node 运行中点入，node 完成后（wf run 仍在跑后续节点）终止按钮必须消失 ----------
    # wf: start → A(sleep 3) → B(sleep 3) → end；A 完成时 B 刚开始跑（wf run=running 持续 3s，窗口稳定）
    fast_op = create_op(ctx, 'x6_fast_op', 'bash', 'echo fast', timeout_seconds=30)
    slow2_op = create_op(ctx, 'x6_slow2_op', 'bash', 'sleep 3', timeout_seconds=60)
    sid2, na, nb, eid2 = ('f2'+'0'*30), ('f2'+'a'+'0'*29), ('f2'+'b'+'0'*29), ('f2'+'1'+'0'*29)
    wf2 = create_workflow(ctx, 'wf_x6_chain', [
        node(sid2, 'node_start', 'start', 20, 120),
        node(na, 'node_a', 'op', x=260, y=120, opId=slow_op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node(nb, 'node_b', 'op', x=520, y=120, opId=slow2_op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node(eid2, 'node_end2', 'end', 780, 120),
    ], [
        {'from': sid2, 'to': na, 'condition': 'on_success'},
        {'from': na, 'to': nb, 'condition': 'on_success'},
        {'from': nb, 'to': eid2, 'condition': 'on_success'},
    ])
    st, r3 = ctx.api('/api/workflows/%s/execute' % wf2['workflowId'], 'POST',
                     {'inputs': {}, 'workspace': '/tmp'})
    assert st == 200, (st, r3)
    wf_run3 = r3['runId']
    page.goto(server.url('index.html?runId=%s' % wf_run3))
    wait_for(lambda: page.locator('#view-wf-detail').is_visible(), desc='wf detail chain')
    # node A 运行中点入其 OP 详情
    page.locator('.dag-node[data-node="%s"]' % na).click()
    wait_for(lambda: page.locator('#view-op-detail').is_visible(), desc='op detail of running node A')
    wait_for(lambda: page.locator('#opActionButtons button', has_text='终止').count() == 1,
             desc='terminate button while node A running')
    # 等待 node A 完成（wf run 仍 running：node B 在跑）→ 原子详情终止按钮必须消失
    def _a_done():
        st, rr = ctx.api('/api/runs/%s' % wf_run3)
        if st != 200:
            return False
        steps = {s['stepId']: s for s in rr['steps']}
        sa = steps.get(na)
        sb = steps.get(nb)
        return sa and sa['status'] == 'success' and sb and sb['status'] == 'running'
    wait_for(_a_done, timeout=15000, desc='node A done while node B still running')
    wait_for(lambda: page.locator('#opActionButtons button').count() == 0,
             desc='node A finished: terminate button cleared even though wf run still running')
    wait_for(lambda: '成功' in page.locator('#opInfoStatus').inner_text(),
             desc='node A badge refreshed to success')


def test_tc_x7_powershell_exit_code_semantics(page, server, ctx):
    """TC-X7 powershell 退出码语义（W11 端到端）：dot-source 不传播 exit 的缺陷回归——
    顶层 `exit N` 落为 step failed 且 exitCode=N；`exit 0`/普通脚本 success；throw failed。"""
    from conftest import seed_clients_exec, create_op
    clients = seed_clients_exec(ctx)
    ps_id = clients['ps-runner']['clientId']

    def run_op(name, content):
        op = create_op(ctx, name, 'powershell', content, timeout_seconds=30)
        st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                        {'inputs': {}, 'workspace': '/tmp', 'clientId': ps_id})
        assert st == 200, (st, r)
        run = wait_terminal(page.context, server.base, r['runId'], statuses=('success', 'failed', 'timeout'))
        return run['steps'][0]

    s = run_op('x7_ps_exit1', 'Write-Output before\nexit 1')
    assert s['status'] == 'failed' and s['exitCode'] == 1, (s['status'], s['exitCode'])
    assert 'before' in (s.get('rawOutput') or ''), 'stdout 保留'

    s = run_op('x7_ps_exit5', 'exit 5')
    assert s['status'] == 'failed' and s['exitCode'] == 5, (s['status'], s['exitCode'])

    s = run_op('x7_ps_exit0', 'Write-Output ok\nexit 0')
    assert s['status'] == 'success' and s['exitCode'] == 0, (s['status'], s['exitCode'])

    s = run_op('x7_ps_throw', 'throw "boom"')
    assert s['status'] == 'failed', s['status']
    assert 'boom' in (s.get('error') or ''), s.get('error')

    s = run_op('x7_ps_plain', 'Write-Output line1\nWrite-Output line2')
    assert s['status'] == 'success' and s['exitCode'] == 0, (s['status'], s['exitCode'])
