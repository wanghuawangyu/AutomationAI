# -*- coding: utf-8 -*-
"""CLI 分页集成用例：列表参数、快照序号、名称解析、JSON 字段。"""
import json
import os
import sqlite3
import time
import urllib.request


def api(server, path, method='GET', body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(server.base + path, data=data, method=method,
                                 headers={'Content-Type': 'application/json'})
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.loads(r.read() or b'null')


def seed_clients(server, n=12):
    for i in range(n):
        api(server, '/api/clients', 'POST', {
            'name': 'cli_pg_%02d' % i, 'type': 'bash', 'command': 'echo', 'binaryPath': 'echo',
        })


def seed_runs(server, n=13):
    conn = sqlite3.connect(os.path.join(server.run_dir, 'data', 'data.db'), timeout=10)
    now = int(time.time() * 1000)
    try:
        for i in range(n):
            conn.execute(
                "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,"
                "target_kind,target_id,target_version,target_name,name,inputs,workspace,status,"
                "created_at_ms,updated_at_ms,started_at_ms,duration_ms) "
                "VALUES(?,'cli_job','persistent',1,'job','manual','op','cli_op',1,'op',"
                "'run','{}','/path/cli',?,?,?,?,10)",
                ('cli_run_%02d' % i, 'success', str(now - i * 1000),
                 str(now - i * 1000), str(now - i * 1000)),
            )
        conn.commit()
    finally:
        conn.close()


def test_cli_entity_paging_json_contract(server, cli):
    seed_clients(server)
    code, out, err = cli('client', 'list', '--page', '2', '--page-size', '10', '--format', 'json')
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert body['total'] == 12 and body['page'] == 2 and body['pageSize'] == 10
    assert len(body['items']) == 2
    assert [x['index'] for x in body['items']] == [11, 12]
    assert 'page_size' not in body


def test_cli_snapshot_index_and_name_resolution(server, cli):
    seed_clients(server)
    expected = api(server, '/api/clients?page=2&pageSize=10')['items'][0]
    code, _, err = cli('client', 'list', '--page', '2', '--page-size', '10')
    assert code == 0, err
    code, out, err = cli('client', 'get', '11', '--format', 'json')
    assert code == 0, (code, out, err)
    assert json.loads(out)['clientId'] == expected['clientId'], '快照第 2 页首项应解析为全量第 11 项'
    code, out, err = cli('client', 'get', 'cli_pg_11', '--format', 'json')
    assert code == 0, (code, out, err)
    assert json.loads(out)['name'] == 'cli_pg_11', '名称应走 options keyword 精确解析'


def test_cli_runs_paging_and_all(server, cli):
    seed_runs(server, 13)
    code, out, err = cli('runs', 'list', '--page', '2', '--page-size', '10', '--format', 'json')
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert body['total'] == 13 and body['page'] == 2 and body['pageSize'] == 10
    assert len(body['items']) == 3
    assert [x['index'] for x in body['items']] == [11, 12, 13]

    code, out, err = cli('runs', 'list', '--all', '--format', 'json')
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert len(body['items']) == 13


def test_cli_legacy_page_size_has_no_server_effect(server, cli):
    seed_clients(server)
    code, out, err = cli('client', 'list', '--format', 'json')
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert body['pageSize'] == 10 and len(body['items']) == 10
