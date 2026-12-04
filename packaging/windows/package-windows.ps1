# Build and package the AloLite Desktop Windows NSIS installer.
param(
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
Push-Location $RootDir
try {
    if ([string]::IsNullOrWhiteSpace($Version)) {
        $meta = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
        $pkg = $meta.packages | Where-Object { $_.name -eq "alolite-desktop" } | Select-Object -First 1
        if (-not $pkg) {
            throw "Failed to resolve alolite-desktop version from cargo metadata."
        }
        $Version = $pkg.version
    }

    Write-Host "=== [1/3] Building frontend for AloLite v$Version ==="
    bun install --frozen-lockfile --ignore-scripts
    if ($LASTEXITCODE -ne 0) { throw "bun install failed with exit code $LASTEXITCODE" }

    Push-Location (Join-Path $RootDir "apps\desktop")
    try {
        bun run build
        if ($LASTEXITCODE -ne 0) { throw "Frontend build failed with exit code $LASTEXITCODE" }
    } finally {
        Pop-Location
    }

    Write-Host "=== [2/3] Building Windows NSIS installer ==="
    $OpenSslBin = if ($env:OPENSSL_BIN_DIR) { $env:OPENSSL_BIN_DIR } elseif ($env:OPENSSL_DIR) { Join-Path $env:OPENSSL_DIR "bin" } else { "" }
    $CryptoDll = if ($OpenSslBin) { Get-ChildItem -Path $OpenSslBin -Filter "libcrypto-3-x64.dll" -ErrorAction SilentlyContinue | Select-Object -First 1 } else { $null }
    if (-not $CryptoDll) {
        throw "libcrypto-3-x64.dll not found under OPENSSL_BIN_DIR/OPENSSL_DIR; required at runtime by bundled-sqlcipher."
    }
    $StagedDllDir = Join-Path $RootDir "packaging\windows\staged-dlls"
    New-Item -ItemType Directory -Force -Path $StagedDllDir | Out-Null
    Copy-Item -Path $CryptoDll.FullName -Destination (Join-Path $StagedDllDir $CryptoDll.Name) -Force
    $TauriConfigOverride = Join-Path $StagedDllDir "tauri.windows.conf.json"
    @{
        build = @{ beforeBuildCommand = "" }
        bundle = @{
            resources = @{
                "../../packaging/windows/staged-dlls/libcrypto-3-x64.dll" = "./"
            }
        }
    } | ConvertTo-Json -Depth 4 | Set-Content -Path $TauriConfigOverride -Encoding utf8

    Push-Location (Join-Path $RootDir "crates\alolite-desktop")
    try {
        bunx @tauri-apps/cli@2 build --bundles nsis --ci --config $TauriConfigOverride
        if ($LASTEXITCODE -ne 0) { throw "Tauri NSIS build failed with exit code $LASTEXITCODE" }
    } finally {
        Pop-Location
        Remove-Item -Path $StagedDllDir -Recurse -Force -ErrorAction SilentlyContinue
    }

    Write-Host "=== [3/3] Staging Windows installer in dist/ ==="
    $DistDir = Join-Path $RootDir "dist"
    New-Item -ItemType Directory -Force -Path $DistDir | Out-Null

    $NsisDir = Join-Path $RootDir "target\release\bundle\nsis"
    $Installer = Get-ChildItem -Path $NsisDir -Filter "*-setup.exe" | Select-Object -First 1
    if (-not $Installer) {
        throw "NSIS installer (*-setup.exe) not found under $NsisDir"
    }

    $OutPath = Join-Path $DistDir "alolite-$Version-setup-windows-x86_64.exe"
    Copy-Item -Path $Installer.FullName -Destination $OutPath -Force
    if (-not (Test-Path $OutPath)) {
        throw "Failed to stage installer at $OutPath"
    }

    $Item = Get-Item $OutPath
    Write-Host ("Created: {0} ({1:N2} MiB)" -f $Item.FullName, ($Item.Length / 1MB))
} finally {
    Pop-Location
}
