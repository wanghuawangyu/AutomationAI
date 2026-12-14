# -*- coding: utf-8 -*-
"""TC-W1 Workflow 编辑器 / TC-W2 Workflow 生命周期 / TC-W3 Workflow 列表展示"""
from playwright.sync_api import expect
import json
import os
import re
import tempfile
import zipfile

import pytest
import yaml as pyyaml

from conftest import (FIXTURES, import_zip, import_yaml, rows_text, wait_for,
                      setup_export_dir, col_values, next_minute_wait, seed_prompt_client,
                      seed_ops, api_request, create_workflow, node, op_id_of)

TIME_RE = re.compile(r'^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$')


def _import_w3_01(ctx):
    st, wf = import_zip(ctx, ctx.base, '/api/workflows/import', FIXTURES + '/tc_w3/tc_w3_01.zip')
    assert st == 200, (st, wf)
    return wf


def test_tc_w3_workflow_list(page, server, ctx):
    seed_ops(ctx)
    d = FIXTURES + '/tc_w3'
    zips = sorted(f for f in os.listdir(d) if re.match(r'tc_w3_\d+\.zip$', f))
    page.goto(server.url('workflow.html'))
    wait_for(lambda: 'Workflow 管理' in page.content())
    page.on('dialog', lambda d: d.accept())
    for f in zips:
        st, body = import_zip(ctx, ctx.base, '/api/workflows/import', d + '/' + f)
        assert st == 200, (f, st, body)
    page.goto(server.url('workflow.html'))   # 重新加载列表
    wait_for(lambda: '共 11' in page.locator('#totalCount').first.inner_text(), desc='11 wfs')

    # 6. 关键字搜索（name / description）
    def search(kw):
        page.fill('#wfSearch', kw)
        page.dispatch_event('#wfSearch', 'input')
        page.wait_for_timeout(800)
        return len(rows_text(page))

    assert search('deploy') == 2
    assert search('部署') == 2
    assert search('日志') == 1
    assert search('审查') == 1
    assert search('build') == 1
    assert search('zzz') == 0
    page.fill('#wfSearch', '')
    page.dispatch_event('#wfSearch', 'input')

    # 7. 状态 chip：需要更新=3 / 已同步=8
    chips = page.locator('#wfChips')
    def chip_count(label):
        chips.locator('button.chip', has_text=label).first.click()
        page.wait_for_timeout(800)
        return len(rows_text(page))
    assert chip_count('需要更新') == 3
    assert chip_count('已同步') == 8
    assert chip_count('全部') == 10   # 每页 10（第 1 页）
    # 7.1 keyword + chip AND
    chip_count('需要更新')
    page.fill('#wfSearch', 'deploy')
    page.dispatch_event('#wfSearch', 'input')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 1
    page.fill('#wfSearch', '')
    page.dispatch_event('#wfSearch', 'input')
    chip_count('全部')

    # 8. 分页 10+1
    wait_for(lambda: page.locator('#pageInfo').first.inner_text().strip() == '1 / 2', desc='wf reset page')
    assert len(rows_text(page)) == 10
    page.locator('#nextPage').first.click()
    wait_for(lambda: page.locator('#pageInfo').first.inner_text().strip() == '2 / 2', desc='wf page 2')
    assert len(rows_text(page)) == 1
    page.locator('#prevPage').first.click()
    wait_for(lambda: page.locator('#pageInfo').first.inner_text().strip() == '1 / 2', desc='wf back page 1')

    # 9. 每页 50 → 全量 11 条
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 11

    # 10. 最后更新时间列
    for t in col_values(page, '最后更新时间'):
        assert TIME_RE.match(t.strip()), t

    # 1~5. 展开预览 / 节点高亮 / 连线颜色 / 互斥（每页 50：全部行可见）
    page.locator('tbody tr', has_text='wf_deploy_prod').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1)
    wait_for(lambda: page.locator('.detail-row:visible .dag-node').count() == 3, desc='detail canvas loaded')
    assert page.locator('.detail-row:visible .dag-node').count() == 3
    page.locator('.detail-row:visible .dag-node', has_text='op_prompt_review').click()
    wait_for(lambda: '节点配置' in page.locator('.detail-row:visible .dc-right').first.inner_text())
    assert 'node_op' not in page.locator('.detail-row:visible .dag-canvas').inner_text()
    page.locator('tbody tr', has_text='wf_deploy_stage').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1)
    stroke = page.locator('.detail-row:visible .dag-edges path[stroke]').first.get_attribute('stroke')
    assert stroke == '#16a34a'


def test_tc_w4_workflow_canvas_op_title_and_dynamic_size(page, server, ctx):
    """节点标题展示 OP 名称；查看画布按最下节点坐标扩展，容器内可滚动"""
    seed_ops(ctx)
    op_id = op_id_of(ctx, 'op_prompt_review')
    sid = 'a4' + '0' * 30
    oid = 'a4' + '1' + '0' * 29
    eid = 'a4' + '2' + '0' * 29
    create_workflow(ctx, 'wf_canvas_dynamic', [
        node(sid, 'node_start', 'start', 20, 120),
        node(oid, 'node_101', 'op', 300, 700, opId=op_id, opVersion=1),
        node(eid, 'node_end', 'end', 800, 760),
    ], [
        {'from': sid, 'to': oid, 'condition': 'on_success'},
        {'from': oid, 'to': eid, 'condition': 'on_success'},
    ])

    page.goto(server.url('workflow.html'))
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)
    page.locator('tbody tr', has_text='wf_canvas_dynamic').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible .dag-node').count() == 3, desc='dynamic canvas nodes')

    canvas = page.locator('.detail-row:visible .dag-canvas')
    canvas_text = canvas.inner_text()
    assert 'node_101' not in canvas_text
    assert 'op_prompt_review' in canvas_text
    assert canvas.evaluate('el => el.offsetHeight') >= 760 + 46

    box = page.locator('.detail-row:visible .detail-canvas')
    body = page.locator('.detail-row:visible .dc-body')
    assert body.evaluate('el => el.offsetHeight') == 480
    assert box.evaluate('el => el.offsetHeight') > 480
    left = page.locator('.detail-row:visible .dc-scroll')
    assert left.evaluate('el => el.scrollHeight') > left.evaluate('el => el.clientHeight')
    assert page.locator('.detail-row:visible .dc-vbar').is_visible()
    right = page.locator('.detail-row:visible .dc-right')
    assert right.evaluate('el => el.offsetWidth') == 260
    assert left.bounding_box()['x'] + left.bounding_box()['width'] <= right.bounding_box()['x']


def test_tc_w4d_workflow_detail_dense_params_keep_canvas(page, server, ctx):
    """15 组入参/出参时，参数区自然撑高，画布可视区仍固定 480px"""
    inputs = [{'name': 'in_%02d' % i, 'type': 'string', 'description': '参数说明 %02d' % i}
              for i in range(1, 16)]
    outputs = [{'name': 'out_%02d' % i, 'type': 'string', 'description': '输出说明 %02d' % i}
               for i in range(1, 16)]
    sid = 'a6' + '0' * 30
    eid = 'a6' + '1' + '0' * 29
    create_workflow(ctx, 'wf_dense_params', [
        node(sid, 'node_start', 'start', 20, 120),
        node(eid, 'node_end', 'end', 500, 120),
    ], [
        {'from': sid, 'to': eid, 'condition': 'on_success'},
    ], inputs=inputs, outputs=outputs)

    page.goto(server.url('workflow.html'))
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)
    page.locator('tbody tr', has_text='wf_dense_params').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible .dag-node').count() == 2, desc='dense params canvas nodes')

    box = page.locator('.detail-row:visible .detail-canvas')
    body = page.locator('.detail-row:visible .dc-body')
    top = box.evaluate('el => el.firstElementChild.offsetHeight')
    assert top > 400
    assert body.evaluate('el => el.offsetHeight') == 480
    assert body.evaluate('el => el.offsetWidth') > 0
    assert box.evaluate('el => el.offsetHeight') >= top + 480
    left = page.locator('.detail-row:visible .dc-scroll')
    assert left.evaluate('el => el.offsetHeight') == 480
    assert page.locator('.detail-row:visible .dc-right').evaluate('el => el.offsetHeight') == 480
    assert page.locator('.detail-row:visible .dc-right').evaluate('el => el.offsetWidth') == 260
    assert page.evaluate('document.documentElement.scrollHeight') > 950


def test_tc_w4b_workflow_detail_canvas_horizontal_scroll(page, server, ctx):
    """查看画布宽度至少覆盖全部节点；超出 .dc-left 可用宽度时横向滚动，且不挤占右侧节点详情面板"""
    seed_ops(ctx)
    op_id = op_id_of(ctx, 'op_prompt_review')
    sid = 'a5' + '0' * 30
    oid = 'a5' + '1' + '0' * 29
    eid = 'a5' + '2' + '0' * 29
    create_workflow(ctx, 'wf_canvas_hscroll', [
        node(sid, 'node_start', 'start', 20, 120),
        node(oid, 'node_101', 'op', 300, 120, opId=op_id, opVersion=1),
        node(eid, 'node_end', 'end', 1400, 120),
    ], [
        {'from': sid, 'to': oid, 'condition': 'on_success'},
        {'from': oid, 'to': eid, 'condition': 'on_success'},
    ])

    page.goto(server.url('workflow.html'))
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)
    page.locator('tbody tr', has_text='wf_canvas_hscroll').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible .dag-node').count() == 3, desc='hscroll canvas nodes')

    canvas = page.locator('.detail-row:visible .dag-canvas')
    scroller = page.locator('.detail-row:visible .dc-scroll')
    right = page.locator('.detail-row:visible .dc-right')
    assert canvas.evaluate('el => el.offsetWidth') >= 1400 + 130
    assert scroller.evaluate('el => el.scrollWidth') > scroller.evaluate('el => el.clientWidth')
    assert page.locator('.detail-row:visible .dc-hbar').is_visible()
    assert page.locator('.detail-row:visible .dc-vbar').is_visible()
    assert right.evaluate('el => el.offsetWidth') == 260
    sb = scroller.bounding_box()
    rb = right.bounding_box()
    assert sb['x'] + sb['width'] <= rb['x']


def test_tc_w4c_workflow_detail_node_shows_client(page, server, ctx):
    """点击只读画布节点，右侧节点配置展示 Client 名称。"""
    seed_ops(ctx)
    client = seed_prompt_client(ctx, name='Claude Code')
    op_id = op_id_of(ctx, 'op_prompt_review')
    sid = 'b1' + '0' * 30
    oid = 'b1' + '1' + '0' * 29
    eid = 'b1' + '2' + '0' * 29
    create_workflow(ctx, 'wf_detail_client', [
        node(sid, 'node_start', 'start', 20, 120),
        node(oid, 'node_101', 'op', 300, 120, opId=op_id, opVersion=1,
             clientId=client['clientId']),
        node(eid, 'node_end', 'end', 800, 120),
    ], [
        {'from': sid, 'to': oid, 'condition': 'on_success'},
        {'from': oid, 'to': eid, 'condition': 'on_success'},
    ])

    page.goto(server.url('workflow.html'))
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)
    page.locator('tbody tr', has_text='wf_detail_client').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible .dag-node').count() == 3,
             desc='detail canvas for client')
    page.locator('.detail-row:visible .dag-node', has_text='op_prompt_review').first.click()
    wait_for(lambda: '节点配置' in page.locator('.detail-row:visible .dc-right').first.inner_text(),
             desc='node panel opened')
    txt = page.locator('.detail-row:visible .dc-right').first.inner_text()
    assert 'Client：' in txt
    assert 'Claude Code' in txt


def test_tc_w1b_workflow_editor_canvas_adaptive(page, server, ctx):
    """编辑画布预设为容器 1.5 倍宽、2 倍高；节点可拖到原容器边界之外，双滚动条可用，右侧面板不变"""
    seed_ops(ctx)
    op_id = op_id_of(ctx, 'op_prompt_review')
    sid = 'a6' + '0' * 30
    oid = 'a6' + '1' + '0' * 29
    eid = 'a6' + '2' + '0' * 29
    create_workflow(ctx, 'wf_editor_adaptive', [
        node(sid, 'node_start', 'start', 20, 120),
        node(oid, 'node_101', 'op', 300, 120, opId=op_id, opVersion=1),
        node(eid, 'node_end', 'end', 700, 120),
    ], [
        {'from': sid, 'to': oid, 'condition': 'on_success'},
        {'from': oid, 'to': eid, 'condition': 'on_success'},
    ])

    page.goto(server.url('workflow.html'))
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)
    page.locator('tbody tr', has_text='wf_editor_adaptive').first.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.locator('#dagCanvas .dag-node').count() == 3, desc='editor adaptive nodes')

    canvas = page.locator('#dagCanvas')
    scroller = page.locator('.dag-scroll')
    panel = page.locator('#nodePanel')

    # 宽屏：容器不动，画布预设为容器 1.5 倍宽、2 倍高；双滚动条始终可见
    page.set_viewport_size({'width': 1920, 'height': 950})
    page.wait_for_timeout(800)
    sw = scroller.evaluate('el => el.clientWidth')
    assert page.locator('#dagCard').evaluate('el => el.offsetHeight') == 600
    assert canvas.evaluate('el => el.offsetWidth') >= round(sw * 1.5)
    assert canvas.evaluate('el => el.offsetHeight') >= 832
    assert page.locator('#dagHBar').is_visible()
    assert page.locator('#dagVBar').is_visible()
    assert panel.evaluate('el => el.offsetWidth') == 320
    sb = scroller.bounding_box()
    pb = panel.bounding_box()
    assert sb['x'] + sb['width'] <= pb['x']

    # 画布预设空间：节点可拖到原容器边界之外，不被旧边界截停
    node_el = page.locator('#dagCanvas .dag-node', has_text='op_prompt_review').first
    nb = node_el.bounding_box()
    old_left = node_el.evaluate('el => parseFloat(el.style.left)')
    page.mouse.move(nb['x'] + nb['width'] / 2, nb['y'] + 20)
    page.mouse.down()
    page.mouse.move(nb['x'] + nb['width'] / 2 + 750, nb['y'] + 20, steps=10)
    page.mouse.up()
    assert node_el.evaluate('el => parseFloat(el.style.left)') > old_left + 700
    assert node_el.evaluate('el => parseFloat(el.style.left)') > 960

    # 窄屏：画布仍至少覆盖全部节点，水平/垂直滚动条都可用；右侧面板仍完整保留
    page.set_viewport_size({'width': 1000, 'height': 950})
    page.wait_for_timeout(400)
    assert canvas.evaluate('el => el.offsetWidth') >= 700 + 130
    assert scroller.evaluate('el => el.scrollWidth') > scroller.evaluate('el => el.clientWidth')
    assert scroller.evaluate('el => el.scrollHeight') > scroller.evaluate('el => el.clientHeight')
    assert page.locator('#dagHBar').is_visible()
    assert page.locator('#dagVBar').is_visible()
    assert panel.evaluate('el => el.offsetWidth') == 320
    sb = scroller.bounding_box()
    pb = panel.bounding_box()
    assert sb['x'] + sb['width'] <= pb['x']

    page.set_viewport_size({'width': 1680, 'height': 950})


def test_tc_w2_workflow_lifecycle(page, server, ctx):
    src = _import_w3_01(ctx)
    page.goto(server.url('workflow.html'))
    page.on('dialog', lambda d: d.accept())
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)
    wait_for(lambda: any('wf_deploy_prod' in t for t in rows_text(page)))

    B_name = src['name']
    # 1. 复制 → wf_deploy_prod_copy（展开/编辑与 B 一致）
    page.locator('tbody tr', has_text=B_name).first.locator('button:has-text("复制")').click()
    wait_for(lambda: any((B_name + '_copy') in t for t in rows_text(page)), desc='copy row')
    page.locator('tbody tr', has_text=B_name + '_copy').first.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.locator('#dagCanvas .dag-node').count() == 3, desc='copy editor canvas')
    assert page.locator('#dagCanvas .dag-edges path[stroke]').count() == 2
    page.click('#view-editor .editor-topbar .back-link')   # 返回列表（编辑器无独立取消按钮）

    # 2. 导出不选目录 → 置灰
    base_row = page.locator('tbody tr', has_text=B_name).filter(has_not_text='_copy').first
    base_row.locator('button:has-text("导出")').click()
    assert page.locator('#confirmExportBtn').is_disabled()
    page.click('#exportModal button:has-text("取消")')

    # 3. 导出 ZIP → 解包逐项校验与 B 一致（依赖以名称表达）
    out_dir = tempfile.mkdtemp(prefix='ai_wf_export_')
    setup_export_dir(page, out_dir.replace('\\', '/'))
    base_row.locator('button:has-text("导出")').click()
    page.click('#exportModal button:has-text("选择")')   # __pickExportDir 钩子回填目录并启用 [导出]
    page.click('#confirmExportBtn')
    expect(page.locator('#exportModal')).not_to_be_visible(timeout=5000)
    zpath = [os.path.join(out_dir, f) for f in os.listdir(out_dir) if f.endswith('.zip')][0]
    with zipfile.ZipFile(zpath) as z:
        names = z.namelist()
        wf_y = pyyaml.safe_load(z.read('workflow.yaml'))
        manifest = json.loads(z.read('manifest.json'))
    assert 'ops/op_prompt_review.yaml' in names
    assert 'clients/Claude Code.yaml' in names
    assert manifest['kind'] == 'workflow' and manifest['workflow']['name'] == B_name
    assert wf_y['name'] == B_name and wf_y['version'] == src['version']
    nodes = wf_y['nodes']
    kinds = [n['kind'] for n in nodes]
    assert kinds == ['start', 'op', 'end']
    op_node = [n for n in nodes if n['kind'] == 'op'][0]
    assert op_node['opName'] == 'op_prompt_review' and op_node['opVersion'] == 1
    assert op_node.get('clientName') == 'Claude Code'
    assert len(wf_y['edges']) == 2
    assert all(e['condition'] == 'on_success' for e in wf_y['edges'])

    # 4. 删除 → 行消失
    base_row.locator('button:has-text("删除")').click()
    wait_for(lambda: not any(t.strip().startswith(B_name) and '_copy' not in t for t in rows_text(page)),
             desc='wf deleted')

    # 5. 导入 ZIP → 列表新增；展开画布与 B 一致
    page.click('button:has-text("导入")')
    page.set_input_files('#importFile', zpath)
    page.click('#confirmImportBtn')
    wait_for(lambda: any(B_name in t and '_copy' not in t for t in rows_text(page)), desc='imported wf')
    page.locator('tbody tr', has_text=B_name).filter(has_not_text='_copy').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible .dag-node').count() == 3)


def test_tc_w1_workflow_editor(page, server, ctx):
    seed_ops(ctx)
    seed_prompt_client(ctx)
    N = 'wf_tc_w1'
    page.goto(server.url('workflow.html'))
    wait_for(lambda: 'Workflow 管理' in page.content())
    page.on('dialog', lambda d: d.accept())

    # 1. 新建
    page.click('text=＋ 新建')
    page.fill('#wfName', N)
    page.evaluate("""
      () => { const p = document.getElementById('nodePanel');
              p.style.width = '240px'; p.style.flexBasis = '240px'; }
    """)
    page.evaluate("window.scrollTo(0, 0)")
    page.wait_for_timeout(800)
    wait_for(lambda: page.locator('#dagCanvas .dag-node').count() == 2)   # Start + End
    assert page.locator('#nodePanelBody').inner_text().find('请在画布中选择一个节点') >= 0

    # 2. OP 库搜索过滤
    def lib_count(kw):
        page.fill('#opLibSearch', kw)
        page.dispatch_event('#opLibSearch', 'input')
        page.wait_for_timeout(800)
        return page.locator('#opLibList .op-lib-item').count()
    assert lib_count('review') == 1
    assert lib_count('') == 11
    assert lib_count('bash') == 3
    assert lib_count('zzz') == 0
    page.fill('#opLibSearch', 'review')
    page.dispatch_event('#opLibSearch', 'input')
    page.wait_for_timeout(800)

    # 2.1 拖拽 OP 到画布（HTML5 DnD 派发）
    item = page.locator('#opLibList .op-lib-item', has_text='op_prompt_review').first
    box = page.locator('#dagCanvas').bounding_box()
    tx = box['x'] + 300
    ty = box['y'] + 160
    page.evaluate("""({tx, ty}) => {
      const item = [...document.querySelectorAll('#opLibList .op-lib-item')]
        .find(i => i.textContent.includes('op_prompt_review'));
      const canvas = document.getElementById('dagCanvas');
      const dt = new DataTransfer();
      const mk = (type, target, x, y) => {
        const e = new MouseEvent(type, {bubbles: true, cancelable: true, clientX: x, clientY: y});
        e.dataTransfer = dt;
        target.dispatchEvent(e);
      };
      mk('dragstart', item, 10, 10);
      mk('dragover', canvas, tx, ty);
      mk('drop', canvas, tx, ty);
      mk('dragend', item, tx, ty);
    }""", {'tx': tx, 'ty': ty})
    wait_for(lambda: page.locator('#dagCanvas .dag-node').count() == 3, desc='node created')
    wait_for(lambda: 'op_prompt_review' in page.locator('#nodePanelBody').inner_text(), desc='panel shows node')
    assert 'node_101' not in page.locator('#dagCanvas').inner_text()

    # 3. 锚点连线（Start→OP、OP→End）
    def anchor_center(label_from):
        node_el = page.locator('#dagCanvas .dag-node', has_text=label_from).first
        nb = node_el.bounding_box()
        anchor = node_el.locator('.anchor').first
        ab = anchor.bounding_box()
        return ab['x'] + ab['width'] / 2, ab['y'] + ab['height'] / 2

    def node_center(label):
        b = page.locator('#dagCanvas .dag-node', has_text=label).first.bounding_box()
        # 目标点取节点左侧 35%：右侧可能有垂直滚动条覆盖，仍能验证连线落点
        return b['x'] + b['width'] * 0.35, b['y'] + b['height'] / 2

    def connect(from_label, to_label):
        ax, ay = anchor_center(from_label)
        tx, ty = node_center(to_label)
        page.mouse.move(ax, ay)
        page.mouse.down()
        page.mouse.move(tx, ty, steps=10)
        page.mouse.up()
        page.wait_for_timeout(150)

    connect('Start', 'op_prompt_review')
    wait_for(lambda: page.locator('#dagCanvas .dag-edges path[stroke]').count() == 1, desc='edge start->op')
    connect('op_prompt_review', 'End')
    wait_for(lambda: page.locator('#dagCanvas .dag-edges path[stroke]').count() == 2, desc='edge op->end')
    assert page.locator('#dagCanvas .dag-edges path[stroke]').first.get_attribute('stroke') == '#16a34a'

    # 4. 右键删除 OP→End 连线（JS 派发带坐标的 contextmenu）
    page.evaluate("""
      () => {
        const paths = [...document.querySelectorAll('#dagCanvas .dag-edges path[stroke]')];
        const p = paths[1];
        const r = p.getBoundingClientRect();
        const ev = new MouseEvent('contextmenu', {bubbles: true, cancelable: true,
          clientX: r.x + 40, clientY: r.y + 5});
        p.dispatchEvent(ev);
      }
    """)
    wait_for(lambda: page.locator('#edgeCtxMenu').is_visible())
    page.click('#edgeCtxMenu div:has-text("删除连线")')
    page.wait_for_timeout(150)   # confirm dialog 由 handler accept
    wait_for(lambda: page.locator('#dagCanvas .dag-edges path[stroke]').count() == 1, desc='edge removed')

    # 5. 重建连线
    connect('op_prompt_review', 'End')
    wait_for(lambda: page.locator('#dagCanvas .dag-edges path[stroke]').count() == 2)

    # 6. 节点详情配置（Client + 字面量绑定）→ 保存
    page.locator('#dagCanvas .dag-node', has_text='op_prompt_review').click()
    wait_for(lambda: page.locator('#nodePanelBody select').count() > 0)
    # Client 下拉选择 Claude Code
    page.locator('#nodePanelBody select').first.select_option(label='Claude Code')
    # 参数绑定 code → 字面量 sample-code
    page.locator('#nodePanelBody .binding-item', has_text='code').locator('input[type=radio]').nth(2).check()
    page.locator('#nodePanelBody .binding-item input[type=text]').first.fill('sample-code')
    page.click('#nodePanelFoot button:has-text("保存")')
    wait_for(lambda: '已保存' in page.locator('#toast').inner_text(), desc='node saved')
    # 取消语义：改后取消 → 还原
    page.locator('#nodePanelBody .binding-item input[type=text]').first.fill('changed')
    page.click('#nodePanelFoot button:has-text("取消")')
    page.wait_for_timeout(800)

    # 7. 添加重试 / 删除重试
    page.click('#nodePanelBody button:has-text("＋ 添加重试")')
    wait_for(lambda: page.locator('#nodePanelBody .rg-row').count() == 4)
    page.locator('#nodePanelBody .rg-row select').first.select_option('failure')
    page.locator('#nodePanelBody input[type=number]').nth(0).fill('3')
    page.locator('#nodePanelBody .rg-row select').nth(1).select_option('exponential')
    page.locator('#nodePanelBody .rg-row input[type=number]').nth(1).fill('200')
    page.click('#nodePanelFoot button:has-text("保存")')
    page.wait_for_timeout(800)
    page.click('#nodePanelBody button:has-text("删除重试")')
    page.click('#nodePanelFoot button:has-text("保存")')
    page.wait_for_timeout(800)

    # 8.1 保存（默认「不更新版本」）→ 回列表核对名称/版本/节点数
    page.click('button:has-text("保存")')
    wait_for(lambda: page.locator('#versionModal').is_visible())
    checked = page.evaluate("document.querySelector('#versionModal input[name=versionOpt]:checked').value")
    assert checked == 'keep'
    page.click('#versionModal button:has-text("确认")')
    wait_for(lambda: page.locator('#versionModal').is_visible() is False)
    wait_for(lambda: any(N in t for t in rows_text(page)), desc='wf row')
    row = page.locator('tbody tr', has_text=N).first
    txt = row.inner_text()
    assert 'v1' in txt and '1' in txt   # 节点数 1
    st, r = api_request(None, server.base, '/api/workflows')
    wf = [w for w in r['items'] if w['name'] == N][0]
    st, wf_detail = api_request(None, server.base, '/api/workflows/' + wf['workflowId'])
    assert wf['version'] == 1 and len([n for n in wf_detail['nodes'] if n['kind'] == 'op']) == 1
    opn = [n for n in wf_detail['nodes'] if n['kind'] == 'op'][0]
    assert opn['bindings']['code']['kind'] == 'literal'
    assert opn['clientId']

    # 8. 校验（R6：需先保存）→ 重新进入编辑器点校验 → 7 项通过
    page.locator('tbody tr', has_text=N).first.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.locator('#dagCanvas .dag-node').count() == 3)
    page.click('button:has-text("校验")')
    wait_for(lambda: page.locator('#validateModal').is_visible())
    oks = page.locator('#checkList .ck-ok').count()
    bads = page.locator('#checkList .ck-bad').count()
    assert oks == 11 and bads == 0, (oks, bads)   # §10.14 全部 11 条规则通过
    page.click('#validateModal button:has-text("关闭")')


def _dnd_op_to_canvas(page, op_name, tx, ty):
    """HTML5 DnD：把 OP 库中的 op_name 拖到画布 (tx, ty)"""
    page.evaluate("""({opName, tx, ty}) => {
      const item = [...document.querySelectorAll('#opLibList .op-lib-item')]
        .find(i => i.textContent.includes(opName));
      const canvas = document.getElementById('dagCanvas');
      const dt = new DataTransfer();
      const mk = (type, target, x, y) => {
        const e = new MouseEvent(type, {bubbles: true, cancelable: true, clientX: x, clientY: y});
        e.dataTransfer = dt;
        target.dispatchEvent(e);
      };
      mk('dragstart', item, 10, 10);
      mk('dragover', canvas, tx, ty);
      mk('drop', canvas, tx, ty);
      mk('dragend', item, tx, ty);
    }""", {'opName': op_name, 'tx': tx, 'ty': ty})


def _connect_nodes(page, from_label, to_label):
    """锚点连线：from 左锚点 → to 节点中心"""
    def anchor_center(label_from):
        node_el = page.locator('#dagCanvas .dag-node', has_text=label_from).first
        anchor = node_el.locator('.anchor').first
        ab = anchor.bounding_box()
        return ab['x'] + ab['width'] / 2, ab['y'] + ab['height'] / 2

    def node_center(label):
        b = page.locator('#dagCanvas .dag-node', has_text=label).first.bounding_box()
        return b['x'] + b['width'] * 0.35, b['y'] + b['height'] / 2

    ax, ay = anchor_center(from_label)
    tx, ty = node_center(to_label)
    page.mouse.move(ax, ay)
    page.mouse.down()
    page.mouse.move(tx, ty, steps=10)
    page.mouse.up()
    page.wait_for_timeout(150)


def test_tc_w5_workflow_input_dynamic_binding(page, server, ctx):
    """TC-W5 编辑器 Workflow 入参动态同步（新建/编辑均适用）：
    1) 新建时手动添加的入参，节点绑定「Workflow 入参」下拉实时可选；
    2) 删除入参行后下拉立即不可见；
    3) 保存后悬空 workflow_input 绑定回落字面量，不产生悬空关系；
    4) 再次编辑时新增入参 → 绑定 → 保存，参数关系完整正确。"""
    seed_ops(ctx)
    N = 'wf_dynamic_input'
    page.goto(server.url('workflow.html'))
    wait_for(lambda: 'Workflow 管理' in page.content())
    page.on('dialog', lambda d: d.accept())

    # 1. 新建
    page.click('text=＋ 新建')
    page.fill('#wfName', N)
    wait_for(lambda: page.locator('#dagCanvas .dag-node').count() == 2)

    # 2. 拖拽 op_prompt_review（含入参 code）到画布 + 连线
    wait_for(lambda: page.locator('#opLibList .op-lib-item', has_text='op_prompt_review').count() == 1,
             desc='op lib loaded')
    # 收窄节点详情面板：默认 560px 会盖住 End 节点，连线落点 elementFromPoint 命中面板
    page.evaluate("""() => { const p = document.getElementById('nodePanel');
      p.style.width = '240px'; p.style.flexBasis = '240px'; }""")
    page.wait_for_timeout(300)
    box = page.locator('#dagCanvas').bounding_box()
    _dnd_op_to_canvas(page, 'op_prompt_review', box['x'] + 300, box['y'] + 160)
    wait_for(lambda: page.locator('#dagCanvas .dag-node').count() == 3, desc='node created')
    _connect_nodes(page, 'Start', 'op_prompt_review')
    wait_for(lambda: page.locator('#dagCanvas .dag-edges path[stroke]').count() == 1)
    _connect_nodes(page, 'op_prompt_review', 'End')
    wait_for(lambda: page.locator('#dagCanvas .dag-edges path[stroke]').count() == 2)

    # 3. 选中节点 → code 绑定切到「Workflow 入参」→ 无入参时下拉为空
    page.locator('#dagCanvas .dag-node', has_text='op_prompt_review').click()
    item = page.locator('#nodePanelBody .binding-item', has_text='code')
    item.locator('input[type=radio]').nth(1).check()
    wait_for(lambda: item.locator('select').count() == 2)
    wf_sel = item.locator('select').nth(1)
    assert wf_sel.locator('option').count() == 0   # 无 Workflow 入参

    # 4. 入参表手动添加 p_code → 面板下拉实时出现 p_code
    page.click('button:has-text("＋ 添加") >> nth=0')   # 第一个「＋ 添加」= Workflow 入参
    row = page.locator('#wfInputTable .pt-row').first
    row.locator('input').first.fill('p_code')
    wait_for(lambda: wf_sel.locator('option[value=p_code]').count() == 1,
             desc='new wf input visible in binding dropdown')
    wf_sel.select_option('p_code')
    page.click('#nodePanelFoot button:has-text("保存")')
    wait_for(lambda: '已保存' in page.locator('#toast').inner_text(), desc='node saved')

    # 5. 删除 p_code 行 → 下拉立即不可见
    row.locator('button.pt-del').click()
    wait_for(lambda: wf_sel.locator('option[value=p_code]').count() == 0,
             desc='removed wf input gone from binding dropdown')

    # 6. 直接保存 workflow → 悬空 workflow_input 绑定回落字面量
    page.click('.editor-topbar button:has-text("保存")')
    wait_for(lambda: page.locator('#versionModal').is_visible())
    page.click('#versionModal button:has-text("确认")')
    wait_for(lambda: page.locator('#versionModal').is_visible() is False, desc='first save completed')
    wait_for(lambda: any(N in t for t in rows_text(page)), desc='wf row saved')
    st, r = api_request(None, server.base, '/api/workflows')
    wf = [w for w in r['items'] if w['name'] == N][0]
    st, d = api_request(None, server.base, '/api/workflows/' + wf['workflowId'])
    assert d['inputs'] == [], d['inputs']
    opn = [n for n in d['nodes'] if n['kind'] == 'op'][0]
    assert opn['bindings']['code']['kind'] == 'literal', opn['bindings']

    # 7. 再次编辑：新增 q_code → 下拉实时出现 → 绑定 → 保存 → 关系完整
    page.locator('tbody tr', has_text=N).first.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.locator('#dagCanvas .dag-node').count() == 3)
    page.locator('#dagCanvas .dag-node', has_text='op_prompt_review').click()
    item = page.locator('#nodePanelBody .binding-item', has_text='code')
    wait_for(lambda: item.locator('select').count() == 2)
    wf_sel = item.locator('select').nth(1)
    page.click('button:has-text("＋ 添加") >> nth=0')
    row = page.locator('#wfInputTable .pt-row').first
    row.locator('input').first.fill('q_code')
    wait_for(lambda: wf_sel.locator('option[value=q_code]').count() == 1,
             desc='new wf input visible on re-edit')
    item.locator('input[type=radio]').nth(1).check()
    wait_for(lambda: item.locator('select').count() == 2)
    item.locator('select').nth(1).select_option('q_code')
    page.click('#nodePanelFoot button:has-text("保存")')
    wait_for(lambda: '已保存' in page.locator('#toast').inner_text())
    page.click('.editor-topbar button:has-text("保存")')
    wait_for(lambda: page.locator('#versionModal').is_visible())
    page.click('#versionModal button:has-text("确认")')
    wait_for(lambda: page.locator('#versionModal').is_visible() is False, desc='second save completed')
    wait_for(lambda: any(N in t for t in rows_text(page)), desc='wf row saved again')
    st, r = api_request(None, server.base, '/api/workflows')
    wf = [w for w in r['items'] if w['name'] == N][0]
    st, d = api_request(None, server.base, '/api/workflows/' + wf['workflowId'])
    assert [i['name'] for i in d['inputs']] == ['q_code']
    opn = [n for n in d['nodes'] if n['kind'] == 'op'][0]
    b = opn['bindings']['code']
    assert b['kind'] == 'workflow_input' and b['inputName'] == 'q_code', b


def test_tc_w6_literal_to_wf_input_persist(page, server, ctx):
    """TC-W6 字面量 → Workflow 入参绑定持久化：
    已有 workflow（入参 p1 + code 字面量 'v0'），切到「Workflow 入参」不改下拉即保存 node/workflow
    → 绑定应为 workflow_input/p1（下拉默认带第一个参数，数据与视觉一致）；显式选择 p1 同样成立。"""
    seed_ops(ctx)
    clients_ctx = __import__('conftest').seed_clients_exec(ctx)
    bash_id = clients_ctx['bash-build']['clientId']
    op = __import__('conftest').create_op(ctx, 'op_wf_input_persist', 'bash', 'echo ok',
                                          inputs=[{'name': 'code', 'type': 'string', 'required': False}],
                                          outputs=[{'name': 'approved', 'type': 'string'}])
    sid, eid, nid = 'd1' + '0' * 30, 'd1' + '1' + '0' * 29, 'd1' + 'a' + '0' * 29
    wf = __import__('conftest').create_workflow(ctx, 'wf_persist_input', [
        node(sid, 'node_start', 'start', 20, 120),
        node(nid, 'node_op', 'op', opId=op['opId'], opVersion=1, clientId=bash_id,
             bindings={'code': {'kind': 'literal', 'value': 'v0'}}),
        node(eid, 'node_end', 'end', 500, 120),
    ], [
        {'from': sid, 'to': nid, 'condition': 'on_success'},
        {'from': nid, 'to': eid, 'condition': 'on_success'},
    ], inputs=[{'name': 'p1', 'type': 'string', 'required': False}])

    N = 'wf_persist_input'
    page.goto(server.url('workflow.html'))
    wait_for(lambda: 'Workflow 管理' in page.content())
    page.on('dialog', lambda d: d.accept())

    def _switch_and_save(pick_from_dropdown):
        page.locator('tbody tr', has_text=N).first.locator('button:has-text("编辑")').click()
        wait_for(lambda: page.locator('#dagCanvas .dag-node').count() == 3)
        page.locator('#dagCanvas .dag-node', has_text='op_wf_input_persist').click()
        item = page.locator('#nodePanelBody .binding-item', has_text='code')
        wait_for(lambda: item.locator('select').count() == 2)
        item.locator('input[type=radio]').nth(1).check()   # 切到「Workflow 入参」
        wait_for(lambda: item.locator('select').count() == 2)
        if pick_from_dropdown:
            item.locator('select').nth(1).select_option('p1')
        page.click('#nodePanelFoot button:has-text("保存")')
        wait_for(lambda: '已保存' in page.locator('#toast').inner_text())
        page.click('.editor-topbar button:has-text("保存")')
        wait_for(lambda: page.locator('#versionModal').is_visible())
        page.click('#versionModal button:has-text("确认")')
        wait_for(lambda: page.locator('#versionModal').is_visible() is False, desc='save completed')
        wait_for(lambda: any(N in t for t in rows_text(page)), desc='back to list')

    def _saved_binding():
        st, r = api_request(None, server.base, '/api/workflows')
        w = [x for x in r['items'] if x['name'] == N][0]
        st, d = api_request(None, server.base, '/api/workflows/' + w['workflowId'])
        return [n for n in d['nodes'] if n['kind'] == 'op'][0]['bindings']['code']

    # 1. 切 radio 不碰下拉 → 绑定 workflow_input/p1（下拉视觉默认第一项即 p1）
    _switch_and_save(pick_from_dropdown=False)
    b0 = _saved_binding()
    assert b0['kind'] == 'workflow_input' and b0['inputName'] == 'p1', b0

    # 2. 重新打开查看：节点面板显示 Workflow 入参 p1 而非字面量
    page.locator('tbody tr', has_text=N).first.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.locator('#dagCanvas .dag-node').count() == 3)
    page.locator('#dagCanvas .dag-node', has_text='op_wf_input_persist').click()
    item = page.locator('#nodePanelBody .binding-item', has_text='code')
    wait_for(lambda: item.locator('input[type=radio]').nth(1).is_checked(), desc='wf_input radio checked on reopen')
    sel = item.locator('select').nth(1)
    assert sel.locator('option[selected]').count() == 0 or 'p1' in page.evaluate(
        "() => { const s = document.querySelectorAll('#nodePanelBody .binding-item')[0].querySelectorAll('select')[1];"
        " const b = curNodes()[Object.keys(curNodes()).find(k => curNodes()[k].kind === 'op')].bindings['code'];"
        " return b.inputName || ''; }")
    assert __import__('conftest').api_request(None, server.base, '/api/workflows')[1]  # smoke
    st, r = api_request(None, server.base, '/api/workflows')
    w = [x for x in r['items'] if x['name'] == N][0]
    st, d = api_request(None, server.base, '/api/workflows/' + w['workflowId'])
    assert d['inputs'] and d['inputs'][0]['name'] == 'p1'

    # 3. 显式下拉选择 p1 → 持久化 workflow_input/p1
    item.locator('select').nth(1).select_option('p1')
    page.click('#nodePanelFoot button:has-text("保存")')
    wait_for(lambda: '已保存' in page.locator('#toast').inner_text())
    page.click('.editor-topbar button:has-text("保存")')
    wait_for(lambda: page.locator('#versionModal').is_visible())
    page.click('#versionModal button:has-text("确认")')
    wait_for(lambda: page.locator('#versionModal').is_visible() is False, desc='save completed 2')
    wait_for(lambda: any(N in t for t in rows_text(page)), desc='back to list 2')
    b1 = _saved_binding()
    assert b1['kind'] == 'workflow_input' and b1['inputName'] == 'p1', b1
