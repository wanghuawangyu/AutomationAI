# release.ps1 —— release 编译并替换部署目录中的运行程序
#
# 用法（任意目录执行均可）:
#   powershell -ExecutionPolicy Bypass -File F:\project\workflow\.build\release.ps1
#
# 流程:
#   1) oxmgr stop ai-flow：服务已配置自动启动并由 oxmgr 托管，先停服务释放部署目录 exe 句柄
#   2) 兜底清理残留实例：7878 端口监听的 ai-automation + 部署路径/release 产物路径的实例
#      （禁按镜像名 taskkill：pytest 会起同名进程，误杀会产生假 ConnectionRefused 失败）
#   3) cargo build --release（CARGO_TARGET_DIR 缺省 D:\cargo_target）
#   4) 部署到 C:\develop\ai-automation：exe（旧版备份为 .bak）+ .automation\ui\ 整目录替换
#   5) oxmgr restart ai-flow 拉起新版（启动参数以 oxmgr 中的服务定义为准，本脚本不手工拉起）
#   6) 轮询 /api/system/version 健康检查
#
# 注意:
#   - 必须先停服务再编译/替换：运行中的 exe 被锁定，cargo 重链接与 Copy-Item 都会失败
#   - 服务定义：C:/develop/ai-automation/ai-automation.exe start --port 7878，cwd 为部署目录
#   - 若 7878 被非本程序进程占用，仅警告不停服务（新实例启动会端口绑定失败，看 oxmgr logs）
#   - 编译或重启失败时旧版保留在部署目录及 .bak，可回滚

$ErrorActionPreference = 'Stop'

$Root    = Split-Path -Parent $PSScriptRoot   # 项目根（.build 的上一级）
$Deploy  = 'C:\develop\ai-automation'
$ExeName = 'ai-automation.exe'
$Service = 'ai-flow'
$Port    = 7878

$Ox = (Get-Command oxmgr -ErrorAction SilentlyContinue | Select-Object -First 1).Source
if (-not $Ox) { $Ox = 'C:\develop\jcode\oxmgr.exe' }
if (-not (Test-Path -LiteralPath $Ox)) { throw "未找到 oxmgr：$Ox" }

# 统一调用 oxmgr 并返回退出码：EAP=Stop 下原生命令非零退出会抛 NativeCommandError
# oxmgr 原始输出（含 stderr）一律 Out-Host 打到屏幕，不进函数返回值，避免污染退出码判断
function Invoke-Oxmgr {
    param([Parameter(Mandatory)][string[]]$Arguments)
    $eap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $Ox @Arguments 2>&1 | Out-Host
        return $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $eap
    }
}

# ---- 1) 停止 oxmgr 托管的服务 ----
$stopCode = Invoke-Oxmgr -Arguments @('stop', $Service)
if ($stopCode -eq 0) {
    Write-Host "已停止服务：$Service"
} else {
    Write-Host "服务 $Service 当前未运行（oxmgr stop exit=$stopCode），继续发布" -ForegroundColor Yellow
}
for ($i = 0; $i -lt 40; $i++) {
    $listen = @(Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue)
    if (-not $listen) { break }
    Start-Sleep -Milliseconds 250
}

# ---- 2) 兜底清理残留实例（按 PID，绝不按镜像名）----
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = 'D:\cargo_target' }
$RelExe   = Join-Path $env:CARGO_TARGET_DIR "release\$ExeName"
$DstExe   = Join-Path $Deploy $ExeName
$procs    = @(Get-CimInstance Win32_Process -Filter "name='$ExeName'")
$portPids = @(Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue |
              Select-Object -ExpandProperty OwningProcess -Unique)
# 杀：部署路径实例（服务已停，此处兜底旧版/孤儿进程）+ 占用 release 产物路径的实例（阻碍重链接）
$victims = @($procs | Where-Object {
    $portPids -contains $_.ProcessId -or
    ($_.ExecutablePath -and $_.ExecutablePath -ieq $DstExe) -or
    ($_.ExecutablePath -and $_.ExecutablePath -ieq $RelExe)
} | Select-Object -ExpandProperty ProcessId -Unique)
if ($victims) {
    foreach ($p in $victims) {
        cmd /c "taskkill /F /PID $p >nul 2>&1"   # cmd 包装：stderr 报错在 EAP=Stop 下会抛 NativeCommandError
    }
    for ($i = 0; $i -lt 20; $i++) {
        $alive = @($victims | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
        if (-not $alive) { break }
        Start-Sleep -Milliseconds 250
    }
} else {
    Write-Host "无残留 $ExeName 进程，跳过清理"
}
$foreign = @($portPids | Where-Object { $_ -notin $victims })
if ($foreign) {
    Write-Warning "端口 $Port 被非 ai-automation 进程占用（PID: $($foreign -join ', ')），新实例启动可能失败"
}

# ---- 3) release 编译 ----
# ring（经 rustls-tls 引入）用 cc 编译 C，走 windows-gnu 的 gcc。
# 系统 PATH 中 MSYS2 根目录的 bin / usr\bin 排在 mingw64\bin 之前时，gcc 会加载到 MSYS 版 DLL，
# 表现为 `gcc.exe -E` 直接退出 1 且 stderr 为空，ring 构建脚本报 Compiler family detection failed。
# 本机不改系统 PATH，只在脚本进程内前置 mingw64\bin 并剔除这两个目录。
$MingwBin = 'C:\develop\MSYS64\mingw64\bin'
if (Test-Path -LiteralPath (Join-Path $MingwBin 'gcc.exe')) {
    $cleanPath = @($env:Path -split ';' | Where-Object { $_ -and ($_ -notmatch '(?i)\\MSYS64\\(bin|usr\\bin|mingw64\\bin)\\?$') })
    $env:Path = (@($MingwBin) + $cleanPath) -join ';'
    Write-Host "已归一化 PATH：$MingwBin 前置，剔除 MSYS64\bin 与 MSYS64\usr\bin"
}
Push-Location $Root
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release 失败（exit=$LASTEXITCODE）" }
}
finally {
    Pop-Location
}
$SrcExe = Join-Path $env:CARGO_TARGET_DIR "release\$ExeName"
if (-not (Test-Path -LiteralPath $SrcExe)) { throw "未找到编译产物：$SrcExe" }

# ---- 4) 部署 exe + .automation\ui\ ----
New-Item -ItemType Directory -Force -Path $Deploy | Out-Null
if (Test-Path -LiteralPath $DstExe) {
    Move-Item -Force -LiteralPath $DstExe (Join-Path $Deploy "$ExeName.bak")   # 旧版备份，可回滚
}
Copy-Item -Force -LiteralPath $SrcExe -Destination $DstExe

$UiDst = Join-Path $Deploy '.automation\ui'
New-Item -ItemType Directory -Force -Path (Split-Path $UiDst) | Out-Null
if (Test-Path -LiteralPath $UiDst) { Remove-Item -Recurse -Force -LiteralPath $UiDst }
Copy-Item -Recurse -Force -LiteralPath (Join-Path $Root 'resource\ui') -Destination $UiDst
# 旧目录名 .automation-ui\ 与 ui\（历史部署残留），清理避免混淆
foreach ($old in @('.automation-ui', 'ui')) {
    $p = Join-Path $Deploy $old
    if (Test-Path -LiteralPath $p) { Remove-Item -Recurse -Force -LiteralPath $p }
}

# ---- 5) 重启 oxmgr 服务 ----
$restartCode = Invoke-Oxmgr -Arguments @('restart', $Service)
if ($restartCode -ne 0) {
    throw "oxmgr restart $Service 失败（exit=$restartCode）；旧版已备份为 $ExeName.bak，回滚后可用 oxmgr start $Service"
}

# ---- 6) 健康检查 ----
$deadline = (Get-Date).AddSeconds(15)
while ((Get-Date) -lt $deadline) {
    try {
        $v = Invoke-RestMethod "http://127.0.0.1:$Port/api/system/version" -TimeoutSec 2
        Write-Host "部署完成：http://127.0.0.1:$Port  version=$($v.version)  日志：oxmgr logs $Service"
        exit 0
    }
    catch {
        Start-Sleep -Milliseconds 500
    }
}
Write-Host "服务未在 15 秒内就绪，请查看日志：oxmgr logs $Service" -ForegroundColor Red
exit 1
