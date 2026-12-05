# run.prompt.ps1 (Windows) — prompt 包装 (Executor 自带)
# 固定入参: workspace main_file stdout_file stderr_file rc_file
# 职责: 主进程按协议把 INPUT_ARGS / OUTPUT_NAMES 写入本脚本 stdin, 本脚本不读取不使用;
#       入参/出参信息已由主线程组装进 final prompt 的 meta 指令;
#       main_file 即 final prompt(用户模板+meta指令, 含出参描述)，按 inputMode 交付 CLI →
#       把 CLI 的 stdout/stderr 原样写入 stdout_file/stderr_file → 写 rc_file。
#       ★ 脚本只负责执行命令，不做任何出参解析；出参由 Executor 主函数在脚本退出后统一解析。
$workspace, $main_file, $stdout_file, $stderr_file, $rc_file = $args
Set-Location $workspace

$utf8 = [Text.UTF8Encoding]::new($false)
$prompt = [IO.File]::ReadAllText($main_file, $utf8)

# --- 参数模板分词：支持 "..." / '...' 与双引号内 \" 转义（参数里可能含空格/引号，不能按空白粗暴切）---
function Split-Args([string]$s) {
  $tokens = @(); $cur = ''; $inQ = [char]0; $has = $false
  $i = 0
  while ($i -lt $s.Length) {
    $ch = $s[$i]
    if ($inQ -eq '"') {
      if ($ch -eq '\' -and ($i + 1) -lt $s.Length) { $cur += $s[$i + 1]; $i += 2; continue }
      if ($ch -eq '"') { $inQ = [char]0; $i++; continue }
      $cur += $ch; $i++; continue
    }
    if ($inQ -eq "'") {
      if ($ch -eq "'") { $inQ = [char]0; $i++; continue }
      $cur += $ch; $i++; continue
    }
    if ($ch -eq '"' -or $ch -eq "'") { $inQ = $ch; $has = $true; $i++; continue }
    if ([char]::IsWhiteSpace($ch)) {
      if ($has -or $cur.Length -gt 0) { $tokens += $cur; $cur = ''; $has = $false }
      $i++; continue
    }
    $cur += $ch; $i++
  }
  if ($has -or $cur.Length -gt 0) { $tokens += $cur }
  return ,$tokens
}

# --- Windows 命令行参数引用（CommandLineToArgvW 规则）---
function Quote-Arg([string]$a) {
  if ($a.Length -eq 0) { return '""' }
  if ($a -notmatch '[\s"]') { return $a }
  $b = [regex]::Replace($a, '(\\*)"', '$1$1\"')
  $b = [regex]::Replace($b, '(\\+)$', '$1$1')
  return '"' + $b + '"'
}

$mode = $env:W_AI_AUTO_OP_INPUT_MODE
if ([string]::IsNullOrEmpty($mode)) { $mode = 'arg' }
$tpl  = [string]$env:W_AI_AUTO_OP_ARGS_TEMPLATE
$tokens = Split-Args $tpl

# --- 占位符替换（arg={{prompt}} 文本 / file={{prompt-file}} 路径 / stdin=无占位符）---
$final = @()
switch ($mode) {
  'stdin' {
    $final = $tokens          # stdin 模式 prompt 走标准输入，模板只含固定参数
  }
  'file' {
    $hit = $false
    foreach ($t in $tokens) {
      if ($t.Contains('{{prompt-file}}')) { $final += ($t.Replace('{{prompt-file}}', $main_file)); $hit = $true }
      else { $final += $t }
    }
    if (-not $hit) { $final += $main_file }
  }
  default {
    $hit = $false
    foreach ($t in $tokens) {
      if ($t.Contains('{{prompt}}')) { $final += ($t.Replace('{{prompt}}', $prompt)); $hit = $true }
      else { $final += $t }
    }
    if (-not $hit) { $final += $prompt }   # 模板未含占位符：prompt 文本追加到末尾
  }
}

$argv = ($final | ForEach-Object { Quote-Arg ([string]$_) }) -join ' '
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = [string]$env:W_AI_AUTO_OP_COMMAND
$psi.Arguments = $argv
$psi.WorkingDirectory = (Get-Location).Path
$psi.UseShellExecute = $false
$psi.CreateNoWindow = $true
$psi.RedirectStandardInput = $true
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.StandardOutputEncoding = $utf8
$psi.StandardErrorEncoding = $utf8

$rc = 127
try {
  $p = [Diagnostics.Process]::Start($psi)
  $outTask = $p.StandardOutput.ReadToEndAsync()
  $errTask = $p.StandardError.ReadToEndAsync()
  if ($mode -eq 'stdin') {
    $bytes = $utf8.GetBytes($prompt)
    $p.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length)
  }
  $p.StandardInput.Close()
  $p.WaitForExit()
  [IO.File]::WriteAllText($stdout_file, $outTask.Result, $utf8)
  [IO.File]::WriteAllText($stderr_file, $errTask.Result, $utf8)
  $rc = $p.ExitCode
} catch {
  [IO.File]::WriteAllText($stdout_file, '', $utf8)
  [IO.File]::WriteAllText($stderr_file, ("启动 CLI 失败: " + $_.Exception.Message), $utf8)
}

[IO.File]::WriteAllText($rc_file, "$rc", $utf8)

# run.xxx 自身退出码仅表示流程是否正常跑完 — 正常跑完即 0；CLI 成败由主进程读 rc_file 判定
exit 0
