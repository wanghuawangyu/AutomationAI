# run.prompt.ps1 (Windows) — prompt 包装 (Executor 自带)
# 固定入参: workspace main_file stdout_file stderr_file rc_file
# 职责: 主进程按协议把 INPUT_ARGS / OUTPUT_NAMES 写入本脚本 stdin, 本脚本不读取不使用;
#       入参/出参信息已由主线程组装进 final prompt 的 meta 指令;
#       main_file 即 final prompt(用户模板+meta指令, 含出参描述)，按 inputMode 交付 CLI →
#       把 CLI 的 stdout/stderr 原样流式写入 stdout_file/stderr_file → 写 rc_file。
#       ★ 脚本只负责执行命令，不做任何出参解析；出参由 Executor 主函数在脚本退出后统一解析。
$workspace, $main_file, $stdout_file, $stderr_file, $rc_file = $args
$utf8 = [Text.UTF8Encoding]::new($false)
[IO.File]::WriteAllText($stdout_file, '', $utf8)
[IO.File]::WriteAllText($stderr_file, '', $utf8)
if (-not (Test-Path -LiteralPath $workspace -PathType Container)) {
  $msg = "ERR: workspace not found: $workspace"
  [Console]::Error.WriteLine($msg)
  [IO.File]::WriteAllText($stderr_file, $msg + "`r`n", $utf8)
  [IO.File]::WriteAllText($rc_file, '2', $utf8)
  exit 2
}
Set-Location $workspace
$prompt = [IO.File]::ReadAllText($main_file, $utf8)

# --- 参数模板分词：支持 "..." / '...' 与双引号内 \" 转义（参数里可能含空格/引号，不能按空白粗暴切）---
function Split-Args([string]$s) {
  $tokens = @(); $cur = ''; $inQ = [char]0; $has = $false
  $i = 0
  while ($i -lt $s.Length) {
    $ch = $s[$i]
    if ($inQ -eq '"') {
      if ($ch -eq '\' -and ($i + 1) -lt $s.Length -and $s[$i + 1] -eq '"') { $cur += '"'; $i += 2; continue }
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
    $final = $tokens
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
    if (-not $hit) { $final += $prompt }
  }
}

function New-SharedWriter([string]$path) {
  return [IO.FileStream]::new($path, [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::Read, 1, $true)
}

function Pump-Streams($proc, [string]$outPath, [string]$errPath, $writeTask) {
  $outFs = New-SharedWriter $outPath
  $errFs = New-SharedWriter $errPath
  $stdinClosed = $false
  try {
    $outStream = $proc.StandardOutput.BaseStream
    $errStream = $proc.StandardError.BaseStream
    $outBuf = New-Object byte[] 4096
    $errBuf = New-Object byte[] 4096
    $outTask = $outStream.ReadAsync($outBuf, 0, $outBuf.Length)
    $errTask = $errStream.ReadAsync($errBuf, 0, $errBuf.Length)
    $outDone = $false
    $errDone = $false
    while (-not ($outDone -and $errDone)) {
      if ($writeTask -and $writeTask.IsCompleted -and -not $stdinClosed) {
        try { $proc.StandardInput.Close() } catch {}
        $stdinClosed = $true
      }
      $waiting = @()
      if (-not $outDone) { $waiting += $outTask }
      if (-not $errDone) { $waiting += $errTask }
      $idx = [Threading.Tasks.Task]::WaitAny([Threading.Tasks.Task[]]$waiting, 50)
      if ($idx -lt 0) { continue }
      $done = $waiting[$idx]
      if ($done -eq $outTask) {
        $n = $outTask.GetAwaiter().GetResult()
        if ($n -le 0) { $outDone = $true }
        else {
          $outFs.Write($outBuf, 0, $n)
          $outFs.Flush()
          $outTask = $outStream.ReadAsync($outBuf, 0, $outBuf.Length)
        }
      } else {
        $n = $errTask.GetAwaiter().GetResult()
        if ($n -le 0) { $errDone = $true }
        else {
          $errFs.Write($errBuf, 0, $n)
          $errFs.Flush()
          $errTask = $errStream.ReadAsync($errBuf, 0, $errBuf.Length)
        }
      }
    }
  } finally {
    $outFs.Dispose()
    $errFs.Dispose()
  }
}

$argv = ($final | ForEach-Object { Quote-Arg ([string]$_) }) -join ' '
$rc = 127
$p = $null
try {
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = [string]$env:W_AI_AUTO_OP_COMMAND
  $psi.Arguments = $argv
  $psi.WorkingDirectory = (Get-Location).Path
  $psi.UseShellExecute = $false
  $psi.CreateNoWindow = $true
  $psi.RedirectStandardInput = $true
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $p = [Diagnostics.Process]::Start($psi)
  # 先启动 stdin 写入任务，再泵两路输出：避免大 prompt 写入阻塞时无人读输出。
  $writeTask = $null
  if ($mode -eq 'stdin') {
    $bytes = $utf8.GetBytes($prompt)
    if ($bytes.Length -gt 0) {
      $writeTask = $p.StandardInput.BaseStream.WriteAsync($bytes, 0, $bytes.Length)
    }
  }
  Pump-Streams $p $stdout_file $stderr_file $writeTask
  if ($writeTask) {
    try { $writeTask.GetAwaiter().GetResult() } catch {}
  }
  try { $p.StandardInput.Close() } catch {}
  $p.WaitForExit()
  $rc = $p.ExitCode
} catch {
  $msg = "启动 CLI 失败: " + $_.Exception.Message
  try { $fs = New-SharedWriter $stdout_file; $fs.Dispose() } catch {}
  try { [IO.File]::WriteAllText($stderr_file, $msg, $utf8) } catch {}
  $rc = 127
} finally {
  if ($p) { $p.Dispose() }
}

[IO.File]::WriteAllText($rc_file, "$rc", $utf8)

# run.xxx 自身退出码仅表示流程是否正常跑完 — 正常跑完即 0；CLI 成败由主进程读 rc_file 判定
exit 0