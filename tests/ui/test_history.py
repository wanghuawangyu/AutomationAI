# -*- coding: utf-8 -*-
"""TC-HISTORY：Job / Workflow / OP 执行历史接口、页面标签与深链。"""
import os
import sqlite3

import pytest

from conftest import create_job, create_op, create_workflow, node, wait_for


BASE = 1796480000000


def _db_path(server):
    return os.path.join(server.run_dir, 'data', 'data.db')


def _insert_history(server, op, wf, job):
    conn = sqlite3.connect(_db_path(server), timeout=10)
    try:
        # 12 条 Job 运行：r00 最新，r11 最旧；r11 未开始；含 7 种状态
        statuses = ['success', 'failed', 'running', 'waiting', 'terminating', 'cancelled', 'timeout']
        for i in range(12):
            run_id = 'r%02d' % i
            started = None if i == 11 else str(BASE + (11 - i) * 1000)
            created = str(BASE + (11 - i) * 1000)
            conn.execute(
                "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,"
                "target_kind,target_id,target_version,target_name,name,inputs,workspace,status,"
                "started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms) "
                "VALUES(?,?, 'persistent',1,?,?, 'workflow',?,1,?,?, '{}','/ws',?,?,?,?,?,?)",
                (run_id, job['jobId'], '' if i == 2 else job['name'],
                 'manual' if i % 3 == 0 else ('schedule' if i % 3 == 1 else 'retry'),
                 wf['workflowId'], wf['name'], 'run-' + run_id, statuses[i % len(statuses)],
                 started, started, None if started is None else 1000 + i,
                 created, created))
        # 3 条 Workflow 单次运行（虚拟）
        for i in range(3):
            run_id = 'v%02d' % i
            t = str(BASE + 20000 + i * 1000)
            conn.execute(
                "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,"
                "target_kind,target_id,target_version,target_name,name,inputs,workspace,status,"
                "started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms) "
                "VALUES(?,?,'virtual',NULL,?,'single_workflow','workflow',?,1,?,?,'{}','/ws',?,?,?,?,?,?)",
                (run_id, 'virtual-' + run_id, wf['name'], wf['workflowId'], wf['name'], 'single-' + run_id,
                 'success', t, t, 500, t, t))
        # OP 单次运行（虚拟，用于 OP 历史 jobKind=virtual）
        conn.execute(
            "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,"
            "target_kind,target_id,target_version,target_name,name,inputs,workspace,status,"
            "started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms) "
            "VALUES('vop0','virtual-vop0','virtual',NULL,?,'single_op','op',?,1,?,?,'{}','/ws',"
            "'success',?,?,400,?,?)",
            (op['name'], op['opId'], op['name'], 'single-op', str(BASE + 30000), str(BASE + 30000), str(BASE + 30000), str(BASE + 30000)))
        # 12 条 step 记录：同一 Run 多 activation、同一 step 多 retry、未开始 step
        steps = [
            ('r00', 1, 1, 'success'), ('r00', 2, 1, 'failed'),
            ('r01', 1, 1, 'success'), ('r01', 1, 2, 'failed'),
            ('r02', 1, 1, 'success'), ('r03', 1, 1, 'timeout'),
            ('r04', 1, 1, 'running'), ('r05', 1, 1, 'cancelled'),
            ('r06', 1, 1, 'success'), ('r07', 1, 1, 'waiting'),
            ('vop0', 1, 1, 'success'), ('vop0', 1, 2, 'success'),
        ]
        for idx, (run_id, act, retry, status) in enumerate(steps):
            started = None if status == 'waiting' else str(BASE + (20 - idx) * 1000 + 300)
            created = str(BASE + (20 - idx) * 1000 + 300)
            if run_id == 'vop0':
                started = str(BASE + 40000)
                created = started
            conn.execute(
                "INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,"
                "op_name,status,inputs,created_at_ms,started_at_ms,finished_at_ms,duration_ms) "
                "VALUES(?,?, 'st_op',?,?,?,1,?,?,'{}',?,?,?,?)",
                ('s%02d' % idx, run_id, act, retry, op['opId'], op['name'], status,
                 created, started, started, None if started is None else 1000 + idx))
        conn.commit()
    finally:
        conn.close()


@pytest.fixture()
def history_seed(ctx):
    op = create_op(ctx, 'OP-A', 'bash', 'echo hi')
    wf = create_workflow(ctx, 'WF-A',
                         [node('start', '开始', 'start'), node('end', '结束', 'end', x=700)],
                         [{'from': 'start', 'to': 'end', 'condition': 'on_success'}])
    job = create_job(ctx, '夜间构建', {'kind': 'workflow', 'workflowId': wf['workflowId'],
                                      'workflowVersion': wf['version']}, {'kind': 'manual'})
    _insert_history(ctx, op, wf, job)
    return {'op': op, 'wf': wf, 'job': job}


def test_history_api_and_pagination(ctx, history_seed):
    job_id = history_seed['job']['jobId']
    wf_id = history_seed['wf']['workflowId']
    op_id = history_seed['op']['opId']

    st, body = ctx.api('/api/jobs/%s/runs?page=1&pageSize=5' % job_id)
    assert st == 200 and body['total'] == 12 and len(body['items']) == 5
    assert body['page'] == 1 and body['pageSize'] == 5
    assert body['items'][0]['runId'] == 'r00'
    assert body['items'][0]['jobKind'] == 'persistent'

    st, body2 = ctx.api('/api/jobs/%s/runs?page=3&pageSize=5' % job_id)
    assert st == 200 and len(body2['items']) == 2
    assert not ({x['runId'] for x in body['items']} & {x['runId'] for x in body2['items']})

    st, wf_body = ctx.api('/api/workflows/%s/runs?page=1&pageSize=50' % wf_id)
    assert st == 200 and wf_body['total'] == 15
    assert any(x['jobKind'] == 'virtual' and x['jobName'] == 'WF-A' for x in wf_body['items'])

    st, op_body = ctx.api('/api/ops/%s/runs?page=1&pageSize=10' % op_id)
    assert st == 200 and op_body['total'] == 12 and len(op_body['items']) == 10
    first = op_body['items'][0]
    for k in ('runId', 'jobKind', 'jobName', 'stepId', 'activationSeq', 'retrySeq',
              'runStartedAtMs', 'runStatus', 'runDurationMs', 'stepStartedAtMs',
              'stepStatus', 'stepDurationMs'):
        assert k in first
    assert first['runId'] == 'vop0' and first['jobName'] == 'OP-A'

    st, err = ctx.api('/api/jobs/not-exist/runs')
    assert st == 404 and err['error']['code'] == 'JOB_NOT_FOUND'
    st, err = ctx.api('/api/workflows/not-exist/runs')
    assert st == 404 and err['error']['code'] == 'WORKFLOW_NOT_FOUND'
    st, err = ctx.api('/api/ops/not-exist/runs')
    assert st == 404 and err['error']['code'] == 'OP_NOT_FOUND'

    for q in ('page=0', 'page=-1', 'pageSize=0', 'pageSize=101', 'page=abc'):
        st, err = ctx.api('/api/jobs/%s/runs?%s' % (job_id, q))
        assert st == 400 and err['error']['code'] == 'VALIDATION_ERROR', q
    st, body = ctx.api('/api/jobs/%s/runs?page=9999' % job_id)
    assert st == 200 and body['items'] == [] and body['total'] == 12


def test_history_job_page(page, ctx, history_seed):
    page.goto(ctx.url('job.html'))
    wait_for(lambda: '夜间构建' in page.content())
    headers = page.locator('#jobList thead th').all_inner_texts()
    assert 'Target' not in headers
    assert headers.index('最近运行结果') + 1 == headers.index('最近运行时间')

    row = page.locator('#jobList tbody tr', has_text='夜间构建').first
    assert '2026-12-05' in row.inner_text(), '最近运行时间应取 lastRun.startedAtMs'
    row.locator('[data-action="toggle-detail"]').click()
    wait_for(lambda: page.locator('.detail-panel').first.is_visible())
    assert page.locator('.detail-panel .ht-tab').count() == 2
    assert page.locator('.detail-panel .ht-tab').first.inner_text() == '详情'

    with page.expect_response(lambda r: '/api/jobs/' in r.url and '/runs' in r.url) as resp:
        page.locator('.detail-panel .ht-tab').nth(1).click()
    assert 'page=1' in resp.value.url and 'pageSize=5' in resp.value.url
    wait_for(lambda: page.locator('.detail-panel .ht-table tbody tr').count() == 5)
    h = page.locator('.detail-panel .ht-table thead th').all_inner_texts()
    assert h == ['开始时间', '触发方式', '结果', '耗时', '操作']
    view = page.locator('.detail-panel [data-view]').first
    assert view.evaluate('el => el.tagName') == 'A'
    assert view.get_attribute('href').startswith('index.html?runId=')
    assert page.locator('.detail-panel .badge-waiting').count() >= 1
    assert page.locator('.detail-panel .badge-running').count() >= 1
    assert page.locator('.detail-panel .badge-terminating').count() >= 1
    rows = page.locator('.detail-panel .ht-table tbody tr')
    assert '手动' in rows.nth(0).inner_text()
    assert '定时' in rows.nth(1).inner_text()
    assert '重试' in rows.nth(2).inner_text()
    assert '持久 Job /' not in rows.nth(0).inner_text()

    with page.expect_response(lambda r: 'page=2' in r.url) as resp2:
        page.locator('.detail-panel [data-ht="next"]').click()
    assert 'page=2' in resp2.value.url
    wait_for(lambda: page.locator('.detail-panel .ht-table tbody tr').count() == 5)
    assert '第 2 / 3 页 · 共 12 条' in page.locator('.detail-panel .ht-pager').inner_text()

    # 切回详情再切执行历史 → 重新请求 page=1
    page.locator('.detail-panel .ht-tab').first.click()
    with page.expect_response(lambda r: 'page=1' in r.url) as resp3:
        page.locator('.detail-panel .ht-tab').nth(1).click()
    assert 'page=1' in resp3.value.url

    # 列表搜索仍匹配 Target 名称
    page.fill('#jobSearch', 'WF-A')
    page.wait_for_timeout(250)
    assert any('夜间构建' in t for t in page.locator('#jobList tbody tr td:first-child').all_inner_texts())


def test_history_workflow_and_op_page(page, ctx, history_seed):
    page.goto(ctx.url('workflow.html'))
    wait_for(lambda: 'WF-A' in page.content())
    row = page.locator('#workflowList tbody tr', has_text='WF-A').first
    row.locator('[data-action="toggle-detail"]').click()
    wait_for(lambda: page.locator('.detail-panel').first.is_visible())
    assert page.locator('.detail-panel .ht-tab').count() == 2
    page.locator('.detail-panel .ht-tab').nth(1).click()
    wait_for(lambda: page.locator('.detail-panel .ht-table tbody tr').count() == 5)
    h = page.locator('.detail-panel .ht-table thead th').all_inner_texts()
    assert h == ['Job 名称', '开始时间', '结果', '耗时', '操作']
    assert '夜间构建' in page.locator('.detail-panel').inner_text()
    assert 'WF-A' in page.locator('.detail-panel').inner_text()
    wf_view = page.locator('.detail-panel [data-view]').first
    assert wf_view.evaluate('el => el.tagName') == 'A'
    assert wf_view.get_attribute('href').startswith('index.html?runId=')

    page.goto(ctx.url('op.html'))
    wait_for(lambda: 'OP-A' in page.content())
    row = page.locator('#opList tbody tr', has_text='OP-A').first
    row.locator('[data-action="toggle-detail"]').click()
    wait_for(lambda: page.locator('.detail-panel').first.is_visible())
    assert page.locator('.detail-panel .ht-tab').count() == 2
    page.locator('.detail-panel .ht-tab').nth(1).click()
    wait_for(lambda: page.locator('.detail-panel .ht-table tbody tr').count() == 5)
    h = page.locator('.detail-panel .ht-table thead th').all_inner_texts()
    assert h == ['Job 名称', '开始时间', '结果', '耗时', '操作']
    assert 'OP-A' in page.locator('.detail-panel').inner_text()
    assert '单次执行' not in page.locator('.detail-panel').inner_text()

    # OP 查看：真实 <a href>，URL 带三元组，深链打开 OP 执行详情（vop0 为 OP 单次运行）
    view = page.locator('.detail-panel [data-view]').nth(0)
    assert view.evaluate('el => el.tagName') == 'A'
    op_href = view.get_attribute('href')
    assert op_href.startswith('index.html?runId=') and 'stepId=st_op' in op_href
    assert 'activationSeq=' in op_href and 'retrySeq=' in op_href
    view.click()
    page.wait_for_timeout(500)
    assert 'index.html?runId=' in page.url
    assert 'stepId=st_op' in page.url and 'activationSeq=' in page.url and 'retrySeq=' in page.url
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1)
    assert page.locator('#opDetailName').inner_text() == 'OP-A'


def test_deep_link_fallback_and_workflow_detail(page, ctx, history_seed):
    # runId 不存在 → 提示并停留运行历史列表
    dialogs = []
    page.on('dialog', lambda d: (dialogs.append(d.message), d.accept()))
    page.goto(ctx.url('index.html') + '?runId=not-exist')
    wait_for(lambda: (page.wait_for_timeout(100), any('运行记录不存在' in x for x in dialogs))[1])

    # stepId 不存在 → 打开该 OP Run 默认最新 step 记录（vop0 retry=2）
    page.goto(ctx.url('index.html') + '?runId=vop0&stepId=missing&activationSeq=9&retrySeq=9')
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1)
    assert page.locator('#opDetailName').inner_text() == 'OP-A'
    assert page.locator('#opHistorySelect').input_value() == '0'

    # 完整三元组落在 Workflow 内 step → 打开所属 Workflow 执行详情并高亮节点
    page.goto(ctx.url('index.html') + '?runId=r01&stepId=st_op&activationSeq=1&retrySeq=2')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1)
    assert page.locator('#wfDetailName').inner_text() == 'WF-A'

    # 完整三元组落在 OP 单次运行 step → 打开 OP 执行详情并选中 retry=1（降序第 2 条）
    page.goto(ctx.url('index.html') + '?runId=vop0&stepId=st_op&activationSeq=1&retrySeq=1')
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1)
    assert page.locator('#opHistorySelect').input_value() == '1'
    # 切换“第 N 次执行” → URL 的 activationSeq/retrySeq 同步更新
    page.select_option('#opHistorySelect', '0')
    page.wait_for_timeout(100)
    q = page.evaluate("Object.fromEntries(new URLSearchParams(location.search))")
    assert q['runId'] == 'vop0' and q['stepId'] == 'st_op'
    assert q['activationSeq'] == '1' and q['retrySeq'] == '2'
    page.reload()
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1)
    assert page.locator('#opHistorySelect').input_value() == '0'

    # Workflow 无 step 的查看 → Workflow 执行详情
    page.goto(ctx.url('index.html') + '?runId=r00')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1)
    assert page.locator('#wfDetailName').inner_text() == 'WF-A'


def test_run_history_name_is_link(page, ctx, history_seed):
    page.goto(ctx.url('index.html'))
    wait_for(lambda: page.locator('a.run-name').count() > 0)
    link = page.locator('a.run-name').first
    href = link.get_attribute('href')
    assert href.startswith('index.html?runId=')
    link.click()
    wait_for(lambda: page.locator('#view-op-detail.active, #view-wf-detail.active').count() == 1)
    assert 'runId=' in page.url


def test_job_name_snapshot_after_job_deleted(ctx, history_seed):
    job = history_seed['job']
    st, body = ctx.api('/api/workflows/%s/runs?page=1&pageSize=50' % history_seed['wf']['workflowId'])
    assert st == 200
    assert any(x['jobName'] == '夜间构建' for x in body['items'])
    st, _ = ctx.api('/api/jobs/%s' % job['jobId'], 'DELETE')
    assert st == 409, '仍有非终态运行时应拒绝删除'
    # 将历史运行置为终态后删除 Job，验证快照名不依赖 jobs 表
    conn = sqlite3.connect(_db_path(ctx), timeout=10)
    conn.execute("UPDATE job_runs SET status='success' WHERE job_id=?", (job['jobId'],))
    conn.commit()
    conn.close()
    st, _ = ctx.api('/api/jobs/%s' % job['jobId'], 'DELETE')
    assert st == 200
    st, body = ctx.api('/api/workflows/%s/runs?page=1&pageSize=50' % history_seed['wf']['workflowId'])
    assert st == 200
    assert any(x['jobName'] == '夜间构建' for x in body['items']), '删除 Job 后 Workflow 历史仍显示快照名'
