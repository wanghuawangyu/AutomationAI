# -*- coding: utf-8 -*-
"""CLI 分页集成测试的公共夹具：独立后端 + 独立 run_dir。"""
import os
import socket
import subprocess
import tempfile
import time

import pytest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))


def find_exe():
    cand = []
    env_t = os.environ.get('CARGO_TARGET_DIR')
    if env_t:
        cand.append(os.path.join(env_t, 'debug', 'ai-automation.exe'))
    cand.append(os.path.join(ROOT, 'target', 'debug', 'ai-automation.exe'))
    cand.append('D:/cargo_target/debug/ai-automation.exe')
    for c in cand:
        if os.path.exists(c):
            return c
    subprocess.run(['cargo', 'build'], cwd=ROOT, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for c in cand:
        if os.path.exists(c):
            return c
    raise RuntimeError('backend exe not found')


def free_port():
    for _ in range(50):
        s = socket.socket()
        s.bind(('127.0.0.1', 0))
        port = s.getsockname()[1]
        s.close()
        if port not in (1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101):
            return port
    raise RuntimeError('no port')


class Server:
    def __init__(self, proc, base, run_dir):
        self.proc = proc
        self.base = base
        self.run_dir = run_dir


@pytest.fixture(scope='session')
def exe_path():
    return find_exe()


@pytest.fixture()
def server(exe_path):
    port = free_port()
    run_dir = tempfile.mkdtemp(prefix='ai_cli_pg_')
    proc = subprocess.Popen(
        [exe_path, 'start', '-c', run_dir, '--port', str(port),
         '--static', os.path.join(ROOT, 'resource', 'ui')],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    base = 'http://127.0.0.1:%d' % port
    deadline = time.time() + 15
    import urllib.request
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(base + '/api/system/version', timeout=1) as r:
                if r.status == 200:
                    break
        except Exception:
            time.sleep(0.1)
    else:
        proc.kill()
        raise RuntimeError('backend did not start')
    yield Server(proc, base, run_dir)
    proc.kill()


@pytest.fixture()
def cli(server, exe_path):
    def _run(*args, timeout=60):
        cp = subprocess.run([exe_path, '-c', server.run_dir, *args],
                            capture_output=True, text=True, encoding='utf-8',
                            errors='replace', timeout=timeout)
        return cp.returncode, cp.stdout, cp.stderr
    return _run
