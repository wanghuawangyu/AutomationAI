# -*- coding: utf-8 -*-
"""TC-C1a..d Client 生命周期（往返保真） + TC-C2 Client 列表展示"""
from playwright.sync_api import expect
import re
import time

import pytest
import yaml as pyyaml

from conftest import (FIXTURES, api_request, import_yaml, rows_text, wait_for, BASH_PATH, PY_PATH, PS_PATH,
                      setup_export_dir, col_values, seed_prompt_client)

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
        page.wait_for_timeout(300)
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
        page.wait_for_timeout(300)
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
    page.wait_for_timeout(120)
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
    page.wait_for_timeout(300)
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
