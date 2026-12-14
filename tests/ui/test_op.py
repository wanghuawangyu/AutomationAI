# -*- coding: utf-8 -*-
"""TC-O1a..d OP 生命周期 + TC-O2 OP 列表展示"""
from playwright.sync_api import expect
import os
import re
import tempfile

import pytest
import yaml as pyyaml

from conftest import (FIXTURES, import_yaml, rows_text, wait_for, setup_export_dir,
                      col_values, seed_prompt_client)

TIME_RE = re.compile(r'^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$')

O1_SPECS = {
    'prompt': dict(name='tc_o1a_prompt', desc='TC-O1a prompt 生命周期', type='prompt', timeout='300',
                   content='在当前工作区运行测试，并输出结果 JSON',
                   inputs=[{'name': 'test_cmd', 'type': 'string', 'required': True, 'default': None, 'description': '测试命令'}],
                   outputs=[{'name': 'passed', 'type': 'string', 'description': '是否通过'}]),
    'bash': dict(name='tc_o1b_bash', desc='TC-O1b bash 生命周期', type='bash', timeout='60',
                 content='#!/usr/bin/env bash\nnpm run lint',
                 inputs=[{'name': 'target', 'type': 'string', 'required': True, 'default': None, 'description': '检查目标'}],
                 outputs=[{'name': 'issues', 'type': 'string', 'description': '问题列表'}]),
    'python': dict(name='tc_o1c_python', desc='TC-O1c python 生命周期', type='python', timeout='300',
                   content='print("ok")',
                   inputs=[{'name': 'source', 'type': 'string', 'required': True, 'default': None, 'description': '数据源'}],
                   outputs=[{'name': 'count', 'type': 'string', 'description': '处理条数'}]),
    'powershell': dict(name='tc_o1d_powershell', desc='TC-O1d powershell 生命周期', type='powershell', timeout='60',
                       content='Write-Output "ok"',
                       inputs=[{'name': 'endpoint', 'type': 'string', 'required': True, 'default': None, 'description': '服务地址'}],
                       outputs=[{'name': 'ok', 'type': 'string', 'description': '是否成功'}]),
}


def _fill_editor(page, spec):
    page.fill('#opName', spec['name'])
    page.fill('#opDesc', spec['desc'])
    page.fill('#opTimeout', spec['timeout'])
    # 入参/出参：清空表格后添加一行
    page.evaluate("document.getElementById('inputTable').innerHTML = '';")
    page.evaluate("document.getElementById('outputTable').innerHTML = '';")
    page.click('#inputTable', position=None) if False else None
    page.click('button:has-text("＋ 添加") >> nth=0')  # 入参添加
    page.locator('#inputTable .pt-row input').nth(0).fill(spec['inputs'][0]['name'])
    page.locator('#inputTable .pt-row select').nth(1).select_option('是')  # required
    page.locator('#inputTable .pt-row input').nth(2).fill(spec['inputs'][0]['description'] or '')
    page.click('button:has-text("＋ 添加") >> nth=1')  # 出参添加
    page.locator('#outputTable .pt-row input').nth(0).fill(spec['outputs'][0]['name'])
    page.locator('#outputTable .pt-row input').nth(1).fill(spec['outputs'][0]['description'])
    page.check('input[name="opType"][value="%s"]' % spec['type'])
    page.evaluate("t => switchType(t)", spec['type'])
    page.fill('#contentArea', spec['content'])


def _read_editor(page):
    t = page.evaluate("document.querySelector('input[name=\"opType\"]:checked').value")
    return {
        'name': page.input_value('#opName'), 'desc': page.input_value('#opDesc'),
        'timeout': page.input_value('#opTimeout'), 'type': t,
        'content': page.input_value('#contentArea'),
        'input0': page.locator('#inputTable .pt-row input').nth(0).input_value(),
        'output0': page.locator('#outputTable .pt-row input').nth(0).input_value(),
    }


def _row(page, name):
    return page.locator('#opListBody tbody tr, tbody tr', has_text=name).first


@pytest.mark.parametrize('ctype', list(O1_SPECS.keys()))
def test_tc_o1_op_lifecycle(page, server, ctx, ctype):
    spec = O1_SPECS[ctype]
    B = dict(spec)
    page.goto(server.url('op.html'))
    wait_for(lambda: 'OP 管理' in page.content())
    page.on('dialog', lambda d: d.accept())

    # 1. 新建保存
    page.click('text=＋ 新建')
    _fill_editor(page, spec)
    page.click('button:has-text("保存")')
    wait_for(lambda: page.locator('#versionModal').is_visible())
    page.click('#versionModal button:has-text("确认")')
    wait_for(lambda: any(spec['name'] in t for t in rows_text(page)), desc='op row')
    # 列表行展示：类型 / 超时 300s / 描述
    row = page.locator('tbody tr', has_text=spec['name']).first
    row_text = row.inner_text()
    assert spec['type'] in row_text and ('%ss' % spec['timeout']) in row_text and spec['desc'] in row_text

    # 2. 编辑回显一致性
    row.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#opName') == spec['name'])
    got = _read_editor(page)
    assert got['name'] == B['name'] and got['desc'] == B['desc']
    assert got['timeout'] == B['timeout'] and got['type'] == B['type']
    assert got['content'] == B['content']
    assert got['input0'] == B['inputs'][0]['name'] and got['output0'] == B['outputs'][0]['name']
    page.click('button:has-text("取消")')

    # 3. 复制 → 副本行；副本编辑与 B 一致（名称 _copy）
    page.locator('tbody tr', has_text=spec['name']).first.locator('button:has-text("复制")').click()
    wait_for(lambda: any((spec['name'] + '_copy') in t for t in rows_text(page)), desc='copy row')
    page.locator('tbody tr', has_text=spec['name'] + '_copy').first.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#opName') == spec['name'] + '_copy')
    got = _read_editor(page)
    assert got['name'] == B['name'] + '_copy' and got['type'] == B['type'] and got['content'] == B['content']
    page.click('button:has-text("取消")')

    # 4. 导出不选目录 → 置灰
    base_row = page.locator('tbody tr', has_text=spec['name']).filter(has_not_text='_copy').first
    base_row.locator('button:has-text("导出")').click()
    assert page.locator('#confirmExportBtn').is_disabled()
    page.click('#exportModal button:has-text("取消")')

    # 5. 导出 → YAML 与 B 一致（含 timeoutSeconds / inputs / outputs / content）
    out_dir = tempfile.mkdtemp(prefix='ai_op_export_')
    setup_export_dir(page, out_dir.replace('\\', '/'))
    base_row.locator('button:has-text("导出")').click()
    page.click('#exportModal button:has-text("选择")')   # __pickExportDir 钩子回填目录并启用 [导出]
    page.click('#confirmExportBtn')
    expect(page.locator('#exportModal')).not_to_be_visible(timeout=5000)
    yaml_path = [os.path.join(out_dir, f) for f in os.listdir(out_dir) if f.endswith('.yaml')][0]
    with open(yaml_path, encoding='utf-8') as f:
        exported = pyyaml.safe_load(f)
    assert exported['name'] == B['name'] and exported['type'] == B['type']
    assert int(exported['timeoutSeconds']) == int(B['timeout'])
    assert exported['content'].strip() == B['content']
    assert exported['inputs'][0]['name'] == B['inputs'][0]['name']
    assert exported['outputs'][0]['name'] == B['outputs'][0]['name']

    # 6. 删除 → 行消失
    base_row.locator('button:has-text("删除")').click()
    wait_for(lambda: not any(t.strip() == spec['name'] or (spec['name'] in t and '_copy' not in t)
                             for t in rows_text(page)), desc='op deleted')

    # 7. 导入 YAML → 列表新增；查看/编辑与 B 一致
    page.click('button:has-text("导入")')
    page.set_input_files('#importFile', yaml_path)
    page.click('#confirmImportBtn')
    wait_for(lambda: any(spec['name'] in t for t in rows_text(page)), desc='imported op')
    page.locator('tbody tr', has_text=spec['name']).filter(has_not_text='_copy').first \
        .locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1)
    wait_for(lambda: spec['desc'] in page.locator('.detail-row:visible').inner_text(), desc='op detail loaded')
    detail = page.locator('.detail-row:visible').inner_text()
    assert spec['type'] in detail and spec['desc'] in detail and B['inputs'][0]['name'] in detail
    page.locator('tbody tr', has_text=spec['name']).filter(has_not_text='_copy').first \
        .locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#opName') == spec['name'])
    got = _read_editor(page)
    assert got['name'] == B['name'] and got['content'] == B['content'] and got['timeout'] == B['timeout']


def test_tc_o2_op_list(page, server, ctx):
    d = FIXTURES + '/tc_o2'
    files = sorted(f for f in os.listdir(d) if re.match(r'tc_o2_\d+\.yaml$', f))
    page.goto(server.url('op.html'))
    wait_for(lambda: 'OP 管理' in page.content())
    page.on('dialog', lambda d: d.accept())
    for f in files:
        page.click('button:has-text("导入")')
        page.set_input_files('#importFile', d + '/' + f)
        page.click('#confirmImportBtn')
        page.wait_for_timeout(60)
    wait_for(lambda: '共 11' in page.locator('#totalCount').first.inner_text(), desc='11 ops')

    # 1~3 展开/折叠
    page.locator('tbody tr', has_text='op_bash_clean').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1)
    wait_for(lambda: '清理缓存' in page.locator('.detail-row:visible').inner_text(), desc='op detail loaded')
    assert '清理缓存' in page.locator('.detail-row:visible').inner_text()
    page.locator('tbody tr', has_text='op_bash_build').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1)

    # 4. 关键字搜索（name / type / description）
    def search(kw):
        page.fill('#opSearch', kw)
        page.dispatch_event('#opSearch', 'input')
        page.wait_for_timeout(800)
        return len(rows_text(page))

    assert search('gemini') == 1
    assert search('缓存') == 1            # description 命中
    assert search('部署') == 2            # 部署到生产 / 部署脚本
    assert search('bash') == 3
    assert search('python') == 2
    assert search('powershell') == 2
    assert search('prompt') == 4
    assert search('zzz') == 0
    page.fill('#opSearch', '')
    page.dispatch_event('#opSearch', 'input')

    # 6. 分页 10+1
    wait_for(lambda: page.locator('#pageInfo').first.inner_text().strip() == '1 / 2', desc='op reset page')
    assert len(rows_text(page)) == 10
    page.locator('#nextPage').first.click()
    wait_for(lambda: page.locator('#pageInfo').first.inner_text().strip() == '2 / 2', desc='op page 2')
    assert len(rows_text(page)) == 1

    # 7. 每页 50
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 11

    # 8. 最后更新时间列
    for t in col_values(page, '最后更新时间'):
        assert TIME_RE.match(t.strip()), t


def test_tc_o3_op_detail_content_scroll(page, server, ctx):
    """TC-O3 行内查看详情正文限高 480px：超长脚本正文容器内部滚动，不撑开详情。"""
    from conftest import create_op
    lines = '\n'.join('echo step_%03d' % i for i in range(1, 201))   # 200 行脚本
    create_op(ctx, 'op_long_content', 'bash', lines, timeout_seconds=30)
    page.goto(server.url('op.html'))
    wait_for(lambda: 'OP 管理' in page.content())
    page.locator('tbody tr', has_text='op_long_content').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1)
    wait_for(lambda: page.locator('.detail-row:visible .detail-content-scroll').count() == 1,
             desc='content scroll container')
    box = page.locator('.detail-row:visible .detail-content-scroll')
    metrics = box.evaluate("el => ({client: el.clientHeight, scroll: el.scrollHeight, max: parseInt(getComputedStyle(el).maxHeight, 10)})")
    assert metrics['max'] == 480, metrics
    assert metrics['client'] <= 480, metrics
    assert metrics['scroll'] > metrics['client'], metrics   # 内容超出 → 内部滚动生效
    assert 'echo step_200' in box.inner_text()              # 内容完整渲染（滚动可查看）
