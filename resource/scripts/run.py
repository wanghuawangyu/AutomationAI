#!/usr/bin/env python3
# run.py — python 通用包装 (Executor 自带)  [exec 模式]
# 固定入参: workspace main_file stdout_file stderr_file rc_file
# 本进程工作目录由 Executor 设为 .automation/scripts；执行用户脚本前再 cd 到 workspace
import os, sys, base64, contextlib, traceback
workspace, main_file, stdout_file, stderr_file, rc_file = sys.argv[1:6]
os.chdir(workspace)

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

# --- exec 执行用户脚本: 入参注入 locals（同名变量可直接用）, 出参从 locals 读 ---
# exec 前把 sys.stdout/sys.stderr 重定向到 stdout_file/stderr_file, 用户 print 进 rawOutput
g = {"__name__": "__main__", "__file__": main_file}
l = dict(inputs)
rc = 0
real_stdout = sys.stdout
with open(stdout_file, "w", encoding="utf-8") as so, \
     open(stderr_file, "w", encoding="utf-8") as se:
    with contextlib.redirect_stdout(so), contextlib.redirect_stderr(se):
        try:
            with open(main_file, encoding="utf-8") as f:
                src = f.read()
            exec(compile(src, main_file, "exec"), g, l)
        except SystemExit as e:
            rc = e.code if isinstance(e.code, int) else 0
        except BaseException:
            rc = 1
            traceback.print_exc(file=se)

# --- 出参从 locals 读 (用户设的同名变量), 每出参一行回传到真实 stdout ---
if rc == 0:
    for name in out_names:
        b64 = base64.b64encode(str(l.get(name, "")).encode("utf-8")).decode()
        print(f"OUTPUT_ARGS: {name}: {b64}", file=real_stdout)

# run.py 自身正常跑完进程退出码为 0; 用户脚本 rc 已写 rc_file
with open(rc_file, "w") as f:
    f.write(str(rc))
