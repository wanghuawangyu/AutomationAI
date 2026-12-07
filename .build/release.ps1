# release.ps1 —— release 编译并替换部署目录中的运行程序
#
# 用法（任意目录执行均可）:
#   powershell -ExecutionPolicy Bypass -File F:\project\workflow\.build\release.ps1
#
# 流程:
#   1) 精确停止运行中的目标实例：7878 端口监听的 ai-automation + 部署路径/release 产物路径的实例
#      （禁按镜像名 taskkill：pytest 会起同名进程，误杀会产生假 ConnectionRefused 失败）
#   2) cargo build --release（CARGO_TARGET_DIR 缺省 D:\cargo_target）
#   3) 部署到 C:\develop\ai-automation：exe（旧版备份为 .bak）+ .automation\ui\ 整目录替换
#   4) 以部署目录为工作目录、默认配置启动（无 -c/--port/--static：
#      run_dir=%USERPROFILE%\.ai-automation，端口 7878），输出重定向到 service.log
#   5) 轮询 /api/system/version 健康检查
#
# 注意:
#   - 必须先停止再编译：运行中的 exe 被锁定，cargo 无法重链接 D:\cargo_target\release
#   - 部署路径规则兜底旧端口实例：改端口后旧版仍跑在 8321，按路径识别并替换
#   - 若 7878 被非本程序进程占用，仅警告不停止（新实例启动会端口绑定失败，看 service.log）
#   - 编译失败时服务不会自动重启（旧 exe 保留在部署目录及 .bak，可手动启动）

$ErrorActionPreference = 'Stop'

$Root    = Split-Path -Parent $PSScriptRoot   # 项目根（.build 的上一级）
$Deploy  = 'C:\develop\ai-automation'
$ExeName = 'ai-automation.exe'
$Port    = 7878

# ---- 1) 精确停止目标实例（按 PID，绝不按镜像名）----
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = 'D:\cargo_target' }
$RelExe = Join-Path $env:CARGO_TARGET_DIR "release\$ExeName"

$procs    = @(Get-CimInstance Win32_Process -Filter "name='$ExeName'")
$portPids = @(Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue |
              Select-Object -ExpandProperty OwningProcess -Unique)
# 杀：新端口监听的本程序实例（部署目标）+ 部署路径实例（兜底旧端口/旧版）+ 占用 release 产物路径的实例（阻碍 cargo 重链接）
$victims = @($procs | Where-Object {
    $portPids -contains $_.ProcessId -or
    ($_.ExecutablePath -and $_.ExecutablePath -ieq (Join-Path $Deploy $ExeName)) -or
    ($_.ExecutablePath -and $_.ExecutablePath -ieq $RelExe)
} | Select-Object -ExpandProperty ProcessId -Unique)
if (-not $victims) {
    Write-Host "端口 $Port 无 ai-automation 实例在运行，跳过停止"
} else {
    foreach ($p in $victims) {
        cmd /c "taskkill /F /PID $p >nul 2>&1"   # cmd 包装：stderr 报错在 EAP=Stop 下会抛 NativeCommandError
    }
    for ($i = 0; $i -lt 20; $i++) {
        $alive = @($victims | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
        if (-not $alive) { break }
        Start-Sleep -Milliseconds 250
    }
}
$foreign = @($portPids | Where-Object { $_ -notin $victims })
if ($foreign) { Write-Warning "端口 $Port 被非 ai-automation 进程占用（PID: $($foreign -join ', ')），新实例启动可能失败" }

# ---- 2) release 编译 ----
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

# ---- 3) 部署 exe + .automation\ui\ ----
New-Item -ItemType Directory -Force -Path $Deploy | Out-Null
$DstExe = Join-Path $Deploy $ExeName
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

# ---- 4) 以默认配置启动 ----
# 显式传 --static（不依赖 cwd 的静态目录探测）；其余走默认（run_dir=%USERPROFILE%\.ai-automation，端口 7878）
# cmd 双层引号包装：保证窗口隐藏（PS5.1 下 Start-Process 直接重定向时 -WindowStyle 不生效）
$Log = Join-Path $Deploy 'service.log'
$cmd = '/c ""{0}" --static "{1}" > "{2}" 2>&1"' -f $DstExe, $UiDst, $Log
Start-Process -FilePath $env:ComSpec -ArgumentList $cmd -WorkingDirectory $Deploy -WindowStyle Hidden

# ---- 5) 健康检查 ----
$deadline = (Get-Date).AddSeconds(15)
while ((Get-Date) -lt $deadline) {
    try {
        $v = Invoke-RestMethod "http://127.0.0.1:$Port/api/system/version" -TimeoutSec 2
        Write-Host "部署完成：http://127.0.0.1:$Port  version=$($v.version)  service.log：$Log"
        exit 0
    }
    catch {
        Start-Sleep -Milliseconds 500
    }
}
Write-Host "服务未在 15 秒内就绪，请查看日志：$Log" -ForegroundColor Red
exit 1

