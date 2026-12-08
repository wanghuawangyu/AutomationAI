# -*- coding: utf-8 -*-
"""M5 T5.4 UI-LIVE-01..23：OP 详情实时输出、滚动、终态回退与生命周期。

通过 Playwright 路由拦截后端响应，页面使用真实 index.html 的实时状态机；
每个用例只控制系统时钟外部可见的输入（200 增量 / 404 终态 / Run 快照）。
"""
import json
import time
from urllib.parse import urlparse

import pytest
from playwright.sync_api import expect

from conftest import wait_for


def _run(status="running", steps=None, name="run-live"):
    step = {
        "stepId": "s1", "opName": "op1", "opVersion": 1, "status": status,
        "activationSeq": 1, "retrySeq": 1, "durationMs": None,
        "startedAtMs": 1760000000000, "finishedAtMs": None,
        "error": "", "rawOutput": "", "inputs": {"p": "v"}, "outputs": {},
        "clientId": "c1", "clientName": "cli",
    }
    if steps:
        step.update(steps)
    return {
        "runId": "r1", "name": name, "workspace": "ws", "status": status,
        "target": {"kind": "op", "opName": "op1"}, "steps": [step],
    }


def _chunk(stdout="", stderr="", has_more=False, reset=False, status="running"):
    return {
        "stdout": stdout, "stderr": stderr,
        "stdoutOffset": len(stdout), "stderrOffset": len(stderr),
        "hasMore": has_more, "reset": reset, "status": status,
    }


class Live:
    def __init__(self, run=None):
        self.run = run or _run()
        self.queue = []
        self.mode = "live"
        self.requests = []
        self.offsets = []
        self.output_status = 200

    def add(self, **kw):
        self.queue.append(_chunk(**kw))

    def terminal(self, run):
        self.run = run
        self.mode = "terminal"


def install(page, live, trace=None):
    def handler(route):
        u = urlparse(route.request.url)
        path = u.path
        if path == "/api/settings":
            return route.fulfill(status=200, content_type="application/json", body="{}")
        if path in ("/api/system/status", "/api/system/version"):
            return route.fulfill(status=200, content_type="application/json", body='{"version":"t"}')
        if path == "/api/runs/r1":
            return route.fulfill(status=200, content_type="application/json", body=json.dumps(live.run))
        if path == "/api/runs/r1/steps/s1/output":
            live.requests.append(u.query)
            live.offsets.append((u.query, path))
            if trace is not None:
                trace.append(path)
            if live.mode == "terminal":
                body = {"error": {"code": "OUTPUT_NOT_FOUND", "message": "已结束"}}
                return route.fulfill(status=404, content_type="application/json", body=json.dumps(body))
            if live.output_status != 200:
                body = {"error": {"code": "VALIDATION_ERROR", "message": "bad query"}}
                return route.fulfill(status=live.output_status, content_type="application/json", body=json.dumps(body))
            if live.queue:
                data = live.queue.pop(0)
            else:
                data = _chunk()
            return route.fulfill(status=200, content_type="application/json", body=json.dumps(data))
        if path.startswith("/api/runs"):
            return route.fulfill(status=200, content_type="application/json", body=json.dumps(live.run))
        # 其余列表/详情接口返回空集合，避免页面初始化报错
        body = "[]" if path.endswith("s") else "{}"
        return route.fulfill(status=200, content_type="application/json", body=body)
    page.route("**/api/**", handler)


def open_detail(page, live, from_wf=False, select=None):
    page.goto(page._server.url("index.html"))
    page.wait_for_selector("#view-op-detail", state="attached")
    page.wait_for_function("typeof openOpDetail === 'function' && typeof RUNS !== 'undefined'")
    page.evaluate("""(arg) => {
        RUNS.length = 0; RUNS.push(arg.run); __rebuildMaps();
        openOpDetail('op1', 'v1', 'v1', arg.fromWf ? 'from-wf' : 'from-list', null, 'r1', arg.select);
    }""", {"run": live.run, "fromWf": from_wf, "select": select})


def text(page):
    return page.locator("#opOutputBlock").inner_text()


def at_bottom(page):
    return page.evaluate("""() => { const e = document.getElementById('opOutputBlock');
        return (e.scrollHeight - e.scrollTop - e.clientHeight) <= 8; }""")


def bottom_gap(page):
    return page.evaluate("""() => { const e = document.getElementById('opOutputBlock');
        return e.scrollHeight - e.scrollTop - e.clientHeight; }""")


@pytest.fixture()
def live_page(page, server):
    page._server = server
    return page


def _open(page, live, **kw):
    install(page, live)
    open_detail(page, live, **kw)
    return live


def test_ui_live_01_appends_while_running(live_page):
    live = Live()
    live.add(stdout="line-1\n")
    live.add(stdout="line-2\n")
    _open(live_page, live)
    wait_for(lambda: "line-1" in text(live_page))
    wait_for(lambda: "line-2" in text(live_page))
    assert "line-1" in text(live_page) and "line-2" in text(live_page)


def test_ui_live_02_stderr_prefix_and_color(live_page):
    live = Live()
    live.add(stdout="out\n", stderr="bad\n")
    _open(live_page, live)
    wait_for(lambda: "bad" in text(live_page))
    span = live_page.locator("#opOutputBlock .live-stderr").first
    expect(span).to_contain_text("[stderr]")
    color = span.evaluate("e => getComputedStyle(e).color")
    assert color == "rgb(220, 38, 38)", color


def test_ui_live_03_follows_bottom(live_page):
    live = Live()
    live.add(stdout="\n".join("row-%d" % i for i in range(120)) + "\n")
    _open(live_page, live)
    wait_for(lambda: "row-119" in text(live_page))
    wait_for(lambda: at_bottom(live_page), desc="auto scroll bottom")
    # 边界：距底部 6px 仍属于“在底部”，新增输出必须继续跟随（文档阈值 8px）。
    gap = live_page.evaluate("""() => { const e = document.getElementById('opOutputBlock');
        e.scrollTop = e.scrollHeight - e.clientHeight - 6;
        return e.scrollHeight - e.scrollTop - e.clientHeight; }""")
    assert gap == 6
    live_page.evaluate("appendOpOutputText('near-bottom-line\\n', 'stdout', opOutputAtBottom())")
    wait_for(lambda: "near-bottom-line" in text(live_page))
    assert bottom_gap(live_page) <= 1


def test_ui_live_04_user_scroll_not_forced(live_page):
    live = Live()
    live.add(stdout="\n".join("row-%d" % i for i in range(120)) + "\n")
    _open(live_page, live)
    wait_for(lambda: "row-119" in text(live_page))
    live_page.evaluate("document.getElementById('opOutputBlock').scrollTop = 0")
    live.add(stdout="new-line\n")
    live_page.wait_for_timeout(1300)
    assert live_page.evaluate("document.getElementById('opOutputBlock').scrollTop") == 0


def test_ui_live_05_return_to_bottom_resumes(live_page):
    live = Live()
    live.add(stdout="\n".join("row-%d" % i for i in range(120)) + "\n")
    _open(live_page, live)
    wait_for(lambda: "row-119" in text(live_page))
    live_page.evaluate("const e=document.getElementById('opOutputBlock'); e.scrollTop=0")
    live.add(stdout="tail\n")
    live_page.wait_for_timeout(1300)
    live_page.evaluate("const e=document.getElementById('opOutputBlock'); e.scrollTop=e.scrollHeight")
    live.add(stdout="tail-2\n")
    wait_for(lambda: "tail-2" in text(live_page))
    assert at_bottom(live_page)


def test_ui_live_06_no_new_data_keeps_dom(live_page):
    live = Live()
    live.add(stdout="stable\n")
    _open(live_page, live)
    wait_for(lambda: "stable" in text(live_page))
    before = text(live_page)
    live_page.wait_for_timeout(2200)
    assert text(live_page) == before


def test_ui_live_07_terminal_404_falls_back_to_db(live_page):
    live = Live()
    live.add(stdout="live\n")
    _open(live_page, live)
    wait_for(lambda: "live" in text(live_page))
    terminal = _run("success", {"status": "success", "durationMs": 1234,
                                "finishedAtMs": 1760000005000, "rawOutput": "final-out"})
    live.terminal(terminal)
    wait_for(lambda: "final-out" in text(live_page), timeout=6000)
    assert "成功" in live_page.locator("#opInfoStatus").inner_text()
    assert "1.2s" in live_page.locator("#opInfoDuration").inner_text()


def test_ui_live_08_success_with_stderr_shows_both(live_page):
    live = Live(_run("success", {"status": "success", "rawOutput": "ok-out", "error": "warn-text"}))
    _open(live_page, live)
    assert "ok-out" in text(live_page)
    assert "[stderr]" in text(live_page) and "warn-text" in text(live_page)


def test_ui_live_09_failed_shows_raw_and_error(live_page):
    live = Live(_run("failed", {"status": "failed", "rawOutput": "partial", "error": "boom"}))
    _open(live_page, live)
    assert "partial" in text(live_page) and "boom" in text(live_page)


def test_ui_live_10_history_switch_resets_offsets(live_page):
    run = _run("running")
    run["steps"].append(dict(run["steps"][0], status="success", activationSeq=1, retrySeq=0,
                             rawOutput="older-out"))
    live = Live(run)
    live.add(stdout="latest-live\n")
    _open(live_page, live)
    wait_for(lambda: "latest-live" in text(live_page))
    live_page.select_option("#opHistorySelect", index=1)
    assert "older-out" in text(live_page)
    assert "latest-live" not in text(live_page)
    live.requests.clear()
    live.add(stdout="latest-live\n")
    live_page.select_option("#opHistorySelect", index=0)
    wait_for(lambda: "latest-live" in text(live_page))
    assert live.requests and "stdoutOffset=0" in live.requests[0]


def test_ui_live_11_workflow_node_down_live(live_page):
    live = Live()
    live.add(stdout="wf-live\n")
    _open(live_page, live, from_wf=True)
    wait_for(lambda: "wf-live" in text(live_page))


def test_ui_live_12_terminal_refreshes_workflow_canvas(live_page):
    live = Live()
    live.add(stdout="x\n")
    _open(live_page, live, from_wf=True)
    live_page.evaluate("window.__wfRefresh = 0; window.refreshWfNodesFromRun = function(){ window.__wfRefresh++; }")
    terminal = _run("success", {"status": "success", "rawOutput": "done"})
    live.terminal(terminal)
    wait_for(lambda: live_page.evaluate("window.__wfRefresh") > 0, timeout=6000)


def test_ui_live_13_leaving_detail_stops_polling(live_page):
    live = Live()
    live.add(stdout="x\n")
    _open(live_page, live)
    wait_for(lambda: "x" in text(live_page))
    live_page.evaluate("showView('list')")
    n = len(live.requests)
    live_page.wait_for_timeout(2200)
    assert len(live.requests) == n


def test_ui_live_14_deep_link_restores(live_page):
    live = Live()
    live.add(stdout="deep\n")
    install(live_page, live)
    live_page.goto(page_url(live_page, "index.html?runId=r1&stepId=s1&activationSeq=1&retrySeq=1"))
    wait_for(lambda: "deep" in text(live_page))


def page_url(page, suffix):
    return page._server.url(suffix)


def test_ui_live_15_waiting_shows_placeholder(live_page):
    live = Live(_run("waiting", {"status": "waiting"}))
    live.add()
    _open(live_page, live)
    assert "等待执行" in text(live_page)
    assert "OUTPUT_NOT_FOUND" not in text(live_page)


def test_ui_live_16_no_record_shows_unexecuted(live_page):
    live = Live(_run("running"))
    live.run["steps"] = []
    install(live_page, live)
    open_detail(live_page, live)
    assert "未执行" in text(live_page)
    assert not live.requests


def test_ui_live_17_cancelled_terminal(live_page):
    live = Live()
    live.add(stdout="before-cancel\n")
    _open(live_page, live)
    wait_for(lambda: "before-cancel" in text(live_page))
    terminal = _run("cancelled", {"status": "cancelled", "rawOutput": "db-out", "error": "cancelled"})
    live.terminal(terminal)
    wait_for(lambda: "db-out" in text(live_page), timeout=6000)
    assert "已取消" in live_page.locator("#opInfoStatus").inner_text()


def test_ui_live_18_reset_keeps_user_scroll(live_page):
    live = Live()
    live.add(stdout="\n".join("old-%d" % i for i in range(120)) + "\n")
    _open(live_page, live)
    wait_for(lambda: "old-119" in text(live_page))
    live_page.evaluate("document.getElementById('opOutputBlock').scrollTop = 100")
    live.add(stdout="\n".join("new-%d" % i for i in range(120)) + "\n", reset=True)
    wait_for(lambda: "new-119" in text(live_page), timeout=6000)
    assert live_page.evaluate("document.getElementById('opOutputBlock').scrollTop") == 100


def test_ui_live_19_history_switch_keeps_scroll_policy(live_page):
    run = _run("running")
    run["steps"].append(dict(run["steps"][0], status="success", activationSeq=1, retrySeq=0,
                             rawOutput="\n".join("old-%d" % i for i in range(120)) + "\n"))
    live = Live(run)
    live.add(stdout="\n".join("live-%d" % i for i in range(120)) + "\n")
    _open(live_page, live)
    wait_for(lambda: "live-119" in text(live_page))
    live_page.evaluate("document.getElementById('opOutputBlock').scrollTop = 0")
    live_page.select_option("#opHistorySelect", index=1)
    wait_for(lambda: "old-119" in text(live_page))
    assert at_bottom(live_page)


def test_ui_live_20_stale_terminal_refresh_does_not_override(live_page):
    run = _run("running")
    run["steps"].append(dict(run["steps"][0], status="success", activationSeq=1, retrySeq=0,
                             rawOutput="older-out"))
    live = Live(run)
    live.add(stdout="live\n")
    _open(live_page, live)
    wait_for(lambda: "live" in text(live_page))
    live_page.evaluate("""() => {
        window.__staleResolve = null;
        window.mockFetch = function (url) {
            if (url.indexOf('/api/runs/') === 0) {
                return new Promise(function (resolve) { window.__staleResolve = resolve; });
            }
            return Promise.resolve({error: 'unexpected'});
        };
        refreshOpAfterTerminal();
    }""")
    live_page.wait_for_function("window.__staleResolve !== null")
    live_page.select_option("#opHistorySelect", index=1)
    wait_for(lambda: "older-out" in text(live_page))
    stale = _run("success", {"status": "success", "rawOutput": "stale-final"})
    live_page.evaluate("(r) => window.__staleResolve(r)", stale)
    live_page.wait_for_timeout(400)
    assert "older-out" in text(live_page)
    assert "stale-final" not in text(live_page)


def test_ui_live_21_terminal_refresh_failure_is_visible(live_page):
    live = Live()
    live.add(stdout="live\n")
    _open(live_page, live)
    wait_for(lambda: "live" in text(live_page))
    live_page.evaluate("""() => {
        window.mockFetch = function () { return Promise.reject(new Error('network')); };
        refreshOpAfterTerminal();
    }""")
    wait_for(lambda: "无法刷新执行结果" in text(live_page), timeout=3000)


def test_ui_live_22_400_stops_and_prompts(live_page):
    live = Live()
    live.output_status = 400
    _open(live_page, live)
    wait_for(lambda: "参数错误" in text(live_page), timeout=3000)
    assert "已停止实时刷新" in text(live_page)
    n = len(live.requests)
    live_page.wait_for_timeout(2200)
    assert len(live.requests) == n


def test_ui_live_23_close_during_terminal_refresh_does_not_rewrite_url(live_page):
    live = Live()
    live.add(stdout="live\n")
    _open(live_page, live)
    wait_for(lambda: "live" in text(live_page))
    live_page.evaluate("""() => {
        window.__closeResolve = null;
        window.mockFetch = function (url) {
            if (url.indexOf('/api/runs/') === 0) {
                return new Promise(function (resolve) { window.__closeResolve = resolve; });
            }
            return Promise.resolve({error: 'unexpected'});
        };
        refreshOpAfterTerminal();
    }""")
    live_page.wait_for_function("window.__closeResolve !== null")
    live_page.evaluate("showView('list')")
    url_before = live_page.url
    stale = _run("success", {"status": "success", "rawOutput": "late-final"})
    live_page.evaluate("(r) => window.__closeResolve(r)", stale)
    live_page.wait_for_timeout(400)
    assert live_page.url == url_before
    assert "late-final" not in text(live_page)
