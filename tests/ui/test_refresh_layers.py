# -*- coding: utf-8 -*-
"""运行历史界面增强：列表行级 diff、Workflow 分层刷新、URL 与刷新入口。"""
import os
import re
import sqlite3
import subprocess
import time
from urllib.parse import parse_qsl, urlsplit

import pytest

from conftest import (ROOT, FIXTURES, create_job, create_op, create_workflow,
                      db_inject, node, wait_for)
from test_history import _insert_history


# ============ 数据库辅助 ============

def _db(server):
    return sqlite3.connect(os.path.join(server.run_dir, 'data', 'data.db'), timeout=10)


def _update_run(server, run_id, **fields):
    fields['updated_at_ms'] = int(time.time() * 1000)
    cols = ', '.join('%s=?' % k for k in fields)
    conn = _db(server)
    try:
        conn.execute('UPDATE job_runs SET %s WHERE run_id=?' % cols, list(fields.values()) + [run_id])
        conn.commit()
    finally:
        conn.close()


def _set_step(server, run_id, step_id, **fields):
    cols = ', '.join('%s=?' % k for k in fields)
    conn = _db(server)
    try:
        conn.execute('UPDATE step_records SET %s WHERE run_id=? AND step_id=?' % cols,
                     list(fields.values()) + [run_id, step_id])
        conn.commit()
    finally:
        conn.close()


def _align_workflow_step(server, run_id='r07'):
    conn = _db(server)
    try:
        conn.execute("UPDATE step_records SET step_id='n-op' WHERE run_id=? AND step_id='st_op'", (run_id,))
        conn.commit()
    finally:
        conn.close()


def _delete_run(server, run_id):
    conn = _db(server)
    try:
        conn.execute('DELETE FROM step_records WHERE run_id=?', (run_id,))
        conn.execute('DELETE FROM job_runs WHERE run_id=?', (run_id,))
        conn.commit()
    finally:
        conn.close()


def _insert_success_run(server, run_id, name):
    now = str(int(time.time() * 1000))
    conn = _db(server)
    try:
        conn.execute(
            "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,"
            "target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms) "
            "VALUES(?,?,'virtual',NULL,'single_op','op','opz',1,?,?, '{}','/path/ws-9','success',?,?)",
            (run_id, 'jz', name, name, now, now))
        conn.commit()
    finally:
        conn.close()


def _clone_running_op(server):
    """复制 vop0，构造一条运行中的 OP Run 与对应 running step。"""
    conn = _db(server)
    try:
        cols = [r[1] for r in conn.execute('PRAGMA table_info(job_runs)')]
        exprs = []
        for c in cols:
            if c == 'run_id':
                exprs.append("'vop-run'")
            elif c == 'status':
                exprs.append("'running'")
            elif c in ('finished_at_ms', 'duration_ms'):
                exprs.append('NULL')
            else:
                exprs.append(c)
        conn.execute('INSERT INTO job_runs(%s) SELECT %s FROM job_runs WHERE run_id=?'
                     % (','.join(cols), ','.join(exprs)), ('vop0',))

        scols = [r[1] for r in conn.execute('PRAGMA table_info(step_records)')]
        sexprs = []
        for c in scols:
            if c == 'record_id':
                sexprs.append("'svop-run'")
            elif c == 'run_id':
                sexprs.append("'vop-run'")
            elif c == 'status':
                sexprs.append("'running'")
            elif c in ('finished_at_ms', 'duration_ms'):
                sexprs.append('NULL')
            else:
                sexprs.append(c)
        conn.execute('INSERT INTO step_records(%s) SELECT %s FROM step_records '
                     'WHERE run_id=? AND step_id=? AND retry_seq=2'
                     % (','.join(scols), ','.join(sexprs)), ('vop0', 'st_op'))
        conn.commit()
    finally:
        conn.close()


# ============ 页面辅助 ============

def _query(page):
    return dict(parse_qsl(urlsplit(page.url).query))


def _request_paths(page):
    urls = []
    page.on('request', lambda r: urls.append(r.url))
    return urls


def _paths(urls):
    return [urlsplit(u).path for u in urls]


def _set_poll(server):
    st, _ = server.api('/api/settings', 'PUT', {'general': {'poll_interval_ms': '400'}})
    assert st == 200


@pytest.fixture()
def list_seed(page, server):
    db_inject(server.run_dir, FIXTURES + '/tc_r1/seed.sql')
    _set_poll(server)
    page.goto(server.url('index.html'))
    wait_for(lambda: '共 11 条' in page.locator('#totalCount').inner_text(), desc='11 runs')
    return server


@pytest.fixture()
def wf_seed(ctx):
    op = create_op(ctx, 'OP-A', 'bash', 'echo hi')
    wf = create_workflow(ctx, 'WF-A',
                         [node('start', '开始', 'start'),
                          node('n-op', 'OP-A', 'op', x=300, opId=op['opId'], opVersion=1),
                          node('end', '结束', 'end', x=700)],
                         [{'from': 'start', 'to': 'n-op', 'condition': 'on_success'},
                          {'from': 'n-op', 'to': 'end', 'condition': 'on_success'}])
    job = create_job(ctx, '夜间构建',
                     {'kind': 'workflow', 'workflowId': wf['workflowId'], 'workflowVersion': wf['version']},
                     {'kind': 'manual'})
    _insert_history(ctx, op, wf, job)
    _set_poll(ctx)
    return {'op': op, 'wf': wf, 'job': job}


# ============ M2：列表保页码与行级 diff ============

def test_tc_rl_01_auto_refresh_keeps_page(page, list_seed):
    page.click('#nextPage')
    wait_for(lambda: page.locator('#pageInfo').inner_text() == '2 / 2', desc='page 2')
    row = page.locator('#view-list tbody tr[data-run-id]').first
    run_id = row.get_attribute('data-run-id')
    assert page.locator('#view-list tbody tr[data-run-id]').count() == 1
    page.evaluate("() => { window.__rowProbe = document.querySelector('#view-list tbody tr[data-run-id]'); }")

    _update_run(list_seed, run_id, status='failed', terminated_by='error')

    wait_for(lambda: page.locator('#view-list tbody tr[data-run-id] .badge-failed').count() == 1,
             desc='row status patched')
    assert page.locator('#pageInfo').inner_text() == '2 / 2'
    assert page.locator('#view-list tbody tr[data-run-id]').count() == 1
    assert page.evaluate("() => window.__rowProbe === document.querySelector('#view-list tbody tr[data-run-id]')")


def test_tc_rl_02_manual_refresh_keeps_page(page, list_seed):
    page.click('#autoRefresh')
    page.click('#nextPage')
    wait_for(lambda: page.locator('#pageInfo').inner_text() == '2 / 2', desc='page 2')
    row = page.locator('#view-list tbody tr[data-run-id]').first
    run_id = row.get_attribute('data-run-id')
    page.evaluate("() => { document.getElementById('lastUpdated').textContent='最后更新 00:00:00'; }")

    _update_run(list_seed, run_id, status='failed', terminated_by='error')
    page.click('#manualRefreshBtn')
    wait_for(lambda: page.locator('#view-list tbody tr[data-run-id]').first.locator('.badge-failed').count() == 1,
             desc='manual refresh patched')
    assert page.locator('#pageInfo').inner_text() == '2 / 2'
    assert page.locator('#lastUpdated').inner_text() != '最后更新 00:00:00'

    _update_run(list_seed, run_id, status='success', terminated_by=None)
    page.click('#manualRefreshBtn')
    wait_for(lambda: page.locator('#view-list tbody tr[data-run-id]').first.locator('.badge-success').count() == 1,
             desc='manual refresh success')
    assert page.locator('#pageInfo').inner_text() == '2 / 2'


def test_tc_rl_03_status_patch_keeps_row_and_selection(page, list_seed):
    row = page.locator('#view-list tbody tr[data-run-id]').first
    run_id = row.get_attribute('data-run-id')
    before = row.evaluate("el => [el.children[0].innerText, el.children[1].innerText, el.children[3].innerText, "
                          "el.children[4].innerText, el.children[6].innerText].join('|')")
    page.evaluate("""() => {
        const row = document.querySelector('#view-list tbody tr[data-run-id]');
        row.__probe = 1;
        window.__rowProbe = row;
        window.__tbodyProbe = row.parentElement;
        const td = row.children[3];
        const range = document.createRange();
        range.selectNodeContents(td);
        const sel = window.getSelection();
        sel.removeAllRanges();
        sel.addRange(range);
        window.__selectedText = sel.toString();
    }""")
    assert page.evaluate('window.__selectedText')

    _update_run(list_seed, run_id, status='failed', terminated_by='error')
    wait_for(lambda: page.locator('#view-list tbody tr[data-run-id]').first.locator('.badge-failed').count() == 1,
             desc='status patched')

    assert page.evaluate("() => window.__rowProbe === document.querySelector('#view-list tbody tr[data-run-id]')")
    assert page.evaluate("() => { window.__tableView = window.__rowProbe.parentElement; "
                         "return window.__tableView === window.__tbodyProbe; }")
    assert page.evaluate('window.getSelection().toString()') == page.evaluate('window.__selectedText')
    after = page.evaluate("() => { const el=window.__rowProbe; return [el.children[0].innerText, el.children[1].innerText, "
                          "el.children[3].innerText, el.children[4].innerText, el.children[6].innerText].join('|'); }")
    assert after == before
    assert page.locator('#pageInfo').inner_text() == '1 / 2'


def test_tc_rl_04_new_run_rebuilds_but_keeps_page(page, list_seed):
    page.click('#nextPage')
    wait_for(lambda: page.locator('#pageInfo').inner_text() == '2 / 2', desc='page 2')
    page.evaluate("() => { window.__rowProbe = document.querySelector('#view-list tbody tr[data-run-id]'); }")

    _insert_success_run(list_seed, 'rz1', 'zz_probe')
    wait_for(lambda: '共 12 条' in page.locator('#totalCount').inner_text(), desc='12 runs')
    assert page.locator('#pageInfo').inner_text() == '2 / 2'
    assert page.locator('#view-list tbody tr[data-run-id]').count() == 2
    assert not page.evaluate("() => window.__rowProbe === document.querySelector('#view-list tbody tr[data-run-id]')")
    assert page.locator('#view-list tbody tr[data-run-id="rz1"]').count() == 0


def test_tc_rl_05_out_of_range_page_converges(page, list_seed):
    page.click('#nextPage')
    wait_for(lambda: page.locator('#pageInfo').inner_text() == '2 / 2', desc='page 2')
    run_id = page.locator('#view-list tbody tr[data-run-id]').last.get_attribute('data-run-id')

    _delete_run(list_seed, run_id)
    wait_for(lambda: '共 10 条' in page.locator('#totalCount').inner_text(), desc='10 runs')
    assert page.locator('#pageInfo').inner_text() == '1 / 1'
    assert page.locator('#view-list tbody tr[data-run-id]').count() == 10


def test_tc_rl_06_filter_resets_to_first_page(page, list_seed):
    page.click('#nextPage')
    wait_for(lambda: page.locator('#pageInfo').inner_text() == '2 / 2', desc='page 2')
    page.fill('#searchInput', 'deploy')
    wait_for(lambda: page.locator('#pageInfo').inner_text() == '1 / 1', desc='filter page 1')
    names = page.locator('#view-list tbody tr[data-run-id] td:first-child').all_inner_texts()
    assert names and all('deploy' in n for n in names)
    page.fill('#searchInput', '')
    wait_for(lambda: page.locator('#pageInfo').inner_text() == '1 / 2', desc='clear filter page 1')


# ============ M3：Workflow 分层刷新 ============

def test_tc_wf_01_auto_refresh_requests_only_current_run(page, ctx, wf_seed):
    page.goto(ctx.url('index.html') + '?runId=r02')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf detail')
    wait_for(lambda: page.locator('#execCanvas .dag-node').count() >= 3, desc='canvas')
    urls = _request_paths(page)
    page.wait_for_timeout(1200)
    paths = _paths(urls)
    assert '/api/runs/r02' in paths
    assert '/api/runs' not in paths
    assert not any(p.startswith('/api/workflows/') for p in paths)


def test_tc_wf_02_head_and_nodes_diff_without_canvas_redraw(page, ctx, wf_seed):
    _align_workflow_step(ctx, 'r07')
    _update_run(ctx, 'r07', status='waiting', started_at_ms=None, finished_at_ms=None, duration_ms=None)
    page.set_viewport_size({'width': 700, 'height': 900})
    page.goto(ctx.url('index.html') + '?runId=r07&stepId=n-op&activationSeq=1&retrySeq=1')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf detail')
    wait_for(lambda: page.locator('#execCanvas .dag-node[data-node="n-op"]').count() == 1, desc='n-op node')
    page.evaluate("""() => {
        const scroller = document.querySelector('.exec-dag-scroll');
        scroller.scrollLeft = 80;
        const el = document.querySelector('#execCanvas .dag-node[data-node="n-op"]');
        el.__probe = 1;
        window.__nodeProbe = el;
        window.__canvasProbe = document.getElementById('execCanvas');
        window.__childCount = window.__canvasProbe.children.length;
        window.__pos = [el.style.left, el.style.top, el.offsetWidth];
        window.__edge = document.querySelector('#execCanvas .dag-edges path[data-to="n-op"]');
        window.__edgeD = window.__edge ? window.__edge.getAttribute('d') : null;
        window.__scroll = scroller;
    }""")
    assert page.locator('#execCanvas .dag-node[data-node="n-op"]').evaluate(
        "el => el.classList.contains('selected')")

    now = int(time.time() * 1000)
    _update_run(ctx, 'r07', status='running', started_at_ms=str(now), finished_at_ms=None, duration_ms=None)
    _set_step(ctx, 'r07', 'n-op', status='running', started_at_ms=str(now), finished_at_ms=None, duration_ms=None)
    wait_for(lambda: '运行中' in page.locator('#wfInfoStatus').inner_text()
             and page.locator('#execCanvas .dag-node[data-node="n-op"].st-running').count() == 1,
             desc='running state')

    assert page.evaluate("() => window.__nodeProbe === document.querySelector('#execCanvas .dag-node[data-node=\"n-op\"]')")
    assert page.evaluate("() => window.__scroll.scrollLeft") == 80
    assert page.locator('#execCanvas .dag-node[data-node="n-op"]').evaluate(
        "el => el.classList.contains('selected')")
    assert page.evaluate('window.__canvasProbe.children.length') == page.evaluate('window.__childCount')
    assert page.evaluate("() => { const el=window.__nodeProbe; return [el.style.left, el.style.top, el.offsetWidth]; }") == page.evaluate('window.__pos')
    assert page.evaluate("() => document.querySelector('#execCanvas .dag-edges path[data-to=\"n-op\"]').getAttribute('d')") == page.evaluate('window.__edgeD')

    _update_run(ctx, 'r07', status='success', finished_at_ms=str(now + 1000), duration_ms=1000)
    _set_step(ctx, 'r07', 'n-op', status='success', finished_at_ms=str(now + 1000), duration_ms=1000)
    wait_for(lambda: '成功' in page.locator('#wfInfoStatus').inner_text()
             and page.locator('#execCanvas .dag-node[data-node="n-op"].st-success').count() == 1,
             desc='success state')
    assert page.locator('#execCanvas .dag-node[data-node="end"].st-success').count() == 1
    assert page.locator('#wfActionButtons').inner_text().find('重试') >= 0
    assert page.locator('#wfActionButtons').inner_text().find('重跑') >= 0
    assert page.evaluate("() => document.querySelector('#execCanvas .dag-edges path[data-to=\"n-op\"]').getAttribute('d')") == page.evaluate('window.__edgeD')


def test_tc_wf_03_terminal_run_keeps_dom(page, ctx, wf_seed):
    page.goto(ctx.url('index.html') + '?runId=r00')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf detail')
    wait_for(lambda: page.locator('#execCanvas .dag-node').count() >= 3, desc='canvas')
    page.evaluate("""() => {
        window.__nodes = Array.from(document.querySelectorAll('#execCanvas .dag-node'));
        window.__nodeHtml = window.__nodes.map(el => el.outerHTML);
        window.__headHtml = document.getElementById('wfInfoStatus').outerHTML;
        window.__actionsHtml = document.getElementById('wfActionButtons').outerHTML;
    }""")
    urls = _request_paths(page)
    page.wait_for_timeout(800)
    assert '/api/runs/r00' in _paths(urls)
    assert page.evaluate("() => window.__nodes.every((el, i) => el === document.querySelectorAll('#execCanvas .dag-node')[i])")
    assert page.evaluate("() => window.__nodes.every((el, i) => el.outerHTML === window.__nodeHtml[i])")
    assert page.locator('#wfInfoStatus').evaluate('el => el.outerHTML') == page.evaluate('window.__headHtml')
    assert page.locator('#wfActionButtons').evaluate('el => el.outerHTML') == page.evaluate('window.__actionsHtml')


def test_tc_wf_04_missing_run_alerts_once(page, ctx, wf_seed):
    dialogs = []
    page.on('dialog', lambda d: (dialogs.append(d.message), d.accept()))
    page.goto(ctx.url('index.html') + '?runId=r02')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf detail')

    _delete_run(ctx, 'r02')
    page.wait_for_timeout(1500)
    assert sum(1 for m in dialogs if '运行记录不存在' in m) == 1
    assert page.locator('#view-wf-detail.active').count() == 1
    assert _query(page).get('runId') == 'r02'


# ============ URL 与刷新入口 ============

def test_tc_url_01_list_link_writes_run_id(page, ctx, wf_seed):
    page.goto(ctx.url('index.html'))
    wait_for(lambda: page.locator('a.run-name[href*="runId=r00"]').count() == 1, desc='r00 link')
    href = page.locator('a.run-name[href*="runId=r00"]').get_attribute('href')
    page.locator('a.run-name[href*="runId=r00"]').click()
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf detail')
    q = _query(page)
    assert q == {'runId': 'r00'}
    assert dict(parse_qsl(urlsplit(href).query)) == q


def test_tc_url_02_op_back_restores_workflow_query(page, ctx, wf_seed):
    _align_workflow_step(ctx, 'r07')
    page.goto(ctx.url('index.html') + '?runId=r07')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf detail')
    wait_for(lambda: page.locator('#execCanvas .dag-node[data-node="n-op"]').count() == 1, desc='n-op')
    page.click('#execCanvas .dag-node[data-node="n-op"]')
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1, desc='op detail')
    q = _query(page)
    assert q.get('runId') == 'r07' and q.get('stepId') == 'n-op'
    assert 'activationSeq' in q and 'retrySeq' in q

    page.click('#opBackBtn')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='back to wf')
    assert _query(page) == {'runId': 'r07'}

    page.click('#view-wf-detail .back-link')
    wait_for(lambda: page.locator('#view-list.active').count() == 1, desc='back to list')
    assert not ({'runId', 'stepId', 'activationSeq', 'retrySeq'} & set(_query(page)))
    wait_for(lambda: page.locator('#view-list tbody tr[data-run-id]').count() == 10, desc='list data ready')


def test_tc_url_03_workflow_deep_link_normalizes_step_id(page, ctx, wf_seed):
    _align_workflow_step(ctx, 'r07')
    page.goto(ctx.url('index.html') + '?runId=r07&stepId=n-op&activationSeq=1&retrySeq=1')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf detail')
    assert page.locator('#view-op-detail.active').count() == 0
    assert _query(page) == {'runId': 'r07'}
    assert page.locator('#execCanvas .dag-node[data-node="n-op"].selected').count() == 1

    urls = _request_paths(page)
    page.wait_for_timeout(900)
    paths = _paths(urls)
    assert '/api/runs/r07' in paths
    assert '/api/runs' not in paths
    assert page.locator('#view-wf-detail.active').count() == 1


def test_tc_op_01_live_poll_is_independent(page, ctx, wf_seed):
    _clone_running_op(ctx)
    page.goto(ctx.url('index.html') + '?runId=vop-run&stepId=st_op&activationSeq=1&retrySeq=2')
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1, desc='op detail')
    assert not page.locator('#autoRefresh').is_visible()
    assert not page.locator('#wfAutoRefresh').is_visible()
    assert not page.locator('#manualRefreshBtn').is_visible()

    urls = _request_paths(page)
    page.wait_for_timeout(1500)
    paths = _paths(urls)
    assert '/api/runs' not in paths
    assert '/api/runs/vop-run/steps/st_op/output' in paths

    page.evaluate('toggleAutoRefresh()')
    urls.clear()
    page.wait_for_timeout(1200)
    assert '/api/runs/vop-run/steps/st_op/output' in _paths(urls)

    page.goto(ctx.url('index.html') + '?runId=vop-run&stepId=st_op&activationSeq=1&retrySeq=2')
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1, desc='op detail re-enter')
    urls.clear()
    page.wait_for_timeout(1200)
    assert '/api/runs/vop-run/steps/st_op/output' in _paths(urls)


def test_tc_ui_01_refresh_controls_follow_view(page, ctx, wf_seed):
    page.goto(ctx.url('index.html'))
    wait_for(lambda: page.locator('#totalCount').count() == 1, desc='list')
    assert page.locator('#autoRefresh').is_visible()
    assert page.locator('#manualRefreshBtn').is_visible()

    page.locator('a.run-name[href*="runId=r00"]').click()
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf detail')
    assert page.locator('#wfAutoRefresh').is_visible()
    assert not page.locator('#autoRefresh').is_visible()
    assert not page.locator('#manualRefreshBtn').is_visible()

    page.click('#wfAutoRefresh')
    assert '关' in page.locator('#wfAutoRefresh').inner_text()
    page.click('#view-wf-detail .back-link')
    wait_for(lambda: page.locator('#view-list.active').count() == 1, desc='list again')
    assert '关' in page.locator('#autoRefresh').inner_text()

    page.click('#autoRefresh')
    page.locator('a.run-name[href*="runId=r00"]').click()
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf again')
    assert '开' in page.locator('#wfAutoRefresh').inner_text()

    page.goto(ctx.url('index.html') + '?runId=vop0&stepId=st_op&activationSeq=1&retrySeq=2')
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1, desc='op detail')
    assert not page.locator('#autoRefresh').is_visible()
    assert not page.locator('#wfAutoRefresh').is_visible()
    assert not page.locator('#manualRefreshBtn').is_visible()


def test_tc_ui_02_no_new_switch_or_backend(page, ctx, wf_seed):
    root = ROOT
    index = open(os.path.join(root, 'resource', 'ui', 'index.html'), encoding='utf-8').read()
    canvas = open(os.path.join(root, 'resource', 'ui', 'workflow-canvas.js'), encoding='utf-8').read()
    assert 'var autoRefreshOn = true;' in index
    assert 'wfAutoRefreshOn' not in index
    assert 'WebSocket' not in index and 'EventSource' not in index
    assert 'WebSocket' not in canvas and 'EventSource' not in canvas
    assert re.search(r"poll_interval_ms", index)

    # 本需求只改前端：校验该需求提交自身没有改后端，而不是要求工作区永远没有后端改动。
    diff = subprocess.run(['git', '-C', root, 'show', '--name-only', '--pretty=format:', 'f78c6c9', '--', 'src', 'migrations'],
                          capture_output=True, text=True, encoding='utf-8')
    assert diff.returncode == 0
    assert not [x for x in diff.stdout.splitlines() if x.strip()]


def test_tc_ui_03_no_right_panel(page, ctx, wf_seed):
    _align_workflow_step(ctx, 'r07')
    page.goto(ctx.url('index.html') + '?runId=r07')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf detail')
    assert page.locator('#view-wf-detail .node-panel').count() == 0
    page.click('#execCanvas .dag-node[data-node="n-op"]')
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1, desc='op detail')
    page.click('#opBackBtn')
    wait_for(lambda: page.locator('#view-wf-detail.active').count() == 1, desc='wf detail again')
    assert page.locator('#view-wf-detail .node-panel').count() == 0
