#!/bin/bash
# run.bash — bash 通用包装 (Executor 自带)  [子 shell source 模式]
# 固定入参: workspace main_file stdout_file stderr_file rc_file
# 本进程工作目录由 Executor 设为 .automation/scripts；执行用户脚本前再 cd 到 workspace
workspace="$1"; main_file="$2"; stdout_file="$3"; stderr_file="$4"; rc_file="$5"
# 执行开始即 truncate；子进程继承 fd 后持续写入，包装层不缓存
: > "$stdout_file"
: > "$stderr_file"
cd "$workspace" || { echo "ERR: workspace not found: $workspace" >&2; echo 2 > "$rc_file"; exit 2; }

# --- 从 stdin 读取入参 (协议见 5.2/5.3): 每行 "INPUT_ARGS: key: base64Value" ---
count="${W_AI_AUTO_OP_INPUT_COUNT:-0}"
i=0
while [ "$i" -lt "$count" ]; do
  IFS= read -r line
  case "$line" in
    INPUT_ARGS:\ *) ;;
    *) continue ;;
  esac
  kv="${line#INPUT_ARGS: }"
  key="${kv%%: *}"
  b64="${kv#*: }"
  val="$(printf '%s' "$b64" | base64 -d)"
  export "${key}=${val}"
  i=$((i+1))
done

# --- 出参名列表: OUTPUT_COUNT > 0 时再读一行 "OUTPUT_NAMES: name1,name2,..." ---
out_names=""
if [ "${W_AI_AUTO_OP_OUTPUT_COUNT:-0}" -gt 0 ]; then
  IFS= read -r out_line
  out_names="${out_line#OUTPUT_NAMES: }"
fi

# --- 子 shell source: exit 只退子 shell; 出参协议在 EXIT trap 内实现 ---
(
  IFS=',' read -ra _names <<< "$out_names"
  trap '
    for n in "${_names[@]}"; do
      n="${n//[[:space:]]/}"
      [ -n "$n" ] || continue
      b64="$(printf "%s" "${!n}" | base64)"
      echo "OUTPUT_ARGS: ${n}: ${b64}"
    done
  ' EXIT
  source "$main_file" >"$stdout_file" 2>"$stderr_file"
)
rc=$?
echo "$rc" > "$rc_file"

# run.xxx 自身退出码仅表示"调用流程是否正常跑完"：正常跑完即 0
exit 0
