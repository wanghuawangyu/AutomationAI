# -*- coding: utf-8 -*-
"""后端分页：五个管理列表服务端分页、pageSize 同步、Runs 刷新保持当前页与筛选。"""
import os
import sqlite3
import time

from conftest import rows_text, rows_text_runs, wait_for

MANAGEMENT = ['/api/clients', '/api/ops', '/api/workflows', '/api/jobs']
OPTIONS = [p + '/options' for p in MANAGEMENT]


def _mk_client(ctx, i):
    st, r = ctx.api('/api/clients', 'POST', {
        'name': 'pg_client_%02d' % i, 'type': 'bash', 'command': 'echo',
        'binaryPath': 'echo',
    })
    assert st == 200, (st, r)
    return r


def _mk_op(ctx, i):
    st, r = ctx.api('/api/ops', 'POST', {
        'name': 'pg_op_%02d' % i, 'type': 'bash', 'content': 'echo hi',
        'inputs': [{'name': 'x'}], 'outputs': [],
    })
    assert st == 200, (st, r)
    return r


def _mk_workflow(ctx, i, op):
    nodes = [
        {'workflowNodeId': 's%d' % i, 'label': 'Start', 'kind': 'start', 'position': {'x': 20, 'y': 120}},
        {'workflowNodeId': 'n%d' % i, 'label': 'op', 'kind': 'op', 'opId': op['opId'],
         'opVersion': op['version'], 'position': {'x': 300, 'y': 120}},
        {'workflowNodeId': 'e%d' % i, 'label': 'End', 'kind': 'end', 'position': {'x': 600, 'y': 120}},
    ]
    st, r = ctx.api('/api/workflows', 'POST', {
        'name': 'pg_wf_%02d' % i, 'workspace': '', 'inputs': [], 'outputs': [],
        'nodes': nodes,
        'edges': [{'from': 's%d' % i, 'to': 'n%d' % i, 'condition': 'on_success'},
                  {'from': 'n%d' % i, 'to': 'e%d' % i, 'condition': 'on_success'}],
    })
    assert st == 200, (st, r)
    return r


def _mk_job(ctx, i, op, client):
    st, r = ctx.api('/api/jobs', 'POST', {
        'name': 'pg_job_%02d' % i,
        'target': {'kind': 'op', 'opId': op['opId'], 'opVersion': op['version'],
                   'clientId': client['clientId']},
        'workspace': '/path/pg', 'inputs': {}, 'trigger': {'kind': 'manual'},
        'concurrency': 'skip', 'enabled': True,
    })
    assert st == 200, (st, r)
    return r


def _seed_all(ctx):
    clients = [_mk_client(ctx, i) for i in range(12)]
    ops = [_mk_op(ctx, i) for i in range(12)]
    for i in range(12):
        _mk_workflow(ctx, i, ops[0])
        _mk_job(ctx, i, ops[0], clients[0])


def _insert_runs(server, n=25, status='success'):
    conn = sqlite3.connect(os.path.join(server.run_dir, 'data', 'data.db'), timeout=10)
    now = int(time.time() * 1000)
    try:
        for i in range(n):
            conn.execute(
                "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,"
                "target_kind,target_id,target_version,target_name,name,inputs,workspace,status,"
                "created_at_ms,updated_at_ms,started_at_ms,duration_ms) "
                "VALUES(?,'pg_job','persistent',1,'job','manual','op','pg_op',1,'op',"
                "'run','{}','/path/pg',?,?,?,?,10)",
                ('pg_run_%02d' % i, status, str(now - i * 1000), str(now - i * 1000), str(now - i * 1000)),
            )
        conn.commit()
    finally:
        conn.close()


def test_all_management_lists_use_server_paging(ctx):
    _seed_all(ctx)
    for path in MANAGEMENT:
        st, body = ctx.api(path)
        assert st == 200, (path, st, body)
        assert len(body['items']) == 10, (path, len(body['items']))
        assert body['total'] == 12 and body['page'] == 1 and body['pageSize'] == 10, body
        assert 'page_size' not in body, body
        st, second = ctx.api(path + '?page=2&pageSize=10')
        assert st == 200 and len(second['items']) == 2, (path, second)
        st, legacy = ctx.api(path + '?page_size=3')
        assert st == 200 and len(legacy['items']) == 10, (path, '旧参数不应生效')
        st, filtered = ctx.api(path + '?keyword=none-match')
        assert st == 200 and filtered['total'] == 0 and not filtered['items'], (path, filtered)

    for path in OPTIONS:
        st, body = ctx.api(path)
        assert st == 200 and body['pageSize'] == 1000 and len(body['items']) == 12, (path, body)


def test_client_paging_page_size_and_browser_reload(page, ctx):
    _seed_all(ctx)
    page.goto(ctx.url('client.html'))
    wait_for(lambda: '共 12 条' in page.locator('#totalCount').inner_text(), desc='12 clients')
    assert page.locator('#pageInfo').inner_text().strip() == '1 / 2'
    assert len(rows_text(page)) == 10

    page.click('#nextPage')
    wait_for(lambda: page.locator('#pageInfo').inner_text().strip() == '2 / 2', desc='page 2')
    assert len(rows_text(page)) == 2

    page.select_option('#pageSize', '50')
    wait_for(lambda: page.locator('#pageInfo').inner_text().strip() == '1 / 1', desc='pageSize 50')
    assert len(rows_text(page)) == 12

    page.reload()
    wait_for(lambda: '共 12 条' in page.locator('#totalCount').inner_text(), desc='reload')
    assert page.locator('#pageInfo').inner_text().strip() == '1 / 2'
    assert page.locator('#pageSize').input_value() == '10'
    assert len(rows_text(page)) == 10


def test_runs_refresh_keeps_current_page_and_filter(page, ctx):
    _insert_runs(ctx, 25)
    page.goto(ctx.url('index.html'))
    wait_for(lambda: '共 25' in page.locator('#totalCount').inner_text(), desc='25 runs')
    assert page.locator('#pageInfo').inner_text().strip() == '1 / 3'
    page.click('#nextPage')
    wait_for(lambda: page.locator('#pageInfo').inner_text().strip() == '2 / 3', desc='runs page 2')
    assert len(rows_text_runs(page)) == 10

    page.select_option('#statusFilter', 'success')
    wait_for(lambda: page.locator('#pageInfo').inner_text().strip() == '1 / 3', desc='filter resets page')
    page.click('#nextPage')
    wait_for(lambda: page.locator('#pageInfo').inner_text().strip() == '2 / 3', desc='page 2 after filter')

    page.evaluate('refreshActiveView()')
    page.wait_for_timeout(500)
    assert page.locator('#pageInfo').inner_text().strip() == '2 / 3'
    assert page.locator('#statusFilter').input_value() == 'success'
    assert len(rows_text_runs(page)) == 10

    page.click('button:has-text("刷新")')
    wait_for(lambda: len(rows_text_runs(page)) == 10, desc='manual refresh rows')
    assert page.locator('#pageInfo').inner_text().strip() == '2 / 3'
    assert page.locator('#statusFilter').input_value() == 'success'

    page.reload()
    wait_for(lambda: '共 25' in page.locator('#totalCount').inner_text(), desc='reload reset')
    assert page.locator('#pageInfo').inner_text().strip() == '1 / 3'
    assert page.locator('#statusFilter').input_value() == ''
