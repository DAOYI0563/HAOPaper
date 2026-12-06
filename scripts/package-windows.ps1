# HAOPaper Windows 原生打包脚本（替代原 package-windows.sh 的 WSL 交叉编译路径）。
# 用法：
#   npm run desktop:build      -> 便携目录（<target>\release\portable\HAOPaper）
#   npm run desktop:installer  -> NSIS 安装包（<target>\release\bundle\nsis\HAOPaper_<version>_x64-setup.exe）
#   .\scripts\package-windows.ps1 -Mode all -> 同时产出便携目录与 NSIS 安装包
param(
    [ValidateSet('portable', 'nsis', 'all')]
    [string]$Mode = 'portable'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName Microsoft.VisualBasic
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

# 统一解析 Cargo 构建目录，与 scripts/browser-assets.mjs 保持一致
$targetDir = if ($env:CARGO_TARGET_DIR) { [System.IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $root 'target' }

function Assert-LastExit([string]$Step) {
    if ($LASTEXITCODE -ne 0) {
        throw "$Step 失败（退出码 $LASTEXITCODE）"
    }
}

# 递归逐项同步目录内容（杜绝 Copy-Item -Recurse 同名套娃），并把目标目录中源已删除的旧残留安全移入回收站。
function Sync-Dir([string]$SrcDir, [string]$DstDir) {
    New-Item -ItemType Directory -Force -Path $DstDir | Out-Null
    $srcItems = Get-ChildItem -LiteralPath $SrcDir -Force
    $srcNames = @{}
    foreach ($item in $srcItems) {
        $srcNames[$item.Name.ToLowerInvariant()] = $true
        $destPath = Join-Path $DstDir $item.Name
        if ($item.PSIsContainer) {
            Sync-Dir $item.FullName $destPath
        } else {
            Copy-Item -LiteralPath $item.FullName -Destination $destPath -Force
        }
    }
    foreach ($existing in (Get-ChildItem -LiteralPath $DstDir -Force)) {
        if (-not $srcNames.ContainsKey($existing.Name.ToLowerInvariant())) {
            if ($existing.PSIsContainer) {
                [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($existing.FullName, 'OnlyErrorDialogs', 'SendToRecycleBin')
            } else {
                [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($existing.FullName, 'OnlyErrorDialogs', 'SendToRecycleBin')
            }
        }
    }
}

Write-Host '== 1/5 Linux JobRunner（musl 静态交叉编译） =='
$muslInstalled = (rustup target list --installed 2>$null) -match 'x86_64-unknown-linux-musl'
$runnerDest = Join-Path $root 'apps\desktop\binaries\haopaper-job-runner-linux-x64'
if ($muslInstalled) {
    $env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER = 'rust-lld'
    cargo build --locked --target x86_64-unknown-linux-musl -p haopaper-job-runner --release
    Assert-LastExit 'Linux JobRunner 编译'
    $runner = Get-ChildItem (Join-Path $targetDir 'x86_64-unknown-linux-musl\release') -Filter 'haopaper-job-runner*' |
        Where-Object { $_.Name -notmatch '\.(d|pdb)$' } | Select-Object -First 1
    if (-not $runner) { throw 'JobRunner 编译产物未找到' }
    Copy-Item -LiteralPath $runner.FullName -Destination $runnerDest -Force
} else {
    if (-not (Test-Path -LiteralPath $runnerDest)) { throw '未安装 x86_64-unknown-linux-musl 目标，且无既有 JobRunner 产物（rustup target add x86_64-unknown-linux-musl）' }
    Write-Warning '未安装 x86_64-unknown-linux-musl 目标，复用现有 binaries/haopaper-job-runner-linux-x64'
}

Write-Host '== 2/5 Windows 浏览器 Host（原生） =='
cargo build --locked -p haopaper-browser-host --release
Assert-LastExit 'Windows 浏览器 Host 编译'
Copy-Item -LiteralPath (Join-Path $targetDir 'release\haopaper-browser-host.exe') -Destination "$root\apps\desktop\binaries\haopaper-browser-host.exe" -Force

Write-Host '== 3/5 浏览器扩展资源 =='
node scripts/browser-assets.mjs
Assert-LastExit '浏览器扩展资源打包'

Set-Location "$root\apps\desktop"
if ($Mode -eq 'portable') {
    Write-Host '== 4/5 Tauri 便携构建（--no-bundle，自动执行 npm run desk:build） =='
    & "$root\node_modules\.bin\tauri.cmd" build --no-bundle
} else {
    Write-Host '== 4/5 Tauri NSIS 安装包构建（自动执行 npm run desk:build） =='
    & "$root\node_modules\.bin\tauri.cmd" build --bundles nsis
}
if ($LASTEXITCODE -ne 0) {
    throw "Tauri 构建失败（退出码 $LASTEXITCODE）；若 haopaper.exe 被占用，请先关闭正在运行的应用"
}

if ($Mode -in @('portable', 'all')) {
    Write-Host '== 5/5 组装便携目录 =='
    $portable = Join-Path $targetDir 'release\portable\HAOPaper'
    New-Item -ItemType Directory -Force -Path $portable | Out-Null
    Copy-Item -LiteralPath (Join-Path $targetDir 'release\haopaper.exe') -Destination (Join-Path $portable 'haopaper.exe') -Force
    Sync-Dir "$root\apps\desktop\binaries" (Join-Path $portable 'binaries')
    Sync-Dir "$root\apps\desktop\reading-assets" (Join-Path $portable 'reading-assets')
    Sync-Dir "$root\apps\desktop\browser-extension" (Join-Path $portable 'browser-extension')
    $checks = @(
        (Join-Path $portable 'haopaper.exe'),
        (Join-Path $portable 'binaries\haopaper-job-runner-linux-x64'),
        (Join-Path $portable 'binaries\haopaper-browser-host.exe'),
        (Join-Path $portable 'reading-assets\katex.min.js'),
        (Join-Path $portable 'reading-assets\katex.min.css'),
        (Join-Path $portable 'reading-assets\math.js'),
        (Join-Path $portable 'browser-extension\HAOPaper-chromium.zip'),
        (Join-Path $portable 'browser-extension\HAOPaper-firefox.zip'),
        (Join-Path $portable 'browser-extension\installation.html')
    )
    foreach ($path in $checks) {
        if (-not (Test-Path -LiteralPath $path)) { throw "便携目录缺少：$path" }
    }
    Write-Host "完成（便携式）：$portable"
}

if ($Mode -in @('nsis', 'all')) {
    $tauriConf = Get-Content -LiteralPath "$root\apps\desktop\tauri.conf.json" -Raw | ConvertFrom-Json
    $expectedSetup = Join-Path $targetDir "release\bundle\nsis\HAOPaper_$($tauriConf.version)_x64-setup.exe"
    if (-not (Test-Path -LiteralPath $expectedSetup)) {
        throw "NSIS 安装包产物未找到：$expectedSetup"
    }
    Write-Host "完成（NSIS 安装包）：$expectedSetup"
}
