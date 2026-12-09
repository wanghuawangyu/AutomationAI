# -*- coding: utf-8 -*-
"""TC-J1 Job 生命周期 / TC-J2 Job 列表展示 / TC-J3 启用/禁用"""
from playwright.sync_api import expect
import json
import os
import re
import sqlite3
import tempfile
import time
import zipfile

import pytest
import yaml as pyyaml

from conftest import (FIXTURES, import_zip, import_yaml, rows_text, wait_for, setup_export_dir, wait_terminal,
                      col_values, next_minute_wait, seed_ops, seed_prompt_client,
                      create_job, create_workflow, node, api_request, db_inject,
                      job_id_of, op_id_of, client_id_of, wf_id_of)

TIME_RE = re.compile(r'^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$')


def test_tc_j1_job_lifecycle(page, server, ctx):
    seed_ops(ctx, {'tc_o2_01.yaml'})
    seed_prompt_client(ctx)
    page.goto(server.url('job.html'))
    wait_for(lambda: 'Job 管理' in page.content())
    page.on('dialog', lambda d: d.accept())
    N = 'tc_j1'

    # 1. 新建（target=op + client + 工作区 + 初始入参 + 手动 + 跳过）
    page.click('text=＋ 新建')
    page.fill('#jobName', N)
    page.fill('#jobDesc', 'TC-J1 生命周期')
    page.check('input[name="targetKind"][value="op"]')
    page.evaluate("switchTarget('op')")
    wait_for(lambda: 'op_prompt_review' in page.locator('#opSelect option').all_inner_texts(), desc='opSelect filled')
    page.select_option('#opSelect', label='op_prompt_review')
    page.wait_for_timeout(100)
    wait_for(lambda: 'Claude Code' in page.locator('#clientSelect option').all_inner_texts(), desc='clientSelect filled')
    page.select_option('#clientSelect', label='Claude Code')
    page.fill('#jobWorkspace', '/path/to/workspace')
    page.fill('#inputTable input[data-name="code"]', 'j1-code')
    page.check('input[name="triggerKind"][value="manual"]')
    page.evaluate("switchTrigger('manual')")
    page.select_option('#concurrency', 'skip')
    page.click('button:has-text("保存")')
    wait_for(lambda: page.locator('#versionModal').is_visible())
    page.click('#versionModal button:has-text("确认")')
    wait_for(lambda: any(N in t for t in rows_text(page)), desc='job row')
    row = page.locator('tbody tr', has_text=N).first
    txt = row.inner_text()
    assert '手动' in txt
    assert row.locator('td').nth(3).inner_text().strip() == '-', '非 Cron 的启用列应显示短横杠'
    toggle = row.locator('button[data-action="toggle-job"]')
    assert toggle.count() == 1, '手动任务应保留一个占位启停按钮以保持列对齐'
    assert toggle.is_disabled(), '手动任务的启停按钮应置灰'
    assert toggle.inner_text().strip() == '禁用'
    assert row.locator('button:has-text("启用")').count() == 0, '手动任务不应展示可点击的启用按钮'
    assert 'op_prompt_review' not in txt, 'Target 列已移除，行内不应展示目标名称'

    # 2. 编辑回显一致性
    row.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#jobName') == N)
    assert page.input_value('#jobDesc') == 'TC-J1 生命周期'
    assert page.evaluate("document.querySelector('input[name=targetKind]:checked').value") == 'op'
    assert page.evaluate("document.getElementById('opSelect').selectedOptions[0].text") == 'op_prompt_review'
    assert page.evaluate("document.getElementById('clientSelect').selectedOptions[0].text") == 'Claude Code'
    assert page.input_value('#jobWorkspace') == '/path/to/workspace'
    assert page.input_value('#inputTable input[data-name="code"]') == 'j1-code'
    assert page.evaluate("document.querySelector('input[name=triggerKind]:checked').value") == 'manual'
    assert page.input_value('#concurrency') == 'skip'
    page.click('button:has-text("取消")')

    # 3. 复制 → 自动进入编辑界面（字段一致，名称 _copy）→ 保存创建副本
    row.locator('button:has-text("复制")').click()
    wait_for(lambda: page.input_value('#jobName') == N + '_copy', desc='copy editor')
    assert page.input_value('#jobWorkspace') == '/path/to/workspace'
    page.click('button:has-text("保存")')
    wait_for(lambda: page.locator('#versionModal').is_visible())
    page.click('#versionModal button:has-text("确认")')
    wait_for(lambda: any((N + '_copy') in t for t in rows_text(page)), desc='copy row')

    # 4. 导出不选目录 → 置灰
    base_row = page.locator('tbody tr', has_text=N).filter(has_not_text='_copy').first
    base_row.locator('button:has-text("导出")').click()
    assert page.locator('#confirmExportBtn').is_disabled()
    page.click('#exportModal button:has-text("取消")')

    # 5. 导出 ZIP → 解包校验与 B 一致
    out_dir = tempfile.mkdtemp(prefix='ai_job_export_')
    setup_export_dir(page, out_dir.replace('\\', '/'))
    base_row.locator('button:has-text("导出")').click()
    page.click('#exportModal button:has-text("选择")')   # __pickExportDir 钩子回填目录并启用 [导出]
    page.click('#confirmExportBtn')
    expect(page.locator('#exportModal')).not_to_be_visible(timeout=5000)
    zpath = [os.path.join(out_dir, f) for f in os.listdir(out_dir) if f.endswith('.zip')][0]
    with zipfile.ZipFile(zpath) as z:
        names = z.namelist()
        job_y = pyyaml.safe_load(z.read('job.yaml'))
        manifest = json.loads(z.read('manifest.json'))
    assert 'ops/op_prompt_review.yaml' in names and 'clients/Claude Code.yaml' in names
    assert manifest['kind'] == 'job'
    assert manifest['target']['kind'] == 'op' and manifest['target']['name'] == 'op_prompt_review'
    assert job_y['name'] == N and job_y['workspace'] == '/path/to/workspace'
    assert job_y['target']['kind'] == 'op' and job_y['target']['opName'] == 'op_prompt_review'
    assert job_y['target'].get('clientName') == 'Claude Code'
    assert job_y['trigger']['kind'] == 'manual' and job_y['inputs'] == {'code': 'j1-code'}

    # 6. 删除 → 行消失
    base_row.locator('button:has-text("删除")').click()
    wait_for(lambda: not any(t.strip().startswith(N) and '_copy' not in t for t in rows_text(page)),
             desc='job deleted')

    # 7. 导入 ZIP → 新增（version 重置 v1）；展开详情 + 编辑回显与 B 一致
    page.click('button:has-text("导入")')
    page.set_input_files('#importFile', zpath)
    page.click('#confirmImportBtn')
    wait_for(lambda: any(N in t and '_copy' not in t for t in rows_text(page)), desc='imported job')
    row = page.locator('tbody tr', has_text=N).filter(has_not_text='_copy').first
    assert 'v1' in row.inner_text()
    row.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1)
    wait_for(lambda: 'op_prompt_review' in page.locator('.detail-row:visible').inner_text(), desc='job detail loaded')
    detail = page.locator('.detail-row:visible').inner_text()
    assert 'op_prompt_review' in detail and '手动' in detail and 'j1-code' in detail
    status_cell = page.locator('.detail-row:visible .detail-table tr').first.locator('td').nth(3)
    assert status_cell.inner_text().strip() == '-', '非 Cron 的详情状态应显示短横杠'
    assert '✅ 启用' not in detail, '手动任务详情不应显示启用状态'
    row.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#jobName') == N)
    assert page.input_value('#jobWorkspace') == '/path/to/workspace'
    assert page.input_value('#inputTable input[data-name="code"]') == 'j1-code'


def test_tc_j2_job_list(page, server, ctx):
    seed_ops(ctx)
    import_yaml(ctx, ctx.base, '/api/ops/import', FIXTURES + '/tc_j2/op_always_fail.yaml')
    seed_prompt_client(ctx)
    st, wf = import_zip(ctx, ctx.base, '/api/workflows/import', FIXTURES + '/tc_w3/tc_w3_01.zip')
    assert st == 200
    cid = client_id_of(ctx, 'Claude Code')
    op_review = op_id_of(ctx, 'op_prompt_review')
    op_fail = op_id_of(ctx, 'op_always_fail')
    wf_id = wf_id_of(ctx, 'wf_deploy_prod')
    wf_ver = 1

    def op_t(ver): return {'kind': 'op', 'opId': op_review, 'opVersion': ver, 'clientId': cid}
    spec = [
        ('job_deploy_prod', '生产部署作业', op_t(1), {'kind': 'manual'}),
        ('job_deploy_stage', '预发部署作业', op_t(2), {'kind': 'schedule', 'cron': '0 3 * * *'}),
        ('job_release_check', '发布检查作业', {'kind': 'workflow', 'workflowId': wf_id, 'workflowVersion': wf_ver}, {'kind': 'manual'}),
        ('job_log_scan', '日志扫描作业', {'kind': 'op', 'opId': op_fail, 'opVersion': 1, 'clientId': cid}, {'kind': 'schedule', 'cron': '0 4 * * *'}),
        ('job_build', '构建作业', op_t(1), {'kind': 'manual'}),
        ('job_smoke', '冒烟测试作业', op_t(2), {'kind': 'manual'}),
        ('job_notify', '通知作业', op_t(1), {'kind': 'schedule', 'cron': '0 5 * * *'}),
        ('job_cleanup', '清理作业', {'kind': 'op', 'opId': op_fail, 'opVersion': 1, 'clientId': cid}, {'kind': 'schedule', 'cron': '0 6 * * *'}),
        ('job_metrics', '采集指标作业', {'kind': 'workflow', 'workflowId': wf_id, 'workflowVersion': wf_ver}, {'kind': 'manual'}),
        ('job_report', '生成报表作业', {'kind': 'op', 'opId': op_fail, 'opVersion': 1, 'clientId': cid}, {'kind': 'schedule', 'cron': '0 7 * * *'}),
        ('job_archive', '归档作业', op_t(2), {'kind': 'manual'}),
    ]
    for name, desc, target, trigger in spec:
        create_job(ctx, name, target, trigger, inputs={'code': 'x'}, desc=desc)

    # 注入「最近执行失败」
    db_inject(server.run_dir, FIXTURES + '/tc_j2/seed.sql')

    page.goto(server.url('job.html'))
    wait_for(lambda: '共 11' in page.locator('#totalCount').first.inner_text(), desc='11 jobs')
    assert page.evaluate("document.getElementById('jobChips').contains(document.getElementById('jobAdvancedFilters'))")
    assert page.locator('#jobTriggerButton').inner_text().strip() == '全部触发方式 ▾'
    assert page.locator('#jobEnabledState').evaluate("el => el.selectedOptions[0].textContent.trim()") == '全部启动状态'
    assert page.locator('#jobLastStatus').evaluate("el => el.selectedOptions[0].textContent.trim()") == '全部运行结果'
    layout = page.evaluate("""() => {
        const chip = document.querySelector('#jobChips .chip').getBoundingClientRect();
        const combo = document.getElementById('jobTriggerCombo').getBoundingClientRect();
        const row = document.getElementById('jobChips').getBoundingClientRect();
        const advanced = document.getElementById('jobAdvancedFilters').getBoundingClientRect();
        return { chipTop: chip.top, comboTop: combo.top, rowRight: row.right, advancedRight: advanced.right };
    }""")
    assert abs(layout['chipTop'] - layout['comboTop']) < 4, layout
    assert layout['advancedRight'] <= layout['rowRight'] + 1, layout

    # 分页边界（默认 10：第 1 页 10 条 / 第 2 页 1 条）
    assert page.locator('#pageInfo').first.inner_text().strip() == '1 / 2'
    page.locator('#nextPage').first.click()
    wait_for(lambda: len(rows_text(page)) == 1, desc='page 2 rows')
    assert len(rows_text(page)) == 1
    page.locator('#prevPage').first.click()

    # 每页 50 → 全量 11 条（供展开 / 搜索 / chip 断言）
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 11

    # 1~2 展开互斥
    page.locator('tbody tr', has_text='job_deploy_prod').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1)
    wait_for(lambda: 'op_prompt_review' in page.locator('.detail-row:visible').inner_text(), desc='job detail loaded')
    assert 'op_prompt_review' in page.locator('.detail-row:visible').inner_text()
    page.locator('tbody tr', has_text='job_build').first.locator('td').first.click()
    wait_for(lambda: page.locator('.detail-row:visible').count() == 1)

    # 3. keyword
    def search(kw):
        page.fill('#jobSearch', kw)
        page.dispatch_event('#jobSearch', 'input')
        page.wait_for_timeout(800)
        return len(rows_text(page))
    assert search('deploy') == 4
    assert search('部署') == 2
    assert search('review') == 6
    assert search('fail') == 3
    assert search('日志') == 1
    assert search('zzz') == 0
    page.fill('#jobSearch', '')
    page.dispatch_event('#jobSearch', 'input')

    # 4. chips
    chips = page.locator('#jobChips')
    def chip_count(label):
        chips.locator('button.chip', has_text=label).first.click()
        page.wait_for_timeout(800)
        return len(rows_text(page))
    assert chip_count('需要更新') == 3
    assert chip_count('已同步') == 8
    assert chip_count('全部') == 11

    # 4.3 表头三态与不整页刷新
    page.evaluate("window.__sortMarker = 1")
    header = page.locator('th[data-sort-field="name"]').first
    header.click()
    page.wait_for_timeout(800)
    assert header.get_attribute('aria-sort') == 'descending'
    header.click()
    page.wait_for_timeout(800)
    assert header.get_attribute('aria-sort') == 'ascending'
    header.click()
    page.wait_for_timeout(800)
    assert header.get_attribute('aria-sort') == 'none'
    assert page.evaluate("window.__sortMarker") == 1
    page.reload()
    page.wait_for_load_state('networkidle')
    assert page.locator('th[data-sort-field="name"]').first.get_attribute('aria-sort') == 'none'
    page.locator('#pageSize').first.select_option('50')
    page.wait_for_timeout(800)

    # 4.1 最近运行结果：异常覆盖 failed / timeout / cancelled / terminating
    page.select_option('#jobLastStatus', 'abnormal')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 3
    page.select_option('#jobLastStatus', 'failed')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 3
    page.select_option('#jobLastStatus', '')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 11

    # 4.2 触发方式：schedule 5 个、manual 6 个；cron 搜索只匹配定时任务表达式
    page.click('#jobTriggerButton')
    page.click('#jobTriggerPanel .combo-option[data-trigger="schedule"]')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 5
    page.select_option('#jobEnabledState', 'yes')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 5
    page.select_option('#jobEnabledState', 'no')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 0
    page.select_option('#jobEnabledState', '')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 5
    page.click('#jobTriggerButton')
    page.fill('#jobCronSearch', '0 4')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 1
    page.click('#jobTriggerPanel .combo-option[data-trigger="manual"]')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 6
    assert page.locator('#jobCronSearch').is_disabled()
    page.click('#jobTriggerButton')
    page.click('#jobTriggerPanel .combo-option[data-trigger=""]')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 11
    assert page.locator('#jobTriggerButton').inner_text().strip() == '全部触发方式 ▾'
    assert not page.locator('#jobCronSearch').is_disabled()

    chip_count('需要更新')
    page.fill('#jobSearch', 'deploy')
    page.dispatch_event('#jobSearch', 'input')
    page.wait_for_timeout(800)
    assert len(rows_text(page)) == 1
    page.fill('#jobSearch', '')
    page.dispatch_event('#jobSearch', 'input')
    chip_count('全部')

    # 7. 时间列（每页 50 全量）
    for t in col_values(page, '最后更新时间'):
        assert TIME_RE.match(t.strip()), t


def test_tc_j3_enable_disable(page, server, ctx):
    seed_prompt_client(ctx)
    st, job = import_zip(ctx, ctx.base, '/api/jobs/import', FIXTURES + '/tc_j3/tc_j3_schedule.zip')
    assert st == 200
    page.goto(server.url('job.html'))
    wait_for(lambda: any('tc_j3_schedule' in t for t in rows_text(page)))
    page.on('dialog', lambda d: d.accept())

    # 1. 禁用 → ⏸ 已禁用
    page.locator('tbody tr', has_text='tc_j3_schedule').first.locator('button:has-text("禁用")').click()
    wait_for(lambda: '已禁用' in page.locator('tbody tr', has_text='tc_j3_schedule').first.inner_text())

    # 2. 跨过触发时刻 → 无新增 schedule Run（对比禁用时刻计数；导入后可能已有一次）
    n_before = len([r for r in server.api('/api/runs')[1]['items'] if r['triggeredBy'] == 'schedule'])
    next_minute_wait()
    page.wait_for_timeout(2500)
    st, runs = server.api('/api/runs')
    sched = [r for r in runs['items'] if r['triggeredBy'] == 'schedule']
    assert len(sched) == n_before, 'disabled job must not auto-run'

    # 3. 启用 → ✅ 启用
    page.locator('tbody tr', has_text='tc_j3_schedule').first.locator('button:has-text("启用")').click()
    wait_for(lambda: '✅ 启用' in page.locator('tbody tr', has_text='tc_j3_schedule').first.inner_text())

    # 4. 下一个触发时刻 → 自动产生 schedule Run
    next_minute_wait()
    wait_for(lambda: any(r['triggeredBy'] == 'schedule' for r in
                         server.api('/api/runs')[1]['items']), timeout=9000, desc='auto run')
    st, runs = server.api('/api/runs')
    auto = [r for r in runs['items'] if r['triggeredBy'] == 'schedule'][0]
    body = wait_terminal(page.context, server.base, auto['runId'])
    assert body['status'] == 'success'

    # 5. 禁用不影响手动运行
    page.locator('tbody tr', has_text='tc_j3_schedule').first.locator('button:has-text("禁用")').click()
    wait_for(lambda: '已禁用' in page.locator('tbody tr', has_text='tc_j3_schedule').first.inner_text())
    st, r = server.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    assert st == 200, (st, r)
    body = wait_terminal(page.context, server.base, r['runId'])
    assert body['triggeredBy'] == 'manual'

    # 6. needsUpdate=true：cron 跳过 + 手动 409
    op_id = op_id_of(ctx, 'op_prompt_review')
    st, op = server.api('/api/ops/%s' % op_id)
    st2, _ = server.api('/api/ops/%s' % op_id, 'PUT',
                        {'op': {k: op[k] for k in ('name', 'type', 'description', 'content', 'timeoutSeconds', 'inputs', 'outputs')}, 'bumpVersion': True})
    assert st2 == 200
    n_sched = len([r for r in server.api('/api/runs')[1]['items'] if r['triggeredBy'] == 'schedule'])
    next_minute_wait()
    page.wait_for_timeout(2500)
    st, runs = server.api('/api/runs')
    assert len([r for r in runs['items'] if r['triggeredBy'] == 'schedule']) == n_sched, 'cron must skip needsUpdate job'
    st, r = server.api('/api/jobs/%s/run' % job['jobId'], 'POST')
    assert st == 409 and r['error']['code'] == 'JOB_NEEDS_UPDATE'
