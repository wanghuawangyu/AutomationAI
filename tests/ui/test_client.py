# -*- coding: utf-8 -*-
"""TC-C1a..d Client 生命周期（往返保真） + TC-C2 Client 列表展示"""
from playwright.sync_api import expect
import re
import time

import pytest
import yaml as pyyaml

from conftest import (FIXTURES, api_request, import_yaml, rows_text, wait_for, BASH_PATH, PY_PATH, PS_PATH,
                      setup_export_dir, col_values, seed_prompt_client, create_op, wait_terminal)

TIME_RE = re.compile(r'^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$')

C1_SPECS = {
    'prompt': dict(name='tc_c1a_prompt', desc='TC-C1a prompt 生命周期', type='prompt',
                   command=PY_PATH, args='-c "import sys,json;print(json.dumps(dict(result=chr(111)+chr(107))))"',
                   input_mode='stdin', output_mode='json', json_path='$.result', exit_code='0',
                   binary=None),
    'bash': dict(name='tc_c1b_bash', desc='TC-C1b bash 生命周期', type='bash',
                 binary=BASH_PATH),
    'python': dict(name='tc_c1c_python', desc='TC-C1c python 生命周期', type='python',
                   binary=PY_PATH),
    'powershell': dict(name='tc_c1d_powershell', desc='TC-C1d powershell 生命周期', type='powershell',
                       binary=PS_PATH),
}


def _fill_editor(page, spec):
    page.fill('#clientName', spec['name'])
    page.fill('#clientDesc', spec['desc'])
    page.check('input[name="clientType"][value="%s"]' % spec['type'])
    page.evaluate("t => switchType(t)", spec['type'])
    if spec['type'] == 'prompt':
        page.fill('#promptCommand', spec['command'])
        page.fill('#promptArgs', spec['args'])
        page.select_option('#promptInputMode', spec['input_mode'])
        page.select_option('#promptOutputMode', spec['output_mode'])
        page.fill('#promptJsonPath', spec['json_path'])
        page.fill('#promptExitCode', spec['exit_code'])
    else:
        page.fill('#%sPath' % {'bash': 'bash', 'python': 'python', 'powershell': 'ps'}[spec['type']],
                  spec['binary'])


def _read_editor(page):
    t = page.evaluate("document.querySelector('input[name=\"clientType\"]:checked').value")
    spec = {'name': page.input_value('#clientName'), 'desc': page.input_value('#clientDesc'), 'type': t}
    if t == 'prompt':
        spec.update(command=page.input_value('#promptCommand'), args=page.input_value('#promptArgs'),
                    input_mode=page.input_value('#promptInputMode'), output_mode=page.input_value('#promptOutputMode'),
                    json_path=page.input_value('#promptJsonPath'), exit_code=page.input_value('#promptExitCode'))
    else:
        key = {'bash': 'bashPath', 'python': 'pythonPath', 'powershell': 'psPath'}[t]
        spec['binary'] = page.input_value('#' + key)
    return spec


def _row_by_name(page, name):
    return page.locator('#clientList tbody tr', has_text=name).first


@pytest.mark.parametrize('ctype', list(C1_SPECS.keys()))
def test_tc_c1_client_lifecycle(page, server, ctx, ctype):
    seed_prompt_client(ctx)   # 兜底：CLIENTS[0] 存在（测试按钮用）
    spec = C1_SPECS[ctype]
    B = dict(spec)
    page.goto(server.url('client.html'))
    wait_for(lambda: page.locator('#clientList tbody tr').count() > 0 or page.locator('#clientList').inner_text() != '')

    # 1. 新建
    page.click('text=＋ 新建')
    _fill_editor(page, spec)
    assert page.locator('#config-prompt').is_visible() if spec['type'] == 'prompt' else \
        page.locator('#config-%s' % spec['type']).is_visible()

    # 3. 保存 → 列表新增一行
    page.click('button:has-text("保存")')
    wait_for(lambda: any(spec['name'] in t for t in rows_text(page)), desc='client row appears')

    # 2. 测试命令/路径（R6：未保存的 Client 不可测试 → 保存后经编辑界面测试）
    page.on('dialog', lambda d: d.accept())
    _row_by_name(page, spec['name']).locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#clientName') == spec['name'])
    page.click('#testBtn')
    page.click('#testModal button:has-text("运行测试")')
    wait_for(lambda: '✓' in page.locator('#testResult').inner_text(), desc='client test ok')
    page.click('#testModal button:has-text("关闭")')
    page.click('button:has-text("取消")')

    # 4. 编辑回显一致性
    page.on('dialog', lambda d: d.accept())
    _row_by_name(page, spec['name']).locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#clientName') == spec['name'])
    got = _read_editor(page)
    assert got['name'] == B['name'] and got['desc'] == B['desc'] and got['type'] == B['type']
    if ctype == 'prompt':
        assert got['command'] == B['command'] and got['args'] == B['args']
        assert got['input_mode'] == B['input_mode'] and got['output_mode'] == B['output_mode']
        assert got['json_path'] == B['json_path'] and got['exit_code'] == B['exit_code']
    else:
        assert got['binary'] == B['binary']
    page.click('button:has-text("取消")')

    # 5. 复制 → 副本自动进入编辑界面，字段与 B 一致（名称为 _copy）
    _row_by_name(page, spec['name']).locator('button:has-text("复制")').click()
    wait_for(lambda: page.input_value('#clientName') == B['name'] + '_copy', desc='dup editor')
    got = _read_editor(page)
    assert got['name'] == B['name'] + '_copy' and got['desc'] == B['desc'] and got['type'] == B['type']
    page.click('button:has-text("取消")')
    wait_for(lambda: any((B['name'] + '_copy') in t for t in rows_text(page)), desc='copy row')

    # 6. 导出（不选目录）→ [导出] 置灰
    base_row = page.locator('#clientList tbody tr', has_text=spec['name']).filter(
        has_not_text='_copy').first
    base_row.locator('button:has-text("导出")').click()
    assert page.locator('#confirmExportBtn').is_disabled()
    page.click('#exportModal button:has-text("取消")')

    # 7. 选目录导出 → 后端写真实 YAML → 内容与 B 一致
    import os, tempfile
    out_dir = tempfile.mkdtemp(prefix='ai_export_')
    setup_export_dir(page, out_dir.replace('\\', '/'))
    base_row.locator('button:has-text("导出")').click()
    page.click('#exportModal button:has-text("选择")')   # __pickExportDir 钩子回填目录并启用 [导出]
    page.click('#confirmExportBtn')
    expect(page.locator('#exportModal')).not_to_be_visible(timeout=5000)
    yaml_path = None
    for f in os.listdir(out_dir):
        if f.endswith('.yaml'):
            yaml_path = os.path.join(out_dir, f)
    assert yaml_path, 'exported yaml missing'
    with open(yaml_path, encoding='utf-8') as f:
        exported = pyyaml.safe_load(f)
    assert exported['name'] == B['name'] and exported['type'] == B['type']
    assert exported.get('description') == B['desc']
    if ctype == 'prompt':
        assert exported['command'] == B['command']
        assert exported.get('argsTemplate') == B['args']
        assert exported['inputMode'] == B['input_mode'] and exported['outputMode'] == B['output_mode']
        assert exported['outputJsonPath'] == B['json_path']
        assert exported.get('exitCodeSuccess') in ([0], ['0'])
        assert 'binaryPath' not in exported
    else:
        assert exported['binaryPath'] == B['binary']
        for k in ('command', 'argsTemplate', 'inputMode', 'outputMode', 'outputJsonPath'):
            assert k not in exported
        assert exported.get('exitCodeSuccess') in ([0], ['0'])

    # 8. 删除该 Client → 行消失（副本不受影响）
    page.on('dialog', lambda d: d.accept())
    base_row.locator('button:has-text("删除")').click()
    wait_for(lambda: not any(t.strip().endswith(spec['name']) or spec['name'] in t for t in
                             rows_text(page) if '_copy' not in t), desc='deleted row gone')

    # 9. 导入该 YAML → 列表新增；编辑回显与 B 一致
    page.click('button:has-text("导入")')
    page.set_input_files('#importFile', yaml_path)
    page.click('#confirmImportBtn')
    wait_for(lambda: any(spec['name'] in t for t in rows_text(page)), desc='imported row')
    page.locator('#clientList tbody tr', has_text=spec['name']).filter(has_not_text='_copy').first \
        .locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#clientName') == spec['name'])
    got = _read_editor(page)
    assert got['name'] == B['name'] and got['type'] == B['type'] and got['desc'] == B['desc']
    if ctype == 'prompt':
        assert got['command'] == B['command'] and got['args'] == B['args']
        assert got['input_mode'] == B['input_mode'] and got['output_mode'] == B['output_mode']
    else:
        assert got['binary'] == B['binary']
    page.click('button:has-text("取消")')


def test_tc_c2_client_list(page, server, ctx):
    d = FIXTURES + '/tc_c2'
    files = sorted(f for f in __import__('os').listdir(d) if re.match(r'tc_c2_\d+\.yaml$', f))
    page.goto(server.url('client.html'))
    wait_for(lambda: 'Client 管理' in page.content())
    for f in files:
        page.click('button:has-text("导入")')
        page.set_input_files('#importFile', d + '/' + f)
        page.click('#confirmImportBtn')
        wait_for(lambda: page.locator('#importModal').is_visible() is False or True, timeout=500)
        wait_for(lambda: page.locator('#importModal').count() and
                 not page.locator('#importModal').is_visible(), timeout=3000)
        page.evaluate("closeModal('importModal')")
    wait_for(lambda: page.locator('#totalCount').inner_text().startswith('共 11'), desc='11 clients')

    # 4. 关键字搜索（name / type / binaryPath）
    def search_and_count(kw):
        page.fill('#clientSearch', kw)
        page.dispatch_event('#clientSearch', 'input')
        page.wait_for_timeout(800)
        return len(rows_text(page))

    assert search_and_count('claude') == 2
    assert search_and_count('review') == 1
    assert search_and_count('deploy') == 2
    assert search_and_count('bash') == 3
    assert search_and_count('python') == 2
    assert search_and_count('System32') == 2
    assert search_and_count('zzz') == 0
    # 4.1 反例：description 不参与 keyword
    assert search_and_count('审查') == 0
    page.fill('#clientSearch', '')
    page.dispatch_event('#clientSearch', 'input')

    # 5. 类型 chip
    chips = page.locator('#clientChips')
    def click_chip(label):
        chips.locator('button.chip', has_text=label).first.click()
        page.wait_for_timeout(800)
        return len(rows_text(page))
    assert click_chip('prompt') == 4
    assert click_chip('bash') == 3
    assert click_chip('python') == 2
    assert click_chip('powershell') == 2
    assert click_chip('全部类型') == 10   # 每页 10：第 1 页
    # （分页边界步骤稍后校验 1 / 2）
    # 5.1 keyword + chip AND
    click_chip('bash')
    page.fill('#clientSearch', 'deploy')
    page.dispatch_event('#clientSearch', 'input')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 1
    page.fill('#clientSearch', '')
    page.dispatch_event('#clientSearch', 'input')
    click_chip('全部类型')

    # 6. 分页边界（10 + 1）
    def page_size():
        return page.locator('#pageSize').first
    assert page.locator('#pageInfo').first.inner_text().strip() == '1 / 2'
    assert len(rows_text(page)) == 10
    assert page.locator('#prevPage').first.is_disabled()
    page.locator('#nextPage').first.click()
    wait_for(lambda: page.locator('#pageInfo').first.inner_text().strip() == '2 / 2', desc='client page 2')
    assert len(rows_text(page)) == 1
    assert page.locator('#nextPage').first.is_disabled()

    # 7. 每页条数 50/100
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(150)
    assert len(rows_text(page)) == 11
    page.locator('#pageSize').first.select_option('10')
    page.wait_for_timeout(150)

    # 7.5 切换每页 50 → 全量 11 条（供时间列与展开步骤使用）
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 11

    # 8. 最后更新时间列（每页 50 下全量展示）
    col_texts = col_values(page, '最后更新时间')
    assert len(col_texts) == 11
    for t in col_texts:
        assert TIME_RE.match(t.strip()), t

    # 1~3 展开/折叠/互斥（每页 50：全部行可见）
    page.locator('#clientList tbody tr', has_text='claude-review').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1, desc='expand one')
    page.locator('#clientList tbody tr', has_text='claude-deploy').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1, desc='exclusive expand')

# ============ TC-C3 Client 级环境变量（client_env，JSON 数组，元素含 description）============
# 覆盖：API 往返（建/改/校验/重名/说明字段）、导出 YAML、UI 编辑器表格回显与新增、测试命令以实时配置为准、执行注入 + 入参覆盖
def test_tc_c3_client_env(page, server, ctx):
    env = [{'name': 'TC_ENV_A', 'value': 'alpha-1', 'description': '第一个变量'},
           {'name': 'TC_ENV_B', 'value': 'beta-2', 'description': ''}]
    base = {'name': 'tc_env_bash', 'type': 'bash', 'binaryPath': BASH_PATH,
            'exitCodeSuccess': [0], 'clientEnv': env}

    # 1. 新建：clientEnv 数组原样返回（顺序保持，description 原样）
    st, c = ctx.api('/api/clients', 'POST', base)
    assert st == 200, (st, c)
    assert c['clientEnv'] == env, c.get('clientEnv')

    # 2. 更新：整体替换为单项数组（改值 + 删键 + 说明可空）
    upd = dict(base, clientEnv=[{'name': 'TC_ENV_A', 'value': 'alpha-9'}])
    st, c2 = ctx.api('/api/clients/%s' % c['clientId'], 'PUT', upd)
    assert st == 200 and c2['clientEnv'] == [{'name': 'TC_ENV_A', 'value': 'alpha-9', 'description': ''}], (st, c2)

    # 3. 校验：非数组 / value 非字符串 / 缺 value / 名含 '=' / 重名 / description 非字符串 → 400 VALIDATION_ERROR
    bad_envs = [
        {'X': '1'},
        [{'name': 'X', 'value': 1}],
        [{'name': 'X'}],
        [{'name': 'A=B', 'value': 'c'}],
        [{'name': 'X', 'value': 'a'}, {'name': 'X', 'value': 'b'}],
        [{'name': 'X', 'value': 'a', 'description': 3}],
    ]
    for bad_env in bad_envs:
        st, r = ctx.api('/api/clients', 'POST', dict(base, name='tc_env_bad', clientEnv=bad_env))
        assert st == 400 and (r.get('error') or {}).get('code') == 'VALIDATION_ERROR', (bad_env, st, r)

    # 4. 导出 YAML 带 clientEnv（数组形态，说明字段一并导出）
    st, exp = ctx.api('/api/clients/%s/export' % c['clientId'], 'POST', {})
    assert st == 200 and 'TC_ENV_A' in exp['yaml'] and 'alpha-9' in exp['yaml'], exp

    # 5. 测试命令以请求体实时配置为准：非法 live clientEnv → 400；合法 live clientEnv → 200
    st, r = ctx.api('/api/clients/%s/test' % c['clientId'], 'POST',
                    {'clientEnv': [{'name': 'BAD=NAME', 'value': 'x'}]})
    assert st == 400 and (r.get('error') or {}).get('code') == 'VALIDATION_ERROR', (st, r)
    st, r = ctx.api('/api/clients/%s/test' % c['clientId'], 'POST',
                    {'clientEnv': [{'name': 'TC_ENV_NEW', 'value': 'unsaved', 'description': '未保存'}]})
    assert st == 200 and r.get('success') is True, (st, r)
    # 未保存的行不进库
    st, c_after_test = ctx.api('/api/clients/%s' % c['clientId'], 'GET')
    assert st == 200 and c_after_test['clientEnv'] == [{'name': 'TC_ENV_A', 'value': 'alpha-9', 'description': ''}], c_after_test

    # 6. UI：编辑器以表格回显（变量名 / 变量值 / 变量说明）
    page.goto(server.url('client.html'))
    wait_for(lambda: page.locator('#clientList tbody tr', has_text='tc_env_bash').count() > 0, desc='client row')
    page.locator('#clientList tbody tr', has_text='tc_env_bash').first.locator('button[data-action="edit"]').click()
    wait_for(lambda: page.locator('#envRows tr').count() > 0, desc='env rows')
    assert page.locator('#envRows .env-name').input_value() == 'TC_ENV_A'
    assert page.locator('#envRows .env-value').input_value() == 'alpha-9'
    assert page.locator('#envRows .env-desc').input_value() == ''

    # 6.1 UI 新增一行（未保存）→ 点「测试命令」：实时配置生效，测试成功；库中仍无该行
    page.click('#envAddBtn')
    wait_for(lambda: page.locator('#envRows tr').count() == 2, desc='env row added')
    page.locator('#envRows tr').nth(1).locator('.env-name').fill('TC_ENV_UI')
    page.locator('#envRows tr').nth(1).locator('.env-value').fill('ui-live')
    page.locator('#envRows tr').nth(1).locator('.env-desc').fill('界面新增未保存')
    page.click('#testBtn')
    wait_for(lambda: page.locator('#testModal').is_visible(), desc='test modal')
    page.click('button:has-text("运行测试")')
    wait_for(lambda: '✓' in page.locator('#testResult').inner_text(), desc='test ok with live env', timeout=15000)
    page.click('#testModal button:has-text("关闭")')
    st, c_live = ctx.api('/api/clients/%s' % c['clientId'], 'GET')
    assert st == 200 and len(c_live['clientEnv']) == 1, c_live.get('clientEnv')

    # 6.2 UI 保存：两行（含说明）→ 数组顺序保持，说明落库
    assert page.locator('#envRows tr').count() == 2, 'editor keeps live rows before save'
    page.click('button:has-text("保存")')
    wait_for(lambda: not page.locator('#envRows tr').nth(1).is_visible(), desc='editor closed', timeout=5000)
    st, c3 = ctx.api('/api/clients/%s' % c['clientId'], 'GET')
    assert st == 200 and c3['clientEnv'] == [
        {'name': 'TC_ENV_A', 'value': 'alpha-9', 'description': ''},
        {'name': 'TC_ENV_UI', 'value': 'ui-live', 'description': '界面新增未保存'},
    ], c3.get('clientEnv')

    # 6.3 列表详情：底部以表格展示环境变量（一行一对，含说明）
    page.locator('#clientList tbody tr', has_text='tc_env_bash').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible .env-detail-table tbody tr').count() == 2, desc='detail env table')
    detail_txt = page.locator('.detail-row:visible .env-detail').inner_text()
    assert 'TC_ENV_A' in detail_txt and 'alpha-9' in detail_txt, detail_txt
    assert 'TC_ENV_UI' in detail_txt and '界面新增未保存' in detail_txt, detail_txt

    # 7. 执行注入：bash 读到 clientEnv；已删除的键为空
    op = create_op(ctx, 'tc_env_op', 'bash', 'echo "A=$TC_ENV_A B=$TC_ENV_B"', timeout_seconds=20)
    st, run = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                      {'clientId': c['clientId'], 'inputs': {}, 'workspace': '/path/to/workspace'})
    assert st == 200, (st, run)
    body = wait_terminal(page.context, server.base, run['runId'])
    assert body['status'] == 'success', body
    raw = body['steps'][-1]['rawOutput'] or ''
    assert 'A=alpha-9' in raw, raw
    assert 'B=' in raw and 'B=beta-2' not in raw, raw

    # 8. 入参优先：同名入参覆盖 clientEnv
    st, run2 = ctx.api('/api/ops/%s/execute' % op['opId'], 'POST',
                       {'clientId': c['clientId'], 'inputs': {'TC_ENV_A': 'from-input'},
                        'workspace': '/path/to/workspace'})
    assert st == 200, (st, run2)
    body2 = wait_terminal(page.context, server.base, run2['runId'])
    assert body2['status'] == 'success', body2
    raw2 = body2['steps'][-1]['rawOutput'] or ''
    assert 'A=from-input' in raw2, raw2
