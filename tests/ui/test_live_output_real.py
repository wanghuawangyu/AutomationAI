# -*- coding: utf-8 -*-
"""UI-LIVE-REAL：真实后端 + 真实执行器的实时输出端到端用例。

与 `test_live_output.py` 的路由级用例互补：这里不拦截 API，验证真实
执行器落盘、API 读取、前端轮询、终态 404 回退数据库的完整链路。
"""
from conftest import create_op, seed_clients_exec, wait_for, wait_terminal


def _start_python_op(ctx, name, content, timeout=60):
    clients = seed_clients_exec(ctx)
    op = create_op(ctx, name, 'python', content, timeout_seconds=timeout)
    st, run = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                      {'clientId': clients['py-runner']['clientId'], 'inputs': {}, 'workspace': '/live-real-ws'})
    assert st == 200, (st, run)
    st, body = ctx.api('/api/runs/%s' % run['runId'])
    assert st == 200, (st, body)
    return run['runId'], body['steps'][0]['stepId']


def _detail_url(server, run_id, step_id):
    return server.url('index.html?runId=%s&stepId=%s&activationSeq=1&retrySeq=1' % (run_id, step_id))


def _output_text(page):
    return page.locator('#opOutputBlock').inner_text()


def test_ui_live_real_01_streams_before_terminal_then_falls_back(page, server, ctx):
    content = (
        "import sys, time\n"
        "for i in range(8):\n"
        "    print('real-%d' % i, flush=True)\n"
        "    print('err-%d' % i, file=sys.stderr, flush=True)\n"
        "    time.sleep(0.7)\n"
    )
    run_id, step_id = _start_python_op(ctx, 'live-real-stream', content)
    page.goto(_detail_url(server, run_id, step_id))
    wait_for(lambda: 'real-0' in _output_text(page), timeout=6000, desc='real-time stdout')
    wait_for(lambda: 'err-0' in _output_text(page), timeout=3000, desc='real-time stderr')
    assert page.locator('#opOutputBlock .live-stderr').count() > 0

    body = wait_terminal(page.context, server.base, run_id, timeout=30000)
    assert body['status'] == 'success', body
    wait_for(lambda: 'real-7' in _output_text(page), timeout=8000, desc='terminal rawOutput')
    wait_for(lambda: '成功' in page.locator('#opInfoStatus').inner_text(), timeout=8000, desc='terminal status')


def test_ui_live_real_02_terminal_detail_reads_database_only(page, server, ctx):
    content = "print('db-only-out')\n"
    run_id, step_id = _start_python_op(ctx, 'live-real-terminal', content)
    body = wait_terminal(page.context, server.base, run_id, timeout=30000)
    assert body['status'] == 'success', body

    page.goto(_detail_url(server, run_id, step_id))
    wait_for(lambda: 'db-only-out' in _output_text(page), timeout=5000, desc='database output')
    assert '成功' in page.locator('#opInfoStatus').inner_text()
    assert page.locator('#opOutputBlock .live-stderr').count() == 0
