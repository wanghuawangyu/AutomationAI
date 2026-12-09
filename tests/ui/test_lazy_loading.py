# -*- coding: utf-8 -*-
"""增量需求：共享侧边栏、按需加载、轻型列表 + 全量详情。"""
import re
from urllib.parse import urlparse
import urllib.request

from conftest import (client_id_of, create_job, create_op, create_workflow, job_id_of, node,
                      op_id_of, rows_text, seed_clients_exec, seed_ops, wait_for, wf_id_of)


def _api_paths(page, requests):
    return [urlparse(u).path for u in requests if urlparse(u).path.startswith('/api/')]


def _clear(requests):
    requests.clear()


def _wait_list(page, text='共'):
    wait_for(lambda: text in page.locator('#totalCount').first.inner_text(), desc='list loaded')
    page.wait_for_timeout(400)


def test_sidebar_shared_across_pages(page, server):
    """六个页面共用同一套侧边栏 DOM / 菜单，不再各页复制。"""
    expected = [
        ('index.html', 'runs', '运行历史'),
        ('client.html', 'client', 'Client 管理'),
        ('op.html', 'op', 'OP 管理'),
        ('workflow.html', 'workflow', 'Workflow 管理'),
        ('job.html', 'job', 'Job 管理'),
        ('settings.html', 'settings', '设置'),
    ]
    for path, page_id, label in expected:
        page.goto(server.url(path))
        wait_for(lambda: page.locator('#app-sidebar .menu-item').count() >= 5, desc=path + ' sidebar')
        assert page.locator('#app-sidebar').count() == 1
        assert page.locator('#app-sidebar').get_attribute('data-page') == page_id
        if page_id == 'settings':
            assert page.locator('#app-sidebar .foot-settings.active').count() == 1
            assert label in page.locator('#app-sidebar .foot-settings').inner_text()
        else:
            assert label in page.locator('#app-sidebar .menu-item.active').inner_text()
        assert page.locator('#app-sidebar .menu-item').count() == 5


def test_management_pages_load_only_own_list(page, server, ctx):
    """Client/OP/Workflow/Job 首屏只请求自身列表，且各一次。"""
    seed_ops(ctx)
    seed_clients_exec(ctx)
    create_op(ctx, 'lazy_op', 'bash', 'echo hi')
    create_workflow(ctx, 'lazy_wf',
                    [node('n-s', 'Start', 'start'), node('n-e', 'End', 'end')],
                    [{'from': 'n-s', 'to': 'n-e'}])
    create_job(ctx, 'lazy_job', {'kind': 'op', 'opId': op_id_of(ctx, 'lazy_op'), 'opVersion': 1,
                                 'clientId': client_id_of(ctx, 'bash-build')}, {'kind': 'manual'})

    requests = []
    page.on('request', lambda r: requests.append(r.url))

    cases = [
        ('client.html', 'clients'),
        ('op.html', 'ops'),
        ('workflow.html', 'workflows'),
        ('job.html', 'jobs'),
    ]
    for path, own in cases:
        _clear(requests)
        page.goto(server.url(path))
        _wait_list(page)
        paths = _api_paths(page, requests)
        for name in ('clients', 'settings', 'ops', 'workflows', 'jobs', 'runs'):
            count = len([p for p in paths if re.match(r'^/api/%s(/|$)' % name, p)])
            if name == own:
                assert count == 1, (path, name, count, paths)
            else:
                assert count == 0, (path, name, count, paths)
        # 首屏不加载工作区列表
        assert not [p for p in paths if p.startswith('/api/workspaces')], (path, paths)


def test_light_list_and_full_detail(page, server, ctx):
    """列表只返回列表字段；单对象详情返回全量字段。"""
    seed_ops(ctx)
    create_op(ctx, 'light_op', 'bash', 'echo hi', workspace='/light-ws',
              inputs=[{'name': 'x', 'type': 'string', 'required': False}])
    create_workflow(ctx, 'light_wf',
                    [node('n-s', 'Start', 'start'), node('n-e', 'End', 'end')],
                    [{'from': 'n-s', 'to': 'n-e'}], workspace='/light-wf')
    seed_clients_exec(ctx)
    cid = client_id_of(ctx, 'bash-build')
    create_job(ctx, 'light_job', {'kind': 'op', 'opId': op_id_of(ctx, 'light_op'), 'opVersion': 1,
                                  'clientId': cid}, {'kind': 'manual'},
               inputs={'x': '1'}, workspace='/light-job')

    st, ops = ctx.api('/api/ops?pageSize=1000')
    op = [o for o in ops['items'] if o['name'] == 'light_op'][0]
    assert 'content' not in op and 'workspace' not in op
    assert 'inputs' not in op and 'outputs' not in op
    st, op_detail = ctx.api('/api/ops/' + op['opId'])
    assert op_detail['content'] == 'echo hi' and op_detail['workspace'] == '/light-ws'

    st, wfs = ctx.api('/api/workflows?pageSize=1000')
    wf = [w for w in wfs['items'] if w['name'] == 'light_wf'][0]
    assert 'nodes' not in wf and 'edges' not in wf and 'workspace' not in wf
    assert wf['nodeCount'] == 0 and 'inputCount' in wf and 'outputCount' in wf
    st, wf_detail = ctx.api('/api/workflows/' + wf['workflowId'])
    assert 'nodes' in wf_detail and wf_detail['workspace'] == '/light-wf'

    st, jobs = ctx.api('/api/jobs?pageSize=1000')
    job = [j for j in jobs['items'] if j['name'] == 'light_job'][0]
    assert 'inputs' not in job and job['targetName'] == 'light_op'
    st, job_detail = ctx.api('/api/jobs/' + job['jobId'])
    assert job_detail['inputs'] == {'x': '1'} and job_detail['workspace'] == '/light-job'


def test_op_detail_fetched_on_expand(page, server, ctx):
    """OP 页首屏不取单对象详情；展开后才请求详情与运行历史。"""
    seed_ops(ctx)
    requests = []
    page.on('request', lambda r: requests.append(r.url))
    page.goto(server.url('op.html'))
    _wait_list(page)
    paths = _api_paths(page, requests)
    assert not [p for p in paths if re.match(r'^/api/ops/[^/?]+$', p)], paths

    page.locator('tbody tr', has_text='op_bash_clean').first.locator('td').first.click()
    wait_for(lambda: '清理缓存' in page.locator('.detail-row:visible').inner_text(), desc='op detail')
    paths = _api_paths(page, requests)
    assert any(re.match(r'^/api/ops/[^/?]+$', p) for p in paths), paths
    page.locator('.detail-row:visible .ht-tab').nth(1).click()
    wait_for(lambda: any('/runs' in p for p in _api_paths(page, requests)), desc='op history loaded')
    paths = _api_paths(page, requests)
    assert any('/runs' in p for p in paths), paths


def test_op_detail_expands_from_non_name_cell(page, server, ctx):
    """点击行内类型/描述等非名称区域也应展开详情并请求单对象接口。"""
    seed_ops(ctx)
    create_op(
        ctx, 'row_click_op', 'bash', 'echo row click', desc='点行内任意位置',
        inputs=[{'name': 'who', 'type': 'string', 'required': False, 'description': '谁'}])
    op_id = op_id_of(ctx, 'row_click_op')
    page.goto(server.url('op.html'))
    _wait_list(page)

    requests = []
    page.on('request', lambda r: requests.append(r.url))
    row = page.locator('tbody tr', has_text='row_click_op').first
    row.locator('td').nth(3).click()   # 描述列，不是名称列
    wait_for(lambda: 'echo row click' in page.locator('.detail-row:visible').inner_text(),
             desc='op detail from non-name cell')
    detail = page.locator('.detail-row:visible').inner_text()
    assert 'who (string)' in detail
    assert '点行内任意位置' in detail
    assert any(re.match(r'^/api/ops/%s$' % re.escape(op_id), p)
               for p in _api_paths(page, requests)), requests


def test_static_assets_disable_browser_cache(page, server):
    """本地 UI 随版本发布更新，静态资源必须禁止浏览器复用旧缓存。"""
    with urllib.request.urlopen(server.url('op.html'), timeout=10) as r:
        cc = r.headers.get('Cache-Control', '')
    assert 'no-store' in cc.lower(), cc


def test_job_editor_loads_references_on_open(page, server, ctx):
    """Job 页首屏不取工作区/OP/Workflow/Client 引用；打开编辑器才按需加载。"""
    seed_ops(ctx)
    seed_clients_exec(ctx)
    cid = client_id_of(ctx, 'bash-build')
    create_op(ctx, 'edit_op', 'bash', 'echo hi')
    create_job(ctx, 'edit_job', {'kind': 'op', 'opId': op_id_of(ctx, 'edit_op'), 'opVersion': 1,
                                 'clientId': cid}, {'kind': 'manual'})

    requests = []
    page.on('request', lambda r: requests.append(r.url))
    page.goto(server.url('job.html'))
    _wait_list(page)
    paths = _api_paths(page, requests)
    for name in ('workspaces', 'clients', 'ops', 'workflows'):
        assert not [p for p in paths if re.match(r'^/api/%s(/|$)' % name, p)], (name, paths)

    page.locator('tbody tr', has_text='edit_job').first.locator('button:has-text("编辑")').click()
    wait_for(lambda: page.input_value('#jobName') == 'edit_job', desc='job editor opened')
    paths = _api_paths(page, requests)
    for name in ('workspaces', 'clients', 'ops', 'workflows'):
        assert [p for p in paths if re.match(r'^/api/%s(/|$)' % name, p)], (name, paths)
