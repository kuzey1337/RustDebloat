param([switch]$SelfTest)

$ErrorActionPreference = 'Stop'
$dist = Join-Path $PSScriptRoot 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null

if (-not $env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'rustdebloat-build'
}
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~"

$name = 'RustDebloat.exe'
$arguments = 'build', '--release', '--locked', '--manifest-path', "$PSScriptRoot\Cargo.toml"
if ($SelfTest) {
    $name = 'RustDebloat.SelfTest.exe'
    $arguments += '--features', 'selftest'
}

$ErrorActionPreference = 'Continue'
cargo @arguments
if ($LASTEXITCODE) {
    Write-Error "Build failed ($LASTEXITCODE)"
    exit 1
}

$ErrorActionPreference = 'Stop'
Copy-Item "$env:CARGO_TARGET_DIR\release\rustdebloat.exe" "$dist\$name" -Force
if (-not $SelfTest) {
    Copy-Item "$dist\$name" "$dist\RustDebloat-Setup.exe" -Force
}
"$name is ready, $([math]::Round((Get-Item "$dist\$name").Length / 1KB)) KB"