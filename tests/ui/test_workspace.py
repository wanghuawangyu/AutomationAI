# -*- coding: utf-8 -*-
"""WS-1..WS-7 OP/Workflow 定义级 workspace 字段与运行时继承级联

语义：执行生效值 = 请求 body.workspace（非空优先，trim）→ 定义值（ops.workspace / workflows.workspace）
→ 皆空 400 VALIDATION_ERROR（要求填写）；workflow 内 op 节点继承 run 级 workspace（不读 op.workspace）；
job 运行完全继承 job.workspace（覆盖 op/wf 定义值）。
"""
from conftest import (create_op, create_workflow, node, seed_clients_exec,
                      client_id_of, wait_terminal, wait_for, rows_text)

OP_CONTENT = 'echo ws-test'


def _bash_client_id(ctx):
    return seed_clients_exec(ctx)['bash-build']['clientId']


def _wf_nodes(client_id, op):
    ns = [node('n-start', 'Start', 'start'),
          node('n-op1', 'ws-op', 'op', opId=op['opId'], opVersion=op['version'], clientId=client_id),
          node('n-end', 'End', 'end')]
    edges = [{'from': 'n-start', 'to': 'n-op1'}, {'from': 'n-op1', 'to': 'n-end'}]
    return ns, edges


def test_ws1_op_workflow_crud_workspace_field(ctx):
    """WS-1 创建/查询/更新均携带 workspace 字段；缺省空串"""
    # OP：不带 workspace 创建 → 缺省 ''
    st, op = ctx.api('/api/ops', 'POST', {'name': 'ws_op_a', 'type': 'bash', 'content': OP_CONTENT,
                                          'timeoutSeconds': 30, 'inputs': [], 'outputs': []})
    assert st == 200 and op['workspace'] == '', (st, op)
    st, lst = ctx.api('/api/ops?pageSize=1000')
    assert st == 200 and all('content' not in o for o in lst['items']), lst
    st, got0 = ctx.api('/api/ops/%s' % op['opId'])
    assert got0['workspace'] == ''
    # PUT 修改 workspace 生效
    op['workspace'] = '/op-ws'
    st, upd = ctx.api('/api/ops/%s' % op['opId'], 'PUT', {'op': op, 'bumpVersion': False})
    assert st == 200 and upd['workspace'] == '/op-ws', (st, upd)
    st, got = ctx.api('/api/ops/%s' % op['opId'])
    assert st == 200 and got['workspace'] == '/op-ws'

    # Workflow：创建带 workspace → 响应返回；不带 → ''
    cid = _bash_client_id(ctx)
    ns, edges = _wf_nodes(cid, op)
    st, wf = ctx.api('/api/workflows', 'POST', {'name': 'ws_wf_a', 'description': '', 'workspace': '/wf-ws',
                                                'inputs': [], 'outputs': [], 'nodes': ns, 'edges': edges})
    assert st == 200 and wf['workspace'] == '/wf-ws', (st, wf)
    st, wf2 = ctx.api('/api/workflows', 'POST', {'name': 'ws_wf_b', 'description': '', 'workspace': '',
                                                 'inputs': [], 'outputs': [], 'nodes': ns, 'edges': edges})
    assert st == 200 and wf2['workspace'] == '', (st, wf2)
    st, lst = ctx.api('/api/workflows?pageSize=1000')
    assert all('nodeCount' in w and 'nodes' not in w for w in lst['items'])
    for w in lst['items']:
        st, detail = ctx.api('/api/workflows/' + w['workflowId'])
        assert 'workspace' in detail


def test_ws2_op_execute_falls_back_to_definition(page, server, ctx):
    """WS-2 op 单独执行：请求未带 workspace → 回退 op.workspace"""
    cid = _bash_client_id(ctx)
    op = create_op(ctx, 'ws_op_def', 'bash', OP_CONTENT, workspace='/w-def')
    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST', {'clientId': cid, 'inputs': {}})
    assert st == 200, (st, r)
    body = wait_terminal(page.context, server.base, r['runId'])
    assert body['status'] == 'success', body
    assert body['workspace'] == '/w-def', body['workspace']


def test_ws3_op_execute_body_overrides_definition(page, server, ctx):
    """WS-3 op 单独执行：请求 workspace 非空时优先于定义值"""
    cid = _bash_client_id(ctx)
    op = create_op(ctx, 'ws_op_override', 'bash', OP_CONTENT, workspace='/w-def')
    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST', {'clientId': cid, 'inputs': {}, 'workspace': '/w-body'})
    assert st == 200, (st, r)
    body = wait_terminal(page.context, server.base, r['runId'])
    assert body['status'] == 'success' and body['workspace'] == '/w-body', body


def test_ws4_op_execute_both_empty_400(ctx):
    """WS-4 op.workspace 与请求 workspace 均为空 → 400 VALIDATION_ERROR（要求填写）"""
    cid = _bash_client_id(ctx)
    op = create_op(ctx, 'ws_op_empty', 'bash', OP_CONTENT, workspace='')
    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST', {'clientId': cid, 'inputs': {}, 'workspace': ''})
    assert st == 400 and r['error']['code'] == 'VALIDATION_ERROR', (st, r)
    assert 'workspace' in r['error']['message'], r
    # 请求完全不带 workspace 字段同样报错
    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST', {'clientId': cid, 'inputs': {}})
    assert st == 400 and r['error']['code'] == 'VALIDATION_ERROR', (st, r)


def test_ws5_workflow_execute_fallback_and_override(page, server, ctx):
    """WS-5 workflow 单独执行：回退 wf.workspace / 请求覆盖 / 皆空 400"""
    cid = _bash_client_id(ctx)
    op = create_op(ctx, 'ws_wf_op', 'bash', OP_CONTENT, workspace='/op-ws-ignored')
    ns, edges = _wf_nodes(cid, op)
    wf = create_workflow(ctx, 'ws_wf_exec', ns, edges, workspace='/wf-ws')

    # 请求未带 → 回退定义值（workflow 内 op 节点继承 run 级 workspace，不读 op.workspace）
    st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST', {'inputs': {}})
    assert st == 200, (st, r)
    body = wait_terminal(page.context, server.base, r['runId'])
    assert body['status'] == 'success' and body['workspace'] == '/wf-ws', body

    # 请求覆盖
    st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST', {'inputs': {}, 'workspace': '/wf-body'})
    assert st == 200
    body = wait_terminal(page.context, server.base, r['runId'])
    assert body['workspace'] == '/wf-body', body

    # 定义与请求皆空 → 400
    wf2 = create_workflow(ctx, 'ws_wf_exec_empty', ns, edges, workspace='')
    st, r = ctx.api('/api/workflows/%s/execute' % wf2['workflowId'], 'POST', {'inputs': {}})
    assert st == 400 and r['error']['code'] == 'VALIDATION_ERROR', (st, r)


def test_ws6_job_run_overrides_op_and_workflow(page, server, ctx):
    """WS-6 job 运行：完全继承 job.workspace，覆盖 workflow/op 定义值"""
    cid = _bash_client_id(ctx)
    op = create_op(ctx, 'ws_job_op', 'bash', OP_CONTENT, workspace='/op-ws')
    ns, edges = _wf_nodes(cid, op)
    wf = create_workflow(ctx, 'ws_job_wf', ns, edges, workspace='/wf-ws')
    target = {'kind': 'workflow', 'workflowId': wf['workflowId'], 'workflowVersion': wf['version']}
    st, job = ctx.api('/api/jobs', 'POST', {'name': 'ws_job', 'description': '', 'target': target,
                                            'workspace': '/job-ws', 'inputs': {},
                                            'trigger': {'kind': 'manual'}, 'concurrency': 'skip', 'enabled': True})
    assert st == 200, (st, job)
    st, r = ctx.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    assert st == 200, (st, r)
    body = wait_terminal(page.context, server.base, r['runId'])
    assert body['status'] == 'success' and body['workspace'] == '/job-ws', body


def test_ws7_ui_op_editor_workspace_roundtrip(page, server, ctx):
    """WS-7 UI：OP 编辑器回显/保存 workspace；执行对话框预填定义值"""
    op = create_op(ctx, 'ws_ui_op', 'bash', OP_CONTENT, workspace='/ui-ws')
    page.goto(server.url('op.html'))
    wait_for(lambda: 'OP 管理' in page.content())
    page.on('dialog', lambda d: d.accept())

    # 行内详情展示默认工作区
    page.locator('tbody tr', has_text='ws_ui_op').first.locator('td[data-action="toggle-detail"]').click()
    wait_for(lambda: '/ui-ws' in page.locator('.detail-panel').first.inner_text())
    page.locator('tbody tr', has_text='ws_ui_op').first.locator('td[data-action="toggle-detail"]').click()   # 收起

    # 编辑回显
    page.locator('tbody tr', has_text='ws_ui_op').first.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#opName') == 'ws_ui_op')
    assert page.input_value('#opWorkspace') == '/ui-ws'

    # 修改并保存（不更新版本）
    page.fill('#opWorkspace', '/ui-ws2')
    page.click('button:has-text("保存")')
    wait_for(lambda: page.locator('#versionModal').is_visible())
    page.click('#versionModal button:has-text("确认")')
    wait_for(lambda: ctx.api('/api/ops/%s' % op['opId'])[1]['workspace'] == '/ui-ws2', desc='api workspace updated')

    # 保存后重新展开详情，展示新值
    page.locator('tbody tr', has_text='ws_ui_op').first.locator('td[data-action="toggle-detail"]').click()
    wait_for(lambda: '/ui-ws2' in page.locator('.detail-panel').first.inner_text())
    page.locator('tbody tr', has_text='ws_ui_op').first.locator('td[data-action="toggle-detail"]').click()   # 收起

    # 执行对话框预填定义值（可临时覆盖）
    page.locator('tbody tr', has_text='ws_ui_op').first.locator('button:has-text("执行")').click()
    wait_for(lambda: page.locator('#execClientSelect').count() > 0)
    wait_for(lambda: page.input_value('#execWorkspace') == '/ui-ws2', desc='op exec workspace prefill')
    assert page.input_value('#execWorkspace') == '/ui-ws2'


def test_ws8_ui_workflow_execute_dialog_prefill(page, server, ctx):
    """WS-8 UI：Workflow 执行对话框预填 wf.workspace"""
    cid = _bash_client_id(ctx)
    op = create_op(ctx, 'ws_uiwf_op', 'bash', OP_CONTENT)
    ns, edges = _wf_nodes(cid, op)
    wf = create_workflow(ctx, 'ws_uiwf', ns, edges, workspace='/uiwf-ws')
    page.goto(server.url('workflow.html'))
    wait_for(lambda: any('ws_uiwf' in t for t in rows_text(page)))
    # 行内详情展示默认工作区
    page.locator('tbody tr', has_text='ws_uiwf').first.locator('td[data-action="toggle-detail"]').click()
    wait_for(lambda: '/uiwf-ws' in page.locator('.detail-panel').first.inner_text())
    page.locator('tbody tr', has_text='ws_uiwf').first.locator('td[data-action="toggle-detail"]').click()   # 收起
    page.locator('tbody tr', has_text='ws_uiwf').first.locator('button:has-text("执行")').click()
    wait_for(lambda: page.locator('#execWorkspace').count() > 0)
    wait_for(lambda: page.input_value('#execWorkspace') == '/uiwf-ws', desc='workflow exec workspace prefill')
    assert page.input_value('#execWorkspace') == '/uiwf-ws'
