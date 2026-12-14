# -*- coding: utf-8 -*-
"""TC-CP 剪贴板复制按钮：OP 查看/编辑正文、OP 执行详情正文与输出——右上角浮动图标。
换行符纪律：源文本换行必须完整保留（Windows 剪贴板平台会规范化为 CRLF，粘贴到
记事本/VS Code 等编辑器换行正常）；断言口径 = CRLF 归一后与源逐字节相等且行数一致。"""
from conftest import wait_for


def _norm(s):
    return (s or '').replace('\r\n', '\n')


def _grant_clipboard(page, server):
    page.context.grant_permissions(['clipboard-read', 'clipboard-write'], origin=server.base)


def _clip(page):
    return page.evaluate("navigator.clipboard.readText()")


def _click_copy(page, scope_selector):
    btn = page.locator(scope_selector + ' .copy-btn')
    wait_for(lambda: btn.count() == 1 and btn.is_visible(), desc='copy button visible')
    btn.click()
    wait_for(lambda: page.locator(scope_selector + ' .copy-btn.copied').count() == 1,
             desc='copy feedback')


def test_tc_cp1_op_view_content_copy(page, server, ctx):
    """OP 管理行内查看详情：正文右上角复制按钮，剪贴板内容换行保留。"""
    from conftest import create_op
    content = '\n'.join('echo line_%02d' % i for i in range(1, 21))
    create_op(ctx, 'op_copy_view', 'bash', content, timeout_seconds=30)
    _grant_clipboard(page, server)
    page.goto(server.url('op.html'))
    wait_for(lambda: 'OP 管理' in page.content())
    page.locator('tbody tr', has_text='op_copy_view').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1)
    _click_copy(page, '.detail-row:visible .copy-wrap')
    got = _norm(_clip(page))
    assert got == content, repr(got[:200])
    assert got.count('\n') == 19
    assert got.endswith('echo line_20')


def test_tc_cp2_op_editor_content_copy(page, server, ctx):
    """OP 编辑器：正文 textarea 右上角复制按钮，剪贴板内容与编辑器一致、换行保留。"""
    from conftest import create_op
    content = '#!/usr/bin/env bash\nset -e\necho a\necho b\necho c'
    create_op(ctx, 'op_copy_edit', 'bash', content, timeout_seconds=30)
    _grant_clipboard(page, server)
    page.goto(server.url('op.html'))
    wait_for(lambda: 'OP 管理' in page.content())
    page.locator('tbody tr', has_text='op_copy_edit').first.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#contentArea') == content, desc='editor loaded')
    _click_copy(page, '.copy-wrap:has(#contentArea)')
    got = _norm(_clip(page))
    assert got == content, repr(got[:200])
    assert got.count('\n') == 4


def test_tc_cp3_op_exec_detail_body_and_output_copy(page, server, ctx):
    """OP 执行详情：正文快照与输出右上角复制按钮；输出换行保留且归一后无 \r 差异。"""
    from conftest import seed_clients_exec, create_op, wait_terminal
    clients = seed_clients_exec(ctx)
    bash_id = clients['bash-build']['clientId']
    body = 'echo step one\necho step two\necho step three'
    op = create_op(ctx, 'op_copy_exec', 'bash', body, timeout_seconds=30)
    op_out = create_op(ctx, 'op_copy_exec_out', 'bash', "printf 'line1\\nline2\\nline3'", timeout_seconds=30)

    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                    {'inputs': {}, 'workspace': '/tmp', 'clientId': bash_id})
    assert st == 200, (st, r)
    run1 = wait_terminal(page.context, server.base, r['runId'], statuses=('success',))
    step_id = run1['steps'][0]['stepId']
    _grant_clipboard(page, server)
    page.goto(server.url('index.html?runId=%s&stepId=%s' % (r['runId'], step_id)))
    wait_for(lambda: page.locator('#view-op-detail').is_visible(), desc='op exec detail')

    # 正文快照：展开折叠区后复制
    page.evaluate("toggleDetailSection('opBodySection')")
    wait_for(lambda: page.locator('#opBodyBlock').is_visible(), desc='body expanded')
    _click_copy(page, '.copy-wrap:has(#opBodyBlock)')
    got_body = _norm(_clip(page))
    assert got_body == body, repr(got_body[:200])
    assert got_body.count('\n') == 2

    # 输出：终态渲染后复制，换行保留（源 rawOutput 可能 \r\n 或 \n，复制归一为 \n）
    st, r2 = ctx.api('/api/ops/%s/execute' % op_out['opId'], 'POST',
                     {'inputs': {}, 'workspace': '/tmp', 'clientId': bash_id})
    assert st == 200, (st, r2)
    run2 = wait_terminal(page.context, server.base, r2['runId'], statuses=('success',))
    st, run2_full = ctx.api('/api/runs/%s' % run2['runId'])
    raw = (run2_full['steps'][0].get('rawOutput') or '')
    assert _norm(raw) == 'line1\nline2\nline3', repr(raw)
    page.goto(server.url('index.html?runId=%s&stepId=%s' % (run2['runId'], run2_full['steps'][0]['stepId'])))
    wait_for(lambda: page.locator('#view-op-detail').is_visible(), desc='op exec detail 2')
    wait_for(lambda: 'line3' in page.locator('#opOutputBlock').inner_text(), desc='output rendered')
    _click_copy(page, '.copy-wrap:has(#opOutputBlock)')
    got_out = _norm(_clip(page))
    assert got_out.strip() == 'line1\nline2\nline3', repr(got_out)
    assert got_out.count('\n') == 2
