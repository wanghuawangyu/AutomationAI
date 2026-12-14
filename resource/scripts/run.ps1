# run.ps1 - powershell 通用包装 (Executor 自带)  [子进程 dot-source 模式]
# 固定入参: workspace main_file stdout_file stderr_file rc_file
# 本进程工作目录由 Executor 设为 .automation/scripts；dot-source 用户脚本前再 cd 到 workspace
#
# 实时落盘：外层用 ProcessStartInfo 启动 inner；两个 ReadAsync 任务交替读取 stdout/stderr，
# 每块立即 Write + Flush 到 FileShare.Read 的结果文件；不做整段收集。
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
$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$OutputEncoding = [Text.UTF8Encoding]::new($false)

# --- 从 stdin 读取入参: 每行 "INPUT_ARGS: key: base64Value" ---
$count = [int]$env:W_AI_AUTO_OP_INPUT_COUNT
$inputNames = @()
for ($i = 0; $i -lt $count; $i++) {
  $line = [Console]::ReadLine()
  if ($line -notlike "INPUT_ARGS: *") { continue }
  $rest = $line.Substring("INPUT_ARGS: ".Length)
  $key, $b64 = $rest -split ": ", 2
  $value = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($b64.Trim()))
  [Environment]::SetEnvironmentVariable($key, $value, 'Process')
  $inputNames += $key
}

# --- 出参名列表: OUTPUT_COUNT > 0 时再读一行 "OUTPUT_NAMES: name1,name2,..." ---
$outNames = @()
if ([int]$env:W_AI_AUTO_OP_OUTPUT_COUNT -gt 0) {
  $line = [Console]::ReadLine()
  if ($line -like "OUTPUT_NAMES: *") {
    $outNames = @($line.Substring("OUTPUT_NAMES: ".Length) -split "," | ForEach-Object { $_.Trim() } | Where-Object { $_ })
  }
}

$protocolPath = Join-Path (Split-Path $stdout_file) "protocol-$($env:W_AI_AUTO_EXECUTION_ID).txt"
$env:W_AI_AUTO_MAIN_FILE     = $main_file
$env:W_AI_AUTO_STDOUT_FILE   = $stdout_file
$env:W_AI_AUTO_STDERR_FILE   = $stderr_file
$env:W_AI_AUTO_PROTOCOL_FILE = $protocolPath
$env:W_AI_AUTO_OP_INPUT_NAMES  = ($inputNames -join ",")
$env:W_AI_AUTO_OP_OUTPUT_NAMES = ($outNames -join ",")

$inner = @'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$OutputEncoding = [Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'Stop'
$inNames = @($env:W_AI_AUTO_OP_INPUT_NAMES -split "," | ForEach-Object { $_.Trim() } | Where-Object { $_ })
foreach ($n in $inNames) { Set-Variable -Name $n -Value ([Environment]::GetEnvironmentVariable($n, 'Process')) }
$outNames = @($env:W_AI_AUTO_OP_OUTPUT_NAMES -split "," | ForEach-Object { $_.Trim() } | Where-Object { $_ })
$main = $env:W_AI_AUTO_MAIN_FILE
$rc = 0
try {
  . $main
} catch {
  [Console]::Error.WriteLine($_.Exception.Message)
  $rc = 1
}
# W11：用户脚本顶层 `exit N` 经 executor 改写为设置该全局变量后 return——读取它覆盖 rc，
# 使 `exit 1` 正确落为非零退出码（dot-source 的 exit 本身不传播进程退出码）
$exitVar = Get-Variable -Name 'W_AI_AUTO_EXIT_CODE' -Scope Global -ErrorAction SilentlyContinue
if ($null -ne $exitVar) { $rc = [int]$exitVar.Value }
$lines = @()
foreach ($n in $outNames) {
  $val = Get-Variable -Name $n -ValueOnly -ErrorAction SilentlyContinue
  if ($null -eq $val) { $val = "" }
  $b64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes([string]$val))
  $lines += "OUTPUT_ARGS: $n`: $b64"
}
[IO.File]::WriteAllLines($env:W_AI_AUTO_PROTOCOL_FILE, $lines, [Text.UTF8Encoding]::new($false))
exit $rc
'@

$innerPath = Join-Path (Split-Path $stdout_file) "inner-$($env:W_AI_AUTO_EXECUTION_ID).ps1"
[IO.File]::WriteAllText($innerPath, $inner, $utf8)
$psExe = if (Test-Path (Join-Path $PSHOME 'powershell.exe')) { Join-Path $PSHOME 'powershell.exe' } else { Join-Path $PSHOME 'pwsh.exe' }

function New-SharedWriter([string]$path) {
  return [IO.FileStream]::new($path, [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::Read, 1, $true)
}

function Pump-Streams($proc, [string]$outPath, [string]$errPath) {
  $outFs = New-SharedWriter $outPath
  $errFs = New-SharedWriter $errPath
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
      $waiting = @()
      if (-not $outDone) { $waiting += $outTask }
      if (-not $errDone) { $waiting += $errTask }
      $idx = [Threading.Tasks.Task]::WaitAny([Threading.Tasks.Task[]]$waiting)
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

$rc = 127
$p = $null
try {
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = $psExe
  $psi.Arguments = '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + $innerPath.Replace('"', '\"') + '"'
  $psi.WorkingDirectory = (Get-Location).Path
  $psi.UseShellExecute = $false
  $psi.CreateNoWindow = $true
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $p = [Diagnostics.Process]::Start($psi)
  Pump-Streams $p $stdout_file $stderr_file
  $p.WaitForExit()
  $rc = $p.ExitCode
} catch {
  $msg = "启动/执行 inner PowerShell 失败: " + $_.Exception.Message
  try { $fs = New-SharedWriter $stdout_file; $fs.Dispose() } catch {}
  try { [IO.File]::WriteAllText($stderr_file, $msg, $utf8) } catch {}
  $rc = 127
} finally {
  if ($p) { $p.Dispose() }
}

# 协议回写到包装脚本原始 stdout（不得进入 stdout_file）
Get-Content -LiteralPath $protocolPath -Raw -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $protocolPath -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $innerPath -Force -ErrorAction SilentlyContinue
[IO.File]::WriteAllText($rc_file, "$rc", $utf8)