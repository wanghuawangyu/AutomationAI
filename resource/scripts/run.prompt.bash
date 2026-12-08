#!/bin/bash
# run.prompt.bash (Linux) — prompt 包装 (Executor 自带)
# 固定入参: workspace main_file stdout_file stderr_file rc_file
# 职责: 主进程按协议把 INPUT_ARGS / OUTPUT_NAMES 写入本脚本 stdin, 本脚本不读取不使用;
#       入参/出参信息已由主线程组装进 final prompt 的 meta 指令;
#       main_file 即 final prompt(用户模板+meta指令, 含出参描述)，按 inputMode 交付 CLI →
#       把 CLI 的 stdout/stderr 重定向到 stdout_file/stderr_file → 写 rc_file。
#       ★ 脚本只负责执行命令，不做任何出参解析；出参由 Executor 主函数在脚本退出后统一解析。
workspace="$1"; main_file="$2"; stdout_file="$3"; stderr_file="$4"; rc_file="$5"
# 执行开始即 truncate；CLI 继承 fd 后持续写入，包装层不缓存
: > "$stdout_file"
: > "$stderr_file"
cd "$workspace" || { echo 2 > "$rc_file"; exit 2; }

prompt="$(cat "$main_file")"
tpl="${W_AI_AUTO_OP_ARGS_TEMPLATE:-}"
mode="${W_AI_AUTO_OP_INPUT_MODE:-arg}"

case "$mode" in
  stdin)
    # prompt 走标准输入；模板只含固定参数
    eval "set -- $tpl"
    "$W_AI_AUTO_OP_COMMAND" "$@" <"$main_file" >"$stdout_file" 2>"$stderr_file"
    ;;
  file)
    # {{prompt-file}} → main_file 路径；模板无占位符则追加路径
    qmain="$(printf '%q' "$main_file")"
    if [[ "$tpl" == *"{{prompt-file}}"* ]]; then
      args="${tpl//\{\{prompt-file\}\}/$qmain}"
    else
      args="$tpl $qmain"
    fi
    eval "set -- $args"
    "$W_AI_AUTO_OP_COMMAND" "$@" >"$stdout_file" 2>"$stderr_file"
    ;;
  *)
    # arg: {{prompt}} → final prompt 文本（按 shell 规则转义后作为参数）；无占位符则追加文本
    qprompt="$(printf '%q' "$prompt")"
    if [[ "$tpl" == *"{{prompt}}"* ]]; then
      args="${tpl//\{\{prompt\}\}/$qprompt}"
    else
      args="$tpl $qprompt"
    fi
    eval "set -- $args"
    "$W_AI_AUTO_OP_COMMAND" "$@" >"$stdout_file" 2>"$stderr_file"
    ;;
esac
rc=$?
echo "$rc" > "$rc_file"

# run.xxx 自身退出码仅表示流程是否正常跑完 — 正常跑完即 0；CLI 成败由主进程读 rc_file 判定
exit 0
