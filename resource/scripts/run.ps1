# run.ps1 — powershell 通用包装 (Executor 自带)  [子进程 dot-source 模式]
# 固定入参: workspace main_file stdout_file stderr_file rc_file
# 本进程工作目录由 Executor 设为 .automation/scripts；dot-source 用户脚本前再 cd 到 workspace
$workspace, $main_file, $stdout_file, $stderr_file, $rc_file = $args
Set-Location $workspace
$ErrorActionPreference = 'Continue'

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

# --- 子进程 dot-source 隔离: 用户 exit 只终止子进程, run.ps1 不死 ---
$env:W_AI_AUTO_MAIN_FILE     = $main_file
$env:W_AI_AUTO_STDOUT_FILE   = $stdout_file
$env:W_AI_AUTO_STDERR_FILE   = $stderr_file
$env:W_AI_AUTO_OP_INPUT_NAMES  = ($inputNames -join ",")
$env:W_AI_AUTO_OP_OUTPUT_NAMES = ($outNames -join ",")

$inner = @'
$ErrorActionPreference = 'Stop'
$inNames = @($env:W_AI_AUTO_OP_INPUT_NAMES -split "," | ForEach-Object { $_.Trim() } | Where-Object { $_ })
foreach ($n in $inNames) { Set-Variable -Name $n -Value ([Environment]::GetEnvironmentVariable($n, 'Process')) }
$outNames = @($env:W_AI_AUTO_OP_OUTPUT_NAMES -split "," | ForEach-Object { $_.Trim() } | Where-Object { $_ })
$main = $env:W_AI_AUTO_MAIN_FILE
$so = . $main 2> $env:W_AI_AUTO_STDERR_FILE
if ($so) { $so | Set-Content -Encoding UTF8 $env:W_AI_AUTO_STDOUT_FILE }
foreach ($n in $outNames) {
  $val = Get-Variable -Name $n -ValueOnly -ErrorAction SilentlyContinue
  if ($null -eq $val) { $val = "" }
  $b64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes([string]$val))
  Write-Output "OUTPUT_ARGS: $n`: $b64"
}
'@

$innerPath = Join-Path (Split-Path $stdout_file) "inner-$($env:W_AI_AUTO_EXECUTION_ID).ps1"
[IO.File]::WriteAllText($innerPath, $inner, [Text.UTF8Encoding]::new($false))
$psExe = if (Test-Path (Join-Path $PSHOME 'powershell.exe')) { Join-Path $PSHOME 'powershell.exe' } else { Join-Path $PSHOME 'pwsh.exe' }
& $psExe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $innerPath
$rc = $LASTEXITCODE
if ($null -eq $rc) { $rc = 0 }
Remove-Item $innerPath -Force -ErrorAction SilentlyContinue

[IO.File]::WriteAllText($rc_file, "$rc", [Text.UTF8Encoding]::new($false))
