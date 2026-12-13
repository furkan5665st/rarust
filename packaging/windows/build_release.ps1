param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$DistDir = Join-Path $RepoRoot "dist"
$TargetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $RepoRoot "target" }
$StagingRoot = Join-Path $TargetRoot "package-staging"
$PortableDir = Join-Path $StagingRoot "portable"
$SetupPayloadDir = Join-Path $StagingRoot "setup-payload"
$ReleaseDir = Join-Path $TargetRoot "release"

Push-Location $RepoRoot
try {
    if (-not $SkipBuild) {
        Write-Host "[RaRust] Building Windows x64 release binaries (-j 2)..."
        cargo build --release -j 2 -p rarust-gui -p rarust-cli -p rarust-sfx -p rarust-setup
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    } else {
        Write-Host "[RaRust] Using existing release binaries in $ReleaseDir..."
    }

    $RequiredBins = @(
        "RaRust.exe",
        "rarust-cli.exe",
        "rarust-sfx.exe",
        "RaRust-Setup.exe"
    )
    foreach ($bin in $RequiredBins) {
        $p = Join-Path $ReleaseDir $bin
        if (-not (Test-Path $p)) {
            throw "Expected release binary not found: $p"
        }
    }

    $RarFilesLst = Join-Path $RepoRoot "RarFiles.lst"
    if (-not (Test-Path $RarFilesLst)) {
        throw "RarFiles.lst not found at $RarFilesLst"
    }

    New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
    if (Test-Path $StagingRoot) {
        Remove-Item -Recurse -Force $StagingRoot
    }
    New-Item -ItemType Directory -Force -Path $PortableDir | Out-Null
    New-Item -ItemType Directory -Force -Path $SetupPayloadDir | Out-Null

    $PayloadFiles = @(
        (Join-Path $ReleaseDir "RaRust.exe"),
        (Join-Path $ReleaseDir "rarust-cli.exe"),
        (Join-Path $ReleaseDir "rarust-sfx.exe"),
        $RarFilesLst
    )

    $StripCmd = Get-Command strip.exe -ErrorAction SilentlyContinue
    if (-not $StripCmd -and (Test-Path "C:\Users\tadam\.local\share\mingw64\bin\strip.exe")) {
        $StripCmd = Get-Item "C:\Users\tadam\.local\share\mingw64\bin\strip.exe"
    }

    foreach ($src in $PayloadFiles) {
        Copy-Item -Force $src $PortableDir
        Copy-Item -Force $src $SetupPayloadDir
    }

    $OptionalDlls = Get-ChildItem -Path $ReleaseDir -Filter "rarust_shell_ext*.dll" -ErrorAction SilentlyContinue
    foreach ($dll in $OptionalDlls) {
        Copy-Item -Force $dll.FullName $PortableDir
        Copy-Item -Force $dll.FullName $SetupPayloadDir
    }

    $SetupStub = Join-Path $StagingRoot "RaRust-Setup-stub.exe"
    Copy-Item -Force (Join-Path $ReleaseDir "RaRust-Setup.exe") $SetupStub

    if ($StripCmd) {
        $stripExe = if ($StripCmd.Source) { $StripCmd.Source } else { $StripCmd.FullName }
        Write-Host "[RaRust] Stripping symbols from staged release binaries..."
        $toStrip = @(
            (Join-Path $PortableDir "RaRust.exe"),
            (Join-Path $PortableDir "rarust-cli.exe"),
            (Join-Path $PortableDir "rarust-sfx.exe"),
            (Join-Path $SetupPayloadDir "RaRust.exe"),
            (Join-Path $SetupPayloadDir "rarust-cli.exe"),
            (Join-Path $SetupPayloadDir "rarust-sfx.exe"),
            $SetupStub
        )
        & $stripExe --strip-all @toStrip
        if ($LASTEXITCODE -ne 0) {
            throw "strip.exe failed with exit code $LASTEXITCODE"
        }
    }

    Set-Content -Path (Join-Path $PortableDir "rarust.ini") -Value "" -Encoding UTF8

    $PortableZip = Join-Path $DistDir "RaRust-windows-x64-portable.zip"
    if (Test-Path $PortableZip) {
        Remove-Item -Force $PortableZip
    }
    Write-Host "[RaRust] Creating portable archive: $PortableZip"
    Compress-Archive -Path (Join-Path $PortableDir "*") -DestinationPath $PortableZip -CompressionLevel Optimal

    $SetupOut = Join-Path $DistDir "RaRust-Setup-x64.exe"
    if (Test-Path $SetupOut) {
        Remove-Item -Force $SetupOut
    }
    Write-Host "[RaRust] Packing embedded payload into installer: $SetupOut"
    $packProc = Start-Process -FilePath $SetupStub -ArgumentList @("--pack-payload", $SetupPayloadDir, $SetupStub, $SetupOut) -Wait -PassThru -NoNewWindow
    if ($packProc.ExitCode -ne 0) {
        throw "RaRust-Setup --pack-payload failed with exit code $($packProc.ExitCode)"
    }

    Write-Host "[RaRust] Verifying embedded payload..."
    $listProc = Start-Process -FilePath $SetupOut -ArgumentList @("--list-payload") -Wait -PassThru -NoNewWindow
    if ($listProc.ExitCode -ne 0) {
        throw "RaRust-Setup --list-payload verification failed with exit code $($listProc.ExitCode)"
    }

    $ZipInfo = Get-Item $PortableZip
    $ExeInfo = Get-Item $SetupOut
    Write-Host ""
    Write-Host "[RaRust] Windows x64 release artifacts ready:"
    Write-Host ("  Portable ZIP : {0} ({1:N2} MB)" -f $ZipInfo.FullName, ($ZipInfo.Length / 1MB))
    Write-Host ("  Setup EXE    : {0} ({1:N2} MB)" -f $ExeInfo.FullName, ($ExeInfo.Length / 1MB))
}
finally {
    Pop-Location
}
