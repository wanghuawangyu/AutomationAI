# -*- coding: utf-8 -*-
"""ENC-1..ENC-2 脚本中文编码（Windows 本地子进程真实执行）

修复背景：PS5.1 对无 BOM 的 UTF-8 脚本按 ANSI/GBK 解析（中文截断字符串 → ParserError），
且重定向输出默认跟随控制台代码页（GBK）；python 重定向 stdio 默认亦为 GBK。
现口径：powershell 脚本写 BOM + [Console]::OutputEncoding=UTF8 前导；python 注入 PYTHONIOENCODING=utf-8。
"""
from conftest import (create_op, seed_clients_exec, wait_terminal)


def _run_chinese(ctx, ctype, client_name, content, op_name):
    clients = seed_clients_exec(ctx)
    cid = clients[client_name]['clientId']
    op = create_op(ctx, op_name, ctype, content)
    st, r = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                    {'clientId': cid, 'inputs': {}, 'workspace': '/enc-ws'})
    assert st == 200, (st, r)
    return r['runId']


def test_enc1_powershell_chinese_output(page, server, ctx):
    """ENC-1 powershell 中文输出：解析成功 + 输出 UTF-8 不乱码"""
    run_id = _run_chinese(ctx, 'powershell', 'ps-runner', 'Write-Output "中国人"', 'enc_ps_cn')
    body = wait_terminal(page.context, server.base, run_id)
    assert body['status'] == 'success', body
    assert '中国人' in body['steps'][-1]['rawOutput'], body['steps'][-1]['rawOutput']


def test_enc2_python_chinese_output(page, server, ctx):
    """ENC-2 python 中文输出：stdout UTF-8 不乱码"""
    run_id = _run_chinese(ctx, 'python', 'py-runner', 'print("中国人")', 'enc_py_cn')
    body = wait_terminal(page.context, server.base, run_id)
    assert body['status'] == 'success', body
    assert '中国人' in body['steps'][-1]['rawOutput'], body['steps'][-1]['rawOutput']
