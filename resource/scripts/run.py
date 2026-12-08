#!/usr/bin/env python3
# run.py - python 通用包装 (Executor 自带)  [exec 模式]
# 固定入参: workspace main_file stdout_file stderr_file rc_file
# 本进程工作目录由 Executor 设为 .automation/scripts；执行用户脚本前再 cd 到 workspace
#
# 实时落盘要求：保存原始 stdout fd → os.dup2 结果文件到 fd 1/2 → 行缓冲/直写；
# 用户脚本及其 subprocess 子进程共享 fd，输出在执行期间持续写入。
import os, sys, base64, traceback

workspace, main_file, stdout_file, stderr_file, rc_file = sys.argv[1:6]
os.chdir(workspace)

# --- 先保存包装脚本原始 stdout，协议 OUTPUT_ARGS 只能回写到它 ---
saved_stdout = os.dup(1)


def write_rc(code):
    with open(rc_file, "w", encoding="utf-8") as f:
        f.write(str(code))


# --- 从 stdin 读取入参: 每行 "INPUT_ARGS: key: base64Value" ---
count = int(os.environ.get("W_AI_AUTO_OP_INPUT_COUNT", "0"))
inputs = {}
for _ in range(count):
    line = sys.stdin.readline().strip()
    if not line.startswith("INPUT_ARGS: "):
        continue
    key, b64 = line[len("INPUT_ARGS: "):].split(": ", 1)
    inputs[key] = base64.b64decode(b64).decode("utf-8")

# --- 出参名列表: OUTPUT_COUNT > 0 时再读一行 "OUTPUT_NAMES: name1,name2,..." ---
out_names = []
if int(os.environ.get("W_AI_AUTO_OP_OUTPUT_COUNT", "0")) > 0:
    line = sys.stdin.readline().strip()
    if line.startswith("OUTPUT_NAMES: "):
        out_names = [n.strip() for n in line[len("OUTPUT_NAMES: "):].split(",") if n.strip()]

rc = 0
ns = {"__name__": "__main__", "__file__": main_file}
ns.update(inputs)
try:
    out_flags = os.O_WRONLY | os.O_CREAT | os.O_TRUNC
    err_flags = os.O_WRONLY | os.O_CREAT | os.O_TRUNC
    if hasattr(os, "O_BINARY"):
        # Windows 文本模式会对换行做二次转换（\n → \r\r\n），结果文件必须按字节原样落盘。
        out_flags |= os.O_BINARY
        err_flags |= os.O_BINARY
    out_fd = os.open(stdout_file, out_flags, 0o666)
    err_fd = os.open(stderr_file, err_flags, 0o666)
    try:
        # 用户脚本/子进程全部继承 fd 1/2；执行期间每行直接落盘。
        os.dup2(out_fd, 1)
        os.dup2(err_fd, 2)
    finally:
        os.close(out_fd)
        os.close(err_fd)
    try:
        sys.stdout.reconfigure(line_buffering=True, write_through=True)
        sys.stderr.reconfigure(line_buffering=True, write_through=True)
    except Exception:
        pass

    ns = {"__name__": "__main__", "__file__": main_file}
    ns.update(inputs)
    try:
        with open(main_file, encoding="utf-8") as f:
            src = f.read()
        exec(compile(src, main_file, "exec"), ns)
    except SystemExit as e:
        rc = e.code if isinstance(e.code, int) else 0
    except BaseException:
        rc = 1
        traceback.print_exc(file=sys.stderr)
    finally:
        try:
            sys.stdout.flush()
            sys.stderr.flush()
        except Exception:
            pass
except BaseException:
    rc = 1
    try:
        with open(stderr_file, "a", encoding="utf-8") as se:
            traceback.print_exc(file=se)
    except Exception:
        pass
finally:
    # 恢复原始 stdout，协议行不得进入 stdout_file
    try:
        sys.stdout.flush()
        sys.stderr.flush()
    except Exception:
        pass
    os.dup2(saved_stdout, 1)
    os.close(saved_stdout)
    sys.stdout = os.fdopen(1, "w", encoding="utf-8", buffering=1, closefd=False)

# --- 出参从同一命名空间读 (用户设的同名变量), 每出参一行回传到原始 stdout ---
if rc == 0:
    for name in out_names:
        b64 = base64.b64encode(str(ns.get(name, "")).encode("utf-8")).decode()
        print(f"OUTPUT_ARGS: {name}: {b64}", file=sys.stdout)

write_rc(rc)
