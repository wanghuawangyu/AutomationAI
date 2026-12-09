# -*- coding: utf-8 -*-
"""AI 自动化 —— Python + Playwright 集成测试

层级目标：Rust 后端(db/业务/API) + JS 前端(原型页接真实 API)；
每用例独立后端进程(全新 run_dir + 独立端口 + 全新 SQLite)，保证确定性。
"""
import json
import os
import shutil
import socket
import sqlite3
import subprocess
import sys
import re
import tempfile
import time

import pytest
from playwright.sync_api import sync_playwright, expect

HERE = os.path.dirname(os.path.abspath(__file__))
TESTS_DIR = os.path.dirname(HERE)
ROOT = os.path.dirname(TESTS_DIR)
PROTOTYPE = os.path.join(ROOT, 'resource', 'ui')
FIXTURES = os.path.join(TESTS_DIR, 'fixtures')
BACKEND = ROOT  # 后端 Cargo 工程位于项目根目录

# ============ 工具函数 ============

def free_port():
    # Chromium 拒绝访问部分端口（如 4045），随机端口命中时 page.goto 会报 ERR_UNSAFE_PORT。
    unsafe = {1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77,
              79, 87, 95, 101, 102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123,
              135, 137, 139, 143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526,
              530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993,
              995, 1719, 1720, 1723, 2049, 3659, 4045, 5060, 5061, 6000, 6566, 6697,
              10080}
    for _ in range(50):
        s = socket.socket()
        s.bind(('127.0.0.1', 0))
        port = s.getsockname()[1]
        s.close()
        if port not in unsafe and not 6665 <= port <= 6669:
            return port
    raise RuntimeError('无法分配 Chromium 可访问端口')


def find_exe():
    cand = []
    env_t = os.environ.get('CARGO_TARGET_DIR')
    if env_t:
        cand.append(os.path.join(env_t, 'debug', 'ai-automation.exe'))
    cand.append(os.path.join(BACKEND, 'target', 'debug', 'ai-automation.exe'))
    cand.append('D:/cargo_target/debug/ai-automation.exe')
    for c in cand:
        if os.path.exists(c):
            return c
    # 兜底编译
    subprocess.run(['cargo', 'build'], cwd=BACKEND, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for c in cand:
        if os.path.exists(c):
            return c
    raise RuntimeError('backend exe not found')


def api_request(context, base, path, method='GET', body=None, timeout=8000):
    """HTTP 调用（urllib 直连，context 参数仅为兼容旧签名；返回 (status, json)）"""
    import urllib.request, urllib.error
    url = base + path
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method,
                                 headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=timeout / 1000) as r:
            return r.status, json.loads(r.read() or b'null')
    except urllib.error.HTTPError as e:
        raw = e.read()
        try:
            return e.code, json.loads(raw or b'null')
        except Exception:
            return e.code, None


def wait_terminal(context, base, run_id, statuses=('success', 'failed', 'timeout', 'cancelled'), timeout=25000):
    deadline = time.time() + timeout / 1000
    last = None
    while time.time() < deadline:
        st, body = api_request(context, base, '/api/runs/%s' % run_id)
        if st == 200 and body:
            last = body
            if body.get('status') in statuses:
                return body
        time.sleep(0.2)
    raise AssertionError('run %s not terminal, last=%s' % (run_id, last))


def import_yaml(context, base, endpoint, file_path):
    with open(file_path, encoding='utf-8') as f:
        text = f.read()
    return api_request(context, base, endpoint, 'POST', {'yaml': text})


def import_zip(context, base, endpoint, file_path):
    import base64 as b64
    with open(file_path, 'rb') as f:
        data = b64.b64encode(f.read()).decode()
    return api_request(context, base, endpoint, 'POST', {'zip': data})


def db_inject(run_dir, sql_path):
    db_path = os.path.join(run_dir, 'data', 'data.db')
    with open(sql_path, encoding='utf-8') as f:
        sql = f.read()
    conn = sqlite3.connect(db_path, timeout=10)
    try:
        conn.executescript(sql)
        conn.commit()
    finally:
        conn.close()


def rows_text(page, scope=None):
    """列表数据行（首格含 ▶ 箭头的行；client/op/workflow/job 通用）"""
    root = scope or page
    texts = root.locator('tbody tr td:first-child').all_inner_texts()
    return [t for t in texts if '▶' in t]


def rows_text_runs(page, scope=None):
    """运行历史列表数据行（无箭头；限定 #view-list，排除详情视图的静态示例表）"""
    root = scope or page
    return root.locator('#view-list tbody tr:not(.detail-row) td:first-child').all_inner_texts()


def wait_for(fn, timeout=6000, interval=0.15, desc='condition'):
    deadline = time.time() + timeout / 1000
    last_err = None
    while time.time() < deadline:
        try:
            v = fn()
            if v:
                return v
        except Exception as e:  # noqa
            last_err = e
        time.sleep(interval)
    import traceback
    frames = [f for f in traceback.extract_stack() if 'test_' in f.filename or f.filename.endswith('conftest.py')]
    loc = ('%s:%d' % (frames[-2].filename.split('ui')[-1], frames[-2].lineno)) if len(frames) >= 2 else '?'
    raise AssertionError('timeout waiting for %s (%s); last=%r' % (desc, loc, last_err))


def setup_export_dir(page, d):
    page.evaluate('d => { window.__pickExportDir = () => d; }', d)


# ============ fixtures ============

@pytest.fixture(scope='session')
def exe_path():
    return find_exe()


@pytest.fixture(scope='session')
def pw():
    p = sync_playwright().start()
    yield p
    p.stop()


@pytest.fixture(scope='session')
def browser(pw):
    b = pw.chromium.launch(headless=True)
    yield b
    b.close()


class Server:
    def __init__(self, proc, base, run_dir, port):
        self.proc = proc
        self.base = base
        self.run_dir = run_dir
        self.port = port

    def api(self, path, method='GET', body=None):
        """HTTP 调用（urllib 直连；返回 (status, json)）"""
        import urllib.request, urllib.error
        url = self.base + path
        data = json.dumps(body).encode() if body is not None else None
        req = urllib.request.Request(url, data=data, method=method,
                                     headers={'Content-Type': 'application/json'})
        try:
            with urllib.request.urlopen(req, timeout=15) as r:
                return r.status, (json.loads(r.read() or b'null') if r.status != 200 or True else None)
        except urllib.error.HTTPError as e:
            raw = e.read()
            try:
                return e.code, json.loads(raw or b'null')
            except Exception:
                return e.code, None

    def url(self, page_name):
        return self.base + '/' + page_name


@pytest.fixture()
def server(exe_path):
    port = free_port()
    run_dir = tempfile.mkdtemp(prefix='ai_t_')
    args = [exe_path, 'start', '-c', run_dir, '--port', str(port), '--static', PROTOTYPE]
    proc = subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    base = 'http://127.0.0.1:%d' % port
    deadline = time.time() + 15
    ok = False
    import urllib.request
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(base + '/api/system/version', timeout=1) as r:
                if r.status == 200:
                    ok = True
                    break
        except Exception:
            time.sleep(0.1)
    if not ok:
        proc.kill()
        raise RuntimeError('backend did not start')
    s = Server(proc, base, run_dir, port)
    yield s
    proc.kill()


@pytest.fixture()
def context(browser):
    # 1680 宽视口：DAG 画布 End 节点（x≈1400）在视口内，锚点连线 elementFromPoint 才能命中
    ctx = browser.new_context(viewport={'width': 1680, 'height': 950})
    yield ctx
    ctx.close()


@pytest.fixture()
def page(context):
    page = context.new_page()
    errors = []
    page.on('pageerror', lambda e: errors.append(str(e)))
    page._js_errors = errors
    yield page


@pytest.fixture()
def ctx(server, context):
    """便捷组合：server + context.request API 访问"""
    return server


# ============ 业务辅助（fixture 形式，供各模块复用） ============

def seed_ops(ctx, which=None):
    """导入 tc_o2 数据集（默认仅 tc_o2_XX.yaml；可用 which 指定附加文件，如 op_sleep3.yaml）"""
    d = os.path.join(FIXTURES, 'tc_o2')
    files = sorted(f for f in os.listdir(d)
                   if f.endswith('.yaml') and (re.match(r'tc_o2_\d+\.yaml$', f) or (which and f in which)))
    out = {}
    for f in files:
        st, body = import_yaml(ctx, ctx.base, '/api/ops/import', os.path.join(d, f))
        if st == 409 and isinstance(body, dict) and (body.get('error') or {}).get('code') == 'OP_NAME_EXISTS':
            continue   # 同内容重复导入（seed 幂等）：视为已就绪
        assert st == 200, (f, st, body)
        out[body['name']] = body
    return out


def seed_clients_exec(ctx):
    """导入可执行 Client：bash-build / py-runner / ps-runner / Claude Code(prompt)"""
    created = {}
    spec = [
        ('bash-build', 'bash', None, BASH_PATH),
        ('py-runner', 'python', None, PY_PATH),
        ('ps-runner', 'powershell', None, PS_PATH),
    ]
    for name, ctype, _cmd, binp in spec:
        body = {'name': name, 'type': ctype, 'binaryPath': binp, 'exitCodeSuccess': [0]}
        st, r = ctx.api('/api/clients', 'POST', body)
        assert st == 200, (name, st, r)
        created[name] = r
    return created


BASH_PATH = shutil.which('bash') or r'C:\Program Files\Git\bin\bash.exe'
PY_PATH = sys.executable.replace('\\', '/')
PS_PATH = shutil.which('powershell') or r'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe'


def seed_prompt_client(ctx, name='Claude Code'):
    """prompt 型 Client：command=python，stdin 投递（可真实执行）"""
    args = ('-X utf8 -c "import sys,base64; d=sys.stdin.buffer.read(); '
            'sys.stdout.write(\'OUTPUT_ARGS: approved: \'+base64.b64encode(b\'true\').decode()+chr(10)); '
            'sys.stdout.write(\'PROMPT_LEN:\'+str(len(d))+chr(10))"')
    body = {'name': name, 'type': 'prompt', 'command': PY_PATH, 'argsTemplate': args,
            'inputMode': 'stdin', 'outputMode': 'text', 'exitCodeSuccess': [0]}
    st, r = ctx.api('/api/clients', 'POST', body)
    if st != 200 and 'exists' in str(r):
        st, r = ctx.api('/api/clients', 'GET')
        r = [c for c in r['items'] if c['name'] == name][0]
    assert st == 200, (st, r)
    return r


def create_op(ctx, name, ctype, content, timeout_seconds=30, inputs=None, outputs=None, desc='', workspace=''):
    body = {'name': name, 'type': ctype, 'content': content, 'timeoutSeconds': timeout_seconds,
            'inputs': inputs or [], 'outputs': outputs or [], 'description': desc, 'workspace': workspace}
    st, r = ctx.api('/api/ops', 'POST', body)
    assert st == 200, (st, r)
    return r


def create_workflow(ctx, name, nodes, edges, inputs=None, outputs=None, desc='', workspace=''):
    body = {'name': name, 'description': desc, 'workspace': workspace, 'inputs': inputs or [], 'outputs': outputs or [],
            'nodes': nodes, 'edges': edges}
    st, r = ctx.api('/api/workflows', 'POST', body)
    assert st == 200, (st, r)
    return r


def node(nid, label, kind, x=40, y=120, **kw):
    d = {'workflowNodeId': nid, 'label': label, 'kind': kind, 'position': {'x': x, 'y': y}}
    d.update(kw)
    return d


def create_job(ctx, name, target, trigger, inputs=None, concurrency='skip', workspace='/path/to/workspace', enabled=True, desc=''):
    body = {'name': name, 'description': desc, 'target': target, 'workspace': workspace,
            'inputs': inputs or {}, 'trigger': trigger, 'concurrency': concurrency, 'enabled': enabled}
    st, r = ctx.api('/api/jobs', 'POST', body)
    assert st == 200, (st, r)
    return r


def client_id_of(ctx, name):
    st, r = ctx.api('/api/clients?pageSize=1000')
    return [c for c in r['items'] if c['name'] == name][0]['clientId']


def op_id_of(ctx, name):
    st, r = ctx.api('/api/ops?pageSize=1000')
    return [o for o in r['items'] if o['name'] == name][0]['opId']


def wf_id_of(ctx, name):
    st, r = ctx.api('/api/workflows?pageSize=1000')
    return [w for w in r['items'] if w['name'] == name][0]['workflowId']


def job_id_of(ctx, name):
    st, r = ctx.api('/api/jobs?pageSize=1000')
    return [j for j in r['items'] if j['name'] == name][0]['jobId']


def next_minute_wait(sec_buffer=2.5):
    """等待到下一个分钟边界（scheduler cron `* * * * *` 到点）"""
    now = time.time()
    target = (int(now // 60) + 1) * 60 + sec_buffer
    time.sleep(max(0.5, target - now))


def col_of(page, header_text):
    """表头列序（1-based nth-child）"""
    idx = page.evaluate(
        """ht => {
          const ths = [...document.querySelectorAll('thead th')];
          const i = ths.findIndex(t => t.textContent.includes(ht));
          return i + 1;
        }""", header_text)
    return idx


def col_values(page, header_text):
    idx = col_of(page, header_text)
    return page.locator('tbody tr:not(.detail-row) td:nth-child(%d)' % idx).all_inner_texts()
