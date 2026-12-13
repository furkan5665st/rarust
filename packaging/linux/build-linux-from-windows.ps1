param(
    [string]$ZigExe = "",
    [string]$Version = "1.0.0",
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path

if (-not $ZigExe) {
    $cmd = Get-Command zig -ErrorAction SilentlyContinue
    if ($cmd) {
        $ZigExe = $cmd.Source
    }
}
if (-not $ZigExe -or -not (Test-Path $ZigExe)) {
    throw "zig.exe not found. Pass -ZigExe <path-to-zig.exe> or install Zig on PATH."
}

$WrapperDir = Join-Path $env:TEMP "rarust-zig-wrappers"
New-Item -ItemType Directory -Force -Path $WrapperDir | Out-Null

$CcPy = Join-Path $WrapperDir "zig_cc_linux.py"
$CcBat = Join-Path $WrapperDir "zig-cc-linux.cmd"
$ArBat = Join-Path $WrapperDir "zig-ar-linux.cmd"
$PyScript = @"
import os, subprocess, sys
zig = os.environ["RARUST_ZIG_EXE"]
args = [zig, "cc", "-target", "x86_64-linux-gnu.2.31"]
skip_next = False
for a in sys.argv[1:]:
    if skip_next:
        skip_next = False
        continue
    if a in ("-target", "--target"):
        skip_next = True
        continue
    if a.startswith("--target=") or a.startswith("-target="):
        continue
    args.append(a)
sys.exit(subprocess.call(args))
"@
Set-Content -Path $CcPy -Encoding ASCII -Value $PyScript
Set-Content -Path $CcBat -Encoding ASCII -Value "@echo off`r`npython `"$CcPy`" %*"
Set-Content -Path $ArBat -Encoding ASCII -Value "@echo off`r`n`"$ZigExe`" ar %*"

$env:RARUST_ZIG_EXE = $ZigExe
$env:CC_x86_64_unknown_linux_gnu = $CcBat
$env:AR_x86_64_unknown_linux_gnu = $ArBat
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER = $CcBat

Push-Location $RepoRoot
try {
    & rustup target add x86_64-unknown-linux-gnu
    if ($LASTEXITCODE -ne 0) { throw "rustup target add failed" }

    Write-Host "==> Building Linux x86_64 release binaries..."
    & cargo build --release --target x86_64-unknown-linux-gnu -j 2 -p rarust-cli -p rarust-sfx -p rarust-gui
    if ($LASTEXITCODE -ne 0) { throw "Linux release build failed" }

    if (-not $SkipTests) {
        Write-Host "==> Compiling Linux x86_64 tests (--no-run)..."
        & cargo test --no-run --target x86_64-unknown-linux-gnu -j 2 -p rarust-rar5 -p rarust-core -p rarust-cli -p rarust-sfx -p rarust-gui
        if ($LASTEXITCODE -ne 0) { throw "Linux test compilation failed" }
    }

    Write-Host "==> Packaging dist/RaRust-linux-x86_64.tar.gz and .deb..."
    & python (Join-Path $PSScriptRoot "package_linux.py") `
        --bin-dir (Join-Path $RepoRoot "target\x86_64-unknown-linux-gnu\release") `
        --dist-dir (Join-Path $RepoRoot "dist") `
        --version $Version `
        --arch amd64
    if ($LASTEXITCODE -ne 0) { throw "Linux packaging failed" }
} finally {
    Pop-Location
}
