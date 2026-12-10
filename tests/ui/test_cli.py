# -*- coding: utf-8 -*-
"""CLI 子命令集成测试：真实启动后端，通过 ai-automation.exe 调用。"""
import json
import os
import re
import subprocess
import threading
import time
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import pytest

try:
    import msvcrt
except ImportError:  # pragma: no cover - 测试面向 Windows
    msvcrt = None

from conftest import PY_PATH, FIXTURES, PROTOTYPE, free_port


def run_cli(exe, run_dir, *args, timeout=60):
    cp = subprocess.run(
        [exe, "-c", run_dir, *args],
        capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout,
    )
    return cp.returncode, cp.stdout, cp.stderr


def import_yaml(cli, tmp_path, name, endpoint, body):
    p = tmp_path / (name + ".yaml")
    p.write_text(body, encoding="utf-8")
    code, out, err = cli(endpoint, "import", str(p))
    assert code == 0, (code, out, err)
    return json.loads(out)


@pytest.fixture()
def cli(server, exe_path):
    def _run(*args, timeout=60):
        return run_cli(exe_path, server.run_dir, *args, timeout=timeout)
    return _run


def test_cli_client_crud_and_index(server, cli, tmp_path):
    c = import_yaml(cli, tmp_path, "client", "client",
                    "name: cli-client\ntype: prompt\ncommand: echo\n")
    code, out, _ = cli("client", "list")
    assert code == 0 and "cli-client" in out
    code, out, _ = cli("client", "get", "1")
    assert code == 0 and json.loads(out)["clientId"] == c["clientId"]
    dest = tmp_path / "out.yaml"
    code, out, _ = cli("client", "export", c["clientId"], "--output", str(dest))
    assert code == 0 and dest.exists() and "cli-client" in dest.read_text(encoding="utf-8")


def test_cli_missing_snapshot_and_bad_index(server, cli):
    code, _, err = cli("client", "get", "1")
    assert code == 2 and "SNAPSHOT_MISSING" in err
    cli("client", "list")
    code, _, err = cli("client", "get", "99")
    assert code == 7 and "超出" in err


def test_cli_export_refuses_overwrite(server, cli, tmp_path):
    c = import_yaml(cli, tmp_path, "c2", "client", "name: c2\ntype: prompt\ncommand: echo\n")
    dest = tmp_path / "c2.yaml"
    dest.write_text("x", encoding="utf-8")
    code, _, err = cli("client", "export", c["clientId"], "--output", str(dest))
    assert code == 8 and "已存在" in err
    code, _, _ = cli("client", "export", c["clientId"], "--output", str(dest), "--force")
    assert code == 0


def test_cli_no_daemon(tmp_path, exe_path):
    empty = tmp_path / "empty"
    empty.mkdir()
    code, _, err = run_cli(exe_path, str(empty), "client", "list")
    assert code == 3 and "DAEMON_NOT_FOUND" in err


def test_cli_single_instance(server, exe_path, tmp_path):
    code, _, err = run_cli(exe_path, server.run_dir, "start", "--port", "7998")
    assert code == 5 and "START_FAILED" in err


def test_cli_op_run_and_runs(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_py", "client",
                "name: cli-py\ntype: python\nbinaryPath: %s\n" % PY_PATH)
    import_yaml(cli, tmp_path, "op", "op",
                "name: cli-op\ntype: python\ncontent: print('cli-ok')\ntimeoutSeconds: 30\n")
    cli("client", "list")
    cli("op", "list")
    code, out, err = cli("op", "run", "1", "--client", "cli-py", "--workspace", "default", "--wait")
    assert code == 0, (code, out, err)
    run = json.loads(out)
    assert run["status"] == "success" and "cli-ok" in (run["result"]["rawOutput"] or "")
    code, out, _ = cli("runs", "list")
    assert code == 0 and run["runId"] in out
    code, out, _ = cli("runs", "get", "1")
    assert code == 0 and json.loads(out)["runId"] == run["runId"]


def test_cli_runs_rerun_failed(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_py2", "client",
                "name: cli-py2\ntype: python\nbinaryPath: %s\n" % PY_PATH)
    import_yaml(cli, tmp_path, "op2", "op",
                "name: cli-fail\ntype: python\ncontent: raise SystemExit(2)\ntimeoutSeconds: 30\n")
    cli("client", "list")
    cli("op", "list")
    code, out, _ = cli("op", "run", "1", "--client", "cli-py2", "--workspace", "default", "--wait")
    assert code == 4, (code, out)
    cli("runs", "list")
    code, out, err = cli("runs", "rerun", "1")
    assert code == 0, (code, out, err)
    assert json.loads(out)["runId"]
    code, out, err = cli("runs", "rerun", "1", "--wait")
    assert code == 4 and json.loads(out)["status"] == "failed", (code, out, err)
    code, out, err = cli("runs", "list", "--all", "--format", "json")
    assert code == 0 and json.loads(out)["total"] >= 2, (code, out, err)


def test_cli_runs_terminate(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_py3", "client",
                "name: cli-py3\ntype: python\nbinaryPath: %s\n" % PY_PATH)
    import_yaml(cli, tmp_path, "op3", "op",
                "name: cli-sleep\ntype: python\ncontent: import time; time.sleep(30)\ntimeoutSeconds: 60\n")
    cli("client", "list")
    cli("op", "list")
    code, out, _ = cli("op", "run", "1", "--client", "cli-py3", "--workspace", "default")
    assert code == 0
    run_id = json.loads(out)["runId"]
    time.sleep(0.5)
    code, _, err = cli("runs", "terminate", run_id)
    assert code == 2 and "--yes" in err, (code, err)
    code, out, err = cli("runs", "terminate", run_id, "--yes")
    assert code == 8 and "不可终止" in err, (code, out, err)
    code, out, err = cli("runs", "terminate", run_id, "--force")
    assert code == 0, (code, out, err)


def test_cli_list_format_and_page_index(server, cli, tmp_path):
    for i in range(3):
        import_yaml(cli, tmp_path, "c%d" % i, "client",
                    "name: c%d\ntype: prompt\ncommand: echo\n" % i)
    code, out, err = cli("client", "list", "--format", "json")
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert body["total"] == 3 and len(body["items"]) == 3
    assert [x["index"] for x in body["items"]] == [1, 2, 3]
    code, out, err = cli("client", "list", "--format", "json", "--page-size", "2", "--page", "2")
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert body["total"] == 3
    assert len(body["items"]) == 1 and body["items"][0]["index"] == 3


def test_cli_runs_export(server, cli, tmp_path):
    dest = tmp_path / "runs.xlsx"
    code, out, err = cli("runs", "export", "--output", str(dest))
    assert code == 0, (code, out, err)
    assert dest.exists() and dest.stat().st_size > 0


def test_cli_rejects_relative_export(server, cli):
    code, _, err = cli("runs", "export", "--output", "relative.xlsx")
    assert code == 2 and "完整路径" in err


def test_cli_rejects_relative_import(server, cli, tmp_path):
    p = tmp_path / "c.yaml"
    p.write_text("name: rel\ntype: prompt\ncommand: echo\n", encoding="utf-8")
    code, _, err = cli("client", "import", "c.yaml")
    assert code == 2 and "完整路径" in err


def test_cli_help_hides_old_run(server, cli):
    code, out, err = cli("--help")
    assert code == 0, (code, out, err)
    for name in ("client", "op", "workflow", "job", "runs", "install-service"):
        assert name in out
    assert "\n  run " not in out


def test_cli_snapshot_filter_keeps_global_index(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "prod_a", "client",
                "name: prod-a\ntype: prompt\ncommand: echo\n")
    import_yaml(cli, tmp_path, "prod_b", "client",
                "name: prod-b\ntype: prompt\ncommand: echo\n")
    import_yaml(cli, tmp_path, "other", "client",
                "name: other\ntype: prompt\ncommand: echo\n")
    code, out, err = cli("client", "list", "--keyword", "prod")
    assert code == 0, (code, out, err)
    snap_path = os.path.join(server.run_dir, ".cli-temp", "client-list.json")
    with open(snap_path, encoding="utf-8") as f:
        snap = json.load(f)
    assert snap["total"] == 2 and [x["index"] for x in snap["items"]] == [1, 2]
    assert "prod-a" in out and "other" not in out
    second = snap["items"][1]
    code, out, err = cli("client", "get", "2")
    assert code == 0, (code, out, err)
    assert json.loads(out)["clientId"] == second["id"]


def test_cli_runs_node_and_name_rejected(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_node", "client",
                "name: cli-node\ntype: python\nbinaryPath: %s\n" % PY_PATH)
    import_yaml(cli, tmp_path, "op_node", "op",
                "name: cli-node-op\ntype: python\ncontent: print('node-ok')\ntimeoutSeconds: 30\n")
    cli("client", "list")
    cli("op", "list")
    code, out, err = cli("op", "run", "1", "--client", "cli-node", "--workspace", "default", "--wait")
    assert code == 0, (code, out, err)
    run = json.loads(out)
    cli("runs", "list")
    code, out, err = cli("runs", "get", "1")
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert body["runId"] == run["runId"] and body["steps"]
    step_id = body["steps"][0]["stepId"]
    code, out, err = cli("runs", "get", "1", "--node", step_id)
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert body["status"] == "success" and "records" in body
    assert "node-ok" in body["result"]
    assert "source" not in body and "live" not in body
    code, _, _ = cli("runs", "get", "1", "--node", "no-such-node")
    assert code == 7
    code, _, err = cli("runs", "get", "deploy")
    assert code == 2 and "名称" in err


def test_cli_runs_node_live_then_db(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_live", "client",
                "name: cli-live\ntype: python\nbinaryPath: %s\n" % PY_PATH)
    import_yaml(
        cli, tmp_path, "op_live", "op",
        "name: cli-live-op\ntype: python\n"
        "content: \"import time\\nprint('live-start', flush=True)\\ntime.sleep(5)\\n"
        "print('live-end', flush=True)\\n\"\n"
        "timeoutSeconds: 30\n",
    )
    cli("client", "list")
    cli("op", "list")
    code, out, err = cli("op", "run", "1", "--client", "cli-live", "--workspace", "default")
    assert code == 0, (code, out, err)
    run_id = json.loads(out)["runId"]

    step_id = None
    for _ in range(30):
        code, out, err = cli("runs", "get", run_id)
        assert code == 0, (code, out, err)
        steps = json.loads(out).get("steps") or []
        if steps:
            step_id = steps[0]["stepId"]
            break
        time.sleep(0.1)
    assert step_id

    live = None
    for _ in range(30):
        code, out, err = cli("runs", "get", run_id, "--node", step_id)
        assert code == 0, (code, out, err)
        body = json.loads(out)
        if body.get("status") in ("waiting", "running") and "live-start" in body.get("result", ""):
            live = body
            break
        time.sleep(0.1)
    assert live is not None, "运行中未返回实时输出"
    assert live["records"] == []
    assert live["status"] in ("waiting", "running")
    assert "source" not in live and "live" not in live

    final = None
    for _ in range(100):
        code, out, err = cli("runs", "get", run_id)
        assert code == 0, (code, out, err)
        body = json.loads(out)
        if body["status"] in ("success", "failed", "timeout", "cancelled"):
            final = body
            break
        time.sleep(0.1)
    assert final and final["status"] == "success"

    code, out, err = cli("runs", "get", run_id, "--node", step_id)
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert body["status"] == "success" and body["records"]
    raw = body["records"][0].get("rawOutput") or ""
    assert "live-start" in raw and "live-end" in raw
    assert raw == body["result"]
    assert "source" not in body and "live" not in body


def test_cli_workflow_run_and_job_control(server, cli, tmp_path):
    code, out, err = cli("workflow", "import", os.path.join(FIXTURES, "tc_w3", "tc_w3_01.zip"))
    assert code == 0, (code, out, err)
    cli("workflow", "list")
    code, out, err = cli("workflow", "run", "1", "--inputs", "{}", "--workspace", "default", "--wait")
    assert code == 0, (code, out, err)
    assert json.loads(out)["status"] == "success", out

    code, out, err = cli("job", "import", os.path.join(FIXTURES, "tc_j3", "tc_j3_schedule.zip"))
    assert code == 0, (code, out, err)
    cli("job", "list")
    code, out, err = cli("job", "disable", "1")
    assert code == 0 and json.loads(out)["enabled"] is False, (code, out, err)
    code, out, err = cli("job", "enable", "1")
    assert code == 0 and json.loads(out)["enabled"] is True, (code, out, err)
    code, out, err = cli("job", "run", "1")
    assert code == 0 and json.loads(out)["runId"], (code, out, err)


def test_cli_workflow_job_zip_roundtrip(server, cli, tmp_path):
    code, out, err = cli("workflow", "import", os.path.join(FIXTURES, "tc_w3", "tc_w3_01.zip"))
    assert code == 0, (code, out, err)
    code, out, err = cli("workflow", "list", "--format", "json")
    assert code == 0 and json.loads(out)["total"] >= 1, (code, out, err)
    wf_out = tmp_path / "workflow.zip"
    code, out, err = cli("workflow", "export", "1", "--output", str(wf_out))
    assert code == 0 and zipfile.is_zipfile(wf_out), (code, out, err)
    code, _, err = cli("workflow", "export", "1", "--output", str(wf_out))
    assert code == 8 and "已存在" in err, (code, err)
    code, out, err = cli("workflow", "export", "1", "--output", str(wf_out), "--force")
    assert code == 0 and zipfile.is_zipfile(wf_out), (code, out, err)

    code, out, err = cli("job", "import", os.path.join(FIXTURES, "tc_j3", "tc_j3_schedule.zip"))
    assert code == 0, (code, out, err)
    code, out, err = cli("job", "list", "--format", "json")
    assert code == 0 and json.loads(out)["total"] >= 1, (code, out, err)
    job_out = tmp_path / "job.zip"
    code, out, err = cli("job", "export", "1", "--output", str(job_out))
    assert code == 0 and zipfile.is_zipfile(job_out), (code, out, err)
    code, _, err = cli("job", "export", "1", "--output", str(job_out))
    assert code == 8 and "已存在" in err, (code, err)
    code, out, err = cli("job", "export", "1", "--output", str(job_out), "--force")
    assert code == 0 and zipfile.is_zipfile(job_out), (code, out, err)


def test_cli_runs_unknown_hex_id_returns_7(server, cli):
    code, _, err = cli("runs", "get", "f" * 32)
    assert code == 7, (code, err)


def test_cli_runs_filter_and_daemon_status(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_f", "client",
                "name: cli-filter\ntype: python\nbinaryPath: %s\n" % PY_PATH)
    import_yaml(cli, tmp_path, "op_f", "op",
                "name: cli-filter-op\ntype: python\ncontent: print('filter')\ntimeoutSeconds: 30\n")
    cli("client", "list")
    cli("op", "list")
    code, out, err = cli("op", "run", "1", "--client", "cli-filter", "--workspace", "default", "--wait")
    assert code == 0, (code, out, err)
    code, _, err = cli("runs", "list", "--status", "nope")
    assert code == 2
    code, out, err = cli("runs", "list", "--status", "success", "--format", "json")
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert body["total"] == 1 and body["items"][0]["status"] == "success"
    daemon_path = os.path.join(server.run_dir, "daemon.json")
    with open(daemon_path, encoding="utf-8") as f:
        daemon = json.load(f)
    assert daemon["pid"] and daemon["port"] and daemon["host"]
    code, out, err = cli("status")
    assert code == 0, (code, out, err)
    assert json.loads(out)["status"] == "running"


def test_cli_help_tree_version_and_legacy_run(server, cli):
    code, out, err = cli("--help")
    assert code == 0, (code, out, err)
    for name in ("start", "status", "version", "install-service", "uninstall-service",
                 "service", "client", "op", "workflow", "job", "runs"):
        assert name in out, name
    assert "\n  run " not in out
    for group, subs in (("client", ("list", "get", "import", "export")),
                        ("op", ("list", "get", "run", "import", "export")),
                        ("workflow", ("list", "get", "run", "import", "export")),
                        ("job", ("list", "get", "run", "enable", "disable", "import", "export")),
                        ("runs", ("list", "get", "rerun", "terminate", "export"))):
        code, out, err = cli(group, "--help")
        assert code == 0, (group, out, err)
        for sub in subs:
            assert sub in out, (group, sub, out)
    code, out, err = cli("version")
    assert code == 0 and out.strip(), (code, out, err)
    code, _, err = cli("run")
    assert code == 2 and "已移除" in err, (code, err)


def test_cli_op_export_overwrite(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_op_export", "client",
                "name: cli-op-export-client\ntype: prompt\ncommand: echo\n")
    import_yaml(cli, tmp_path, "op_export", "op",
                "name: cli-op-export\ntype: python\ncontent: print('x')\ntimeoutSeconds: 30\n")
    cli("op", "list")
    dest = tmp_path / "op.yaml"
    code, out, err = cli("op", "export", "1", "--output", str(dest))
    assert code == 0 and "cli-op-export" in dest.read_text(encoding="utf-8"), (code, out, err)
    code, _, err = cli("op", "export", "1", "--output", str(dest))
    assert code == 8 and "已存在" in err, (code, err)
    code, out, err = cli("op", "export", "1", "--output", str(dest), "--force")
    assert code == 0, (code, out, err)


def test_cli_snapshot_corruption_and_base_mismatch(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_snap", "client",
                "name: cli-snap\ntype: prompt\ncommand: echo\n")
    cli("client", "list")
    snap = os.path.join(server.run_dir, ".cli-temp", "client-list.json")
    with open(snap, "w", encoding="utf-8") as f:
        f.write("{bad")
    code, _, err = cli("client", "get", "1")
    assert code == 1 and "快照损坏" in err, (code, err)
    cli("client", "list")
    with open(snap, encoding="utf-8") as f:
        body = json.load(f)
    body["baseUrl"] = "http://127.0.0.1:7878"
    with open(snap, "w", encoding="utf-8") as f:
        json.dump(body, f)
    code, _, err = cli("client", "get", "1", "--base-url", "http://127.0.0.1:17878")
    assert code == 8 and "7878" in err and "17878" in err, (code, err)


def test_cli_snapshot_atomic_and_yaml(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_atomic", "client",
                "name: cli-atomic\ntype: prompt\ncommand: echo\n")
    cli("client", "list")
    temp_dir = os.path.join(server.run_dir, ".cli-temp")
    assert not [n for n in os.listdir(temp_dir) if ".tmp." in n], os.listdir(temp_dir)
    code, out, err = cli("client", "get", "1", "--format", "yaml")
    assert code == 0 and "name: cli-atomic" in out, (code, out, err)


def test_cli_numeric_name_uses_index(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_num", "client",
                "name: '123'\ntype: prompt\ncommand: echo\n")
    cli("client", "list")
    code, out, err = cli("client", "get", "1")
    assert code == 0 and json.loads(out)["name"] == "123", (code, out, err)
    code, _, err = cli("client", "get", "123")
    assert code == 7 and "超出" in err, (code, err)


def test_cli_list_table_headers(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_h", "client",
                "name: cli-header\ntype: python\nbinaryPath: %s\n" % PY_PATH)
    import_yaml(cli, tmp_path, "op_h", "op",
                "name: cli-header-op\ntype: python\ncontent: print('h')\ntimeoutSeconds: 30\n")
    code, out, err = cli("workflow", "import", os.path.join(FIXTURES, "tc_w3", "tc_w3_01.zip"))
    assert code == 0, (code, out, err)
    code, out, err = cli("job", "import", os.path.join(FIXTURES, "tc_j3", "tc_j3_schedule.zip"))
    assert code == 0, (code, out, err)
    cli("client", "list")
    cli("op", "list")
    cli("op", "run", "1", "--client", "cli-header", "--workspace", "default", "--wait")
    expected = {
        "client": ("序号", "名称", "类型", "描述"),
        "op": ("序号", "名称", "版本", "类型", "描述"),
        "workflow": ("序号", "名称", "版本", "节点数", "需更新", "描述"),
        "job": ("序号", "名称", "版本", "类型", "启用", "目标", "描述"),
        "runs": ("序号", "RunID", "名称", "目标类型", "状态", "触发方式", "开始时间", "耗时"),
    }
    for cmd, headers in expected.items():
        code, out, err = cli(cmd, "list")
        assert code == 0, (cmd, code, out, err)
        for h in headers:
            assert h in out, (cmd, h, out)


def test_cli_runs_table_time_and_duration(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_table", "client",
                "name: cli-table\ntype: python\nbinaryPath: %s\n" % PY_PATH)
    import_yaml(cli, tmp_path, "op_table", "op",
                "name: cli-table-op\ntype: python\ncontent: print('table')\ntimeoutSeconds: 30\n")
    cli("client", "list")
    cli("op", "list")
    code, out, err = cli("op", "run", "1", "--client", "cli-table",
                         "--workspace", "default", "--wait")
    assert code == 0, (code, out, err)
    code, out, err = cli("runs", "list")
    assert code == 0, (code, out, err)
    assert re.search(r"\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}", out), out
    assert re.search(r"(\d+ms|\d+\.\ds|\d+m\d+s)", out), out


def test_cli_runs_all_filters(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_all", "client",
                "name: cli-all-filter\ntype: python\nbinaryPath: %s\n" % PY_PATH)
    import_yaml(cli, tmp_path, "op_all", "op",
                "name: cli-all-filter-op\ntype: python\ncontent: print('all')\ntimeoutSeconds: 30\n")
    cli("client", "list")
    cli("op", "list")
    code, out, err = cli("op", "run", "1", "--client", "cli-all-filter",
                         "--workspace", "default", "--wait")
    assert code == 0, (code, out, err)
    code, out, err = cli("runs", "list", "--status", "success", "--triggered-by", "single_op",
                         "--target-kind", "op", "--job-kind", "virtual", "--time-range", "last_24h",
                         "--workspace", "default", "--version", "1", "--keyword", "cli-all-filter",
                         "--format", "json")
    assert code == 0, (code, out, err)
    code, out, err = cli("runs", "list", "--status", "success", "--triggered-by", "single_op",
                         "--target-kind", "op", "--job-kind", "virtual", "--time-range", "last_24h",
                         "--workspace", "default", "--keyword", "cli-all-filter",
                         "--format", "json")
    assert code == 0, (code, out, err)
    body = json.loads(out)
    assert body["items"] and all(x["status"] == "success" for x in body["items"]), body


def test_cli_runs_immediate_and_yes_bypass(server, cli, tmp_path):
    import_yaml(cli, tmp_path, "client_imm", "client",
                "name: cli-imm\ntype: python\nbinaryPath: %s\n" % PY_PATH)
    import_yaml(cli, tmp_path, "op_imm", "op",
                "name: cli-imm-op\ntype: python\ncontent: print('imm')\ntimeoutSeconds: 30\n")
    cli("client", "list")
    cli("op", "list")
    code, out, err = cli("op", "run", "1", "--client", "cli-imm", "--workspace", "default")
    assert code == 0 and json.loads(out)["runId"], (code, out, err)
    run_id = json.loads(out)["runId"]
    deadline = time.time() + 10
    while time.time() < deadline:
        code, out, _ = cli("runs", "get", run_id)
        if code == 0 and json.loads(out)["status"] in ("success", "failed", "cancelled", "timeout"):
            break
        time.sleep(0.2)
    else:
        raise AssertionError("run did not finish")
    code, _, err = cli("runs", "terminate", run_id, "--yes")
    assert code == 8 and "输入 YES" not in err, (code, err)


def test_cli_http_5xx_and_400_codes(tmp_path, exe_path):
    class Handler(BaseHTTPRequestHandler):
        status = 500

        def do_GET(self):
            self.send_response(Handler.status)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"error":{"code":"MOCK","message":"mock failure"}}')

        def log_message(self, *args):
            pass

    srv = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    th = threading.Thread(target=srv.serve_forever, daemon=True)
    th.start()
    base = "http://127.0.0.1:%d" % srv.server_address[1]
    (tmp_path / "run500").mkdir()
    (tmp_path / "run400").mkdir()
    try:
        code, _, _ = run_cli(exe_path, str(tmp_path / "run500"), "client", "list", "--base-url", base)
        assert code == 1, code
        Handler.status = 400
        code, _, err = run_cli(exe_path, str(tmp_path / "run400"), "client", "list", "--base-url", base)
        assert code == 8, code
        assert "MOCK" in err and "mock failure" in err, err
    finally:
        srv.shutdown()
        srv.server_close()


def test_cli_lock_timeout_5s(server, cli):
    if msvcrt is None:
        pytest.skip("Windows only")
    lock_path = os.path.join(server.run_dir, ".cli-temp", "runs-list.lock")
    os.makedirs(os.path.dirname(lock_path), exist_ok=True)
    with open(lock_path, "a+b") as f:
        f.write(b"\0")
        f.flush()
        f.seek(0)
        msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
        try:
            started = time.time()
            code, _, err = cli("runs", "list", timeout=15)
            elapsed = time.time() - started
            assert code == 8 and "锁超时" in err and elapsed >= 4.5, (code, elapsed, err)
        finally:
            f.seek(0)
            msvcrt.locking(f.fileno(), msvcrt.LK_UNLCK, 1)


