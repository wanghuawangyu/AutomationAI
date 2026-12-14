# -*- coding: utf-8 -*-
"""TC-R1 运行历史筛选与分页 / TC-R2a·b 全部导出 Excel / TC-R3 刷新机制"""
from playwright.sync_api import expect
import os
import re
import time

import openpyxl
import pytest

from conftest import (FIXTURES, rows_text_runs as rows_text, wait_for, setup_export_dir, col_values,
                      db_inject, next_minute_wait)

TIME_RE = re.compile(r'^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$')


@pytest.fixture()
def seeded(page, server):
    db_inject(server.run_dir, FIXTURES + '/tc_r1/seed.sql')
    page.goto(server.url('index.html'))
    wait_for(lambda: '共 11' in page.locator('#totalCount').inner_text(), desc='11 runs')
    return server


def _select(page, sel, value):
    page.select_option(sel, value)
    page.wait_for_timeout(600)


def test_tc_r1a_only_name_clickable(page, seeded):
    """运行历史列表：只有名称链接进入详情，整行和其他单元格不响应点击。"""
    page = seeded_page(page, seeded)
    page.evaluate(
        """() => {
            window.__runClicks = [];
            window.openRunById = function (id) { window.__runClicks.push(id); };
        }"""
    )
    row = page.locator('#view-list tbody tr:not(.detail-row)').first

    # 非名称单元格不触发详情
    row.locator('td').nth(1).click()
    assert page.evaluate('window.__runClicks.length') == 0

    # 行本身不再表现为可点击
    assert row.evaluate("el => getComputedStyle(el).cursor") != 'pointer'

    # 名称链接仍可进入详情
    row.locator('a.run-name').click()
    assert page.evaluate('window.__runClicks.length') == 1


def test_tc_r1b_runs_list_embeds_can_retry(page, server):
    """GET /api/runs 已返回 canRetry，运行历史首屏不再逐 Run 请求 can-retry。"""
    db_inject(server.run_dir, FIXTURES + '/tc_r1/seed.sql')
    st, runs = server.api('/api/runs')
    assert st == 200
    assert all('canRetry' in r and 'canRetryReason' in r for r in runs['items'])

    requests = []
    page.on('request', lambda r: requests.append(r.url))
    page.goto(server.url('index.html'))
    wait_for(lambda: '共 11' in page.locator('#totalCount').inner_text(), desc='11 runs for can-retry')
    page.wait_for_timeout(500)
    assert not [u for u in requests if '/can-retry' in u], requests


def test_tc_r1_runs_filters(page, seeded):
    page = seeded_page(page, seeded)
    def n():
        return len(rows_text(page))
    def search(kw):
        page.fill('#searchInput', kw)
        page.dispatch_event('#searchInput', 'input')
        page.wait_for_timeout(800)
        return n()

    # 0. 默认分页：11 条 → 1/2 页，首页 10 行，次页 1 行
    assert page.locator('#pageInfo').inner_text().strip() == '1 / 2'
    assert n() == 10
    page.locator('#nextPage').click()
    wait_for(lambda: page.locator('#pageInfo').inner_text().strip() == '2 / 2', desc='runs page 2')
    assert n() == 1
    page.locator('#prevPage').click()
    wait_for(lambda: page.locator('#pageInfo').inner_text().strip() == '1 / 2', desc='runs page 1')
    page.locator('#pageSize').first.select_option('50')

    # 1. keyword 仅 name / target 名称
    assert search('deploy') == 2
    assert search('hourly') == 2
    assert search('zzz') == 0
    page.fill('#searchInput', '')
    page.dispatch_event('#searchInput', 'input')

    # 2. 单维下拉
    _select(page, '#typeFilter', 'op');            assert n() == 6
    _select(page, '#typeFilter', 'workflow');      assert n() == 5
    _select(page, '#typeFilter', '');              assert n() == 11
    _select(page, '#sourceFilter', 'virtual');     assert n() == 3
    _select(page, '#sourceFilter', 'persistent');  assert n() == 8
    _select(page, '#sourceFilter', '');            assert n() == 11
    _select(page, '#triggerFilter', 'schedule');        assert n() == 4
    _select(page, '#triggerFilter', 'manual');          assert n() == 3
    _select(page, '#triggerFilter', 'single_op');       assert n() == 2
    _select(page, '#triggerFilter', 'single_workflow'); assert n() == 1
    _select(page, '#triggerFilter', 'retry');           assert n() == 1
    _select(page, '#triggerFilter', '');                assert n() == 11
    _select(page, '#statusFilter', 'success');   assert n() == 5
    _select(page, '#statusFilter', 'failed');    assert n() == 2
    _select(page, '#statusFilter', 'timeout');   assert n() == 1
    _select(page, '#statusFilter', 'cancelled'); assert n() == 1
    _select(page, '#statusFilter', 'running');   assert n() == 1
    _select(page, '#statusFilter', 'waiting');   assert n() == 1
    _select(page, '#statusFilter', '');          assert n() == 11
    _select(page, '#workspaceFilter', '/path/ws-001'); assert n() == 3
    _select(page, '#workspaceFilter', '/path/ws-002'); assert n() == 2
    _select(page, '#workspaceFilter', '/path/ws-003'); assert n() == 2
    _select(page, '#workspaceFilter', '/path/ws-004'); assert n() == 2
    _select(page, '#workspaceFilter', '/path/ws-005'); assert n() == 2
    _select(page, '#workspaceFilter', '');             assert n() == 11
    _select(page, '#versionFilter', '1'); assert n() == 4
    _select(page, '#versionFilter', '2'); assert n() == 3
    _select(page, '#versionFilter', '3'); assert n() == 1
    _select(page, '#versionFilter', '');  assert n() == 11
    # 2.1 virtual（job_version NULL）不匹配任何版本
    _select(page, '#versionFilter', '1')
    names = rows_text(page)
    assert not any('check_tests' in x for x in names)   # r1 virtual
    _select(page, '#versionFilter', '')

    # 3. 时间范围（started_at 相对注入时刻；waiting 不参与）
    for val, cnt in [('last_1h', 3), ('last_24h', 7), ('last_2d', 8), ('last_3d', 9),
                     ('last_5d', 10), ('last_30d', 10)]:
        _select(page, '#timeFilter', val); assert n() == cnt, (val, cnt)
    _select(page, '#timeFilter', '')

    # 4. 组合筛选 AND
    _select(page, '#typeFilter', 'op'); _select(page, '#statusFilter', 'success')
    assert n() == 4
    _select(page, '#typeFilter', ''); _select(page, '#statusFilter', '')
    _select(page, '#sourceFilter', 'persistent'); _select(page, '#triggerFilter', 'schedule')
    assert n() == 4
    _select(page, '#sourceFilter', ''); _select(page, '#triggerFilter', '')
    page.fill('#searchInput', 'deploy'); page.dispatch_event('#searchInput', 'input')
    _select(page, '#statusFilter', 'timeout')
    assert n() == 1
    page.fill('#searchInput', ''); page.dispatch_event('#searchInput', 'input')
    _select(page, '#statusFilter', '')

    # 6. 创建时间列（pageSize=50 时 11 行全显，含 waiting 行）
    times = col_values(page, '创建时间')
    assert len(times) == 11
    for t in times:
        assert TIME_RE.match(t.strip()), t


def seeded_page(page, server):
    return page


def _export(page, out_dir, filters_already=None):
    setup_export_dir(page, out_dir.replace('\\', '/'))
    page.click('button:has-text("全部导出")')
    page.click('#exportModal button:has-text("选择")')  # 钩子填充目录后确认按钮才可用
    page.click('#confirmExportBtn')
    expect(page.locator('#exportModal')).not_to_be_visible(timeout=6000)
    return [os.path.join(out_dir, f) for f in os.listdir(out_dir) if f.endswith('.xlsx')][0]


def test_tc_r2a_export_all(page, seeded):
    page = seeded_page(page, seeded)
    out_dir = os.path.join(seeded.run_dir, 'export_out')
    os.makedirs(out_dir, exist_ok=True)
    xlsx = _export(page, out_dir)
    # 文件名 job_result-{ts}-{count}.xlsx，count=11
    assert re.search(r'job_result-\d{17}-11\.xlsx$', os.path.basename(xlsx)), os.path.basename(xlsx)
    wb = openpyxl.load_workbook(xlsx)
    assert wb.sheetnames == ['运行历史', '运行明细']
    s1 = list(wb['运行历史'].values)
    s2 = list(wb['运行明细'].values)
    assert len(s1) == 12  # 表头 + 11 行
    assert s1[0] == ('runId', 'name', 'jobId', 'jobKind', 'jobVersion', 'triggeredBy', 'workspace',
                     'status', 'terminatedBy', 'startedAtMs', 'finishedAtMs', 'durationMs')
    assert len(s2) == 12  # 表头 + 11 steps
    assert s2[0][0] == 'recordId'
    import json as j
    row2 = s2[1]
    parsed = j.loads(row2[11])   # inputs 列为 JSON
    assert isinstance(parsed, dict)


def test_tc_r2b_export_filtered(page, seeded):
    page = seeded_page(page, seeded)
    _select(page, '#typeFilter', 'workflow')
    _select(page, '#statusFilter', 'failed')
    assert len(rows_text(page)) == 1
    out_dir = os.path.join(seeded.run_dir, 'export_out2')
    os.makedirs(out_dir, exist_ok=True)
    xlsx = _export(page, out_dir)
    assert re.search(r'-1\.xlsx$', os.path.basename(xlsx))
    wb = openpyxl.load_workbook(xlsx)
    s1 = list(wb['运行历史'].values)
    assert len(s1) == 2
    assert str(s1[1][1]).replace('"', '') == 'deploy_workflow', s1[1]
    # 另测 keyword=deploy → 2 条
    _select(page, '#typeFilter', '')
    _select(page, '#statusFilter', '')
    page.fill('#searchInput', 'deploy')
    page.dispatch_event('#searchInput', 'input')
    wait_for(lambda: len(rows_text(page)) == 2, desc='runs keyword deploy')
    assert len(rows_text(page)) == 2
    out_dir2 = os.path.join(seeded.run_dir, 'export_out3')
    os.makedirs(out_dir2, exist_ok=True)
    setup_export_dir(page, out_dir2.replace('\\', '/'))
    page.click('button:has-text("全部导出")')
    page.click('#exportModal button:has-text("选择")')  # 钩子填充目录后确认按钮才可用
    page.click('#confirmExportBtn')
    expect(page.locator('#exportModal')).not_to_be_visible(timeout=6000)
    xlsx2 = [os.path.join(out_dir2, f) for f in os.listdir(out_dir2) if f.endswith('.xlsx')][0]
    assert re.search(r'-2\.xlsx$', os.path.basename(xlsx2))
    s1 = list(openpyxl.load_workbook(xlsx2)['运行历史'].values)
    assert len(s1) == 3


def test_tc_r3_refresh(page, seeded):
    page = seeded_page(page, seeded)
    # 将前端轮询间隔调为 800ms
    st, _ = seeded.api('/api/settings', 'PUT', {'general': {'poll_interval_ms': '800'}})
    assert st == 200
    page.reload()
    wait_for(lambda: '共 11' in page.locator('#totalCount').inner_text())

    # 1. 自动刷新（默认开）→ 新 Run 出现后列表自动更新
    db_inject(seeded.run_dir, FIXTURES + '/tc_j2/seed.sql')  # 无 job_log_scan Job → SQL 行不插入；改用直接插一条
    conn = __import__('sqlite3').connect(os.path.join(seeded.run_dir, 'data', 'data.db'))
    now = int(time.time() * 1000)
    conn.execute("INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)"
                 " VALUES('rz1','jz','virtual',NULL,'single_op','op','opz',1,'zz_probe','zz_probe','{}','/path/ws-9','success',?,?)",
                 (str(now), str(now)))
    conn.commit(); conn.close()
    wait_for(lambda: '共 12' in page.locator('#totalCount').inner_text(), timeout=6000, desc='auto refresh picks up')

    # 2. 关闭自动刷新 → 列表不再变化
    page.click('#autoRefresh')
    conn = __import__('sqlite3').connect(os.path.join(seeded.run_dir, 'data', 'data.db'))
    now = int(time.time() * 1000)
    conn.execute("INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)"
                 " VALUES('rz2','jz','virtual',NULL,'single_op','op','opz',1,'zz_probe2','zz_probe2','{}','/path/ws-9','success',?,?)",
                 (str(now), str(now)))
    conn.commit(); conn.close()
    page.wait_for_timeout(2000)
    assert '共 12' in page.locator('#totalCount').inner_text()

    # 3. 手动刷新 → 立即加载
    page.click('button:has-text("刷新")')
    wait_for(lambda: '共 13' in page.locator('#totalCount').inner_text(), desc='manual refresh')

    # 4. poll_interval_ms=5000 → 5s 周期（开关重新开启后重建定时器）
    page.evaluate("window.__pickExportDir = undefined")
    seeded.api('/api/settings', 'PUT', {'general': {'poll_interval_ms': '5000'}})
    page.reload()
    wait_for(lambda: '共 13' in page.locator('#totalCount').inner_text())


def test_tc_r4_retry_and_rerun_from_list(page, server, ctx):
    """TC-R4 列表页直接点「重试 / 重跑」：列表数据不进 RUN_BY_ID 全局缓存（懒加载契约），
    处理器须按 runId 实时拉详情后再判定，不得误报「Run 不存在」。"""
    from conftest import (BASH_PATH, seed_clients_exec, create_op, create_workflow, node, wait_terminal)
    clients = seed_clients_exec(ctx)
    bash_id = clients['bash-build']['clientId']
    ok_op = create_op(ctx, 'r4_ok_op', 'bash', 'echo ok', timeout_seconds=30)
    fail_op = create_op(ctx, 'r4_fail_op', 'bash', 'exit 1', timeout_seconds=30)
    sid, eid = 'c1' + '0' * 30, 'c1' + '1' + '0' * 29
    wf = create_workflow(ctx, 'r4_fail_wf', [
        node(sid, 'node_start', 'start', 20, 120),
        node('c1' + 'a' + '0' * 29, 'node_fail', 'op', opId=fail_op['opId'], opVersion=1, clientId=bash_id, bindings={}),
        node(eid, 'node_end', 'end', 500, 120),
    ], [
        {'from': sid, 'to': 'c1' + 'a' + '0' * 29, 'condition': 'on_success'},
        {'from': 'c1' + 'a' + '0' * 29, 'to': eid, 'condition': 'on_success'},
    ])
    # 失败 workflow run（无 failure 出边 → failed_no_outgoing 锚点）
    st, r = ctx.api('/api/workflows/%s/execute' % wf['workflowId'], 'POST', {'inputs': {}, 'workspace': '/tmp'})
    assert st == 200, (st, r)
    wf_run = wait_terminal(ctx, server.base, r['runId'], statuses=('failed',))
    assert wf_run['status'] == 'failed'
    # 成功 OP run（单次执行需指定 client）
    st, r2 = ctx.api('/api/ops/%s/execute' % ok_op['opId'], 'POST', {'inputs': {}, 'workspace': '/tmp', 'clientId': bash_id})
    assert st == 200, (st, r2)
    op_run = wait_terminal(ctx, server.base, r2['runId'], statuses=('success',))

    alerts = []
    page.on('dialog', lambda d: (alerts.append(d.message), d.accept()))
    page.goto(server.url('index.html'))
    wait_for(lambda: '共 2' in page.locator('#totalCount').inner_text(), desc='2 runs')

    # 1. failed workflow run 行点「重试」→ 弹窗出现并显示重试起点（修复前误报 Run 不存在）
    wf_row = page.locator('#view-list tbody tr', has_text='r4_fail_wf').first
    retry_btn = wf_row.locator('button:has-text("重试")')
    wait_for(lambda: retry_btn.count() == 1 and retry_btn.is_enabled(), desc='retry enabled (can-retry authoritative)')
    retry_btn.click()
    wait_for(lambda: page.locator('#retryModal').is_visible(), desc='retry modal opens from list')
    wait_for(lambda: page.locator('#retryAnchorList .retry-anchor-item').count() >= 1,
             desc='anchors listed in retry modal')
    page.click('#retryModal button:has-text("取消")')
    wait_for(lambda: page.locator('#retryModal').is_visible() is False)

    # 2. success OP run 行点「重跑」→ 弹窗出现（修复前误报 不可重跑：Run 不存在）
    op_row = page.locator('#view-list tbody tr', has_text='r4_ok_op').first
    rerun_btn = op_row.locator('button:has-text("重跑")')
    wait_for(lambda: rerun_btn.count() == 1 and rerun_btn.is_enabled(), desc='rerun enabled')
    rerun_btn.click()
    wait_for(lambda: page.locator('#rerunModal').is_visible(), desc='rerun modal opens from list')
    page.click('#rerunModal button:has-text("取消")')

    assert not [a for a in alerts if 'Run 不存在' in a or '不可重' in a], alerts
