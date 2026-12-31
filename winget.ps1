param([string]$Url, [string]$Out = "$PSScriptRoot\dist\winget", [switch]$Try)

$ErrorActionPreference = 'Stop'
$setup = "$PSScriptRoot\dist\RustDebloat-Setup.exe"
$version = (Get-Item $setup).VersionInfo.ProductVersion
$page = 'https://github.com/kuzey1337/RustDebloat'
$id = 'kuzey1337.RustDebloat'
$schema = if ($Try) { '1.10.0' } else { '1.28.0' }
if (-not $Url) {
    $Url = "$page/releases/download/v$version/RustDebloat-Setup.exe"
}

function Write-Manifest([string]$Url, [string]$Out) {
    $head = "PackageIdentifier: $id`nPackageVersion: $version`n"
    $tail = "ManifestVersion: $schema`n"
    $files = @{
        "$id.yaml"              = "${head}DefaultLocale: en-US`nManifestType: version`n$tail"
        "$id.installer.yaml"    = @"
${head}InstallerLocale: en-US
Platform:
- Windows.Desktop
MinimumOSVersion: 10.0.17763.0
InstallerType: exe
Scope: user
InstallModes:
- interactive
- silent
- silentWithProgress
InstallerSwitches:
  Silent: --setup --quiet
  SilentWithProgress: --setup --quiet
  Interactive: --setup
UpgradeBehavior: install
FileExtensions:
- rustdebloat
ProductCode: RustDebloat
Installers:
- Architecture: x64
  InstallerUrl: $Url
  InstallerSha256: $((Get-FileHash $setup).Hash)
ManifestType: installer
$tail
"@
        "$id.locale.en-US.yaml" = @"
${head}PackageLocale: en-US
Publisher: kuzey1337
PublisherUrl: https://github.com/kuzey1337
PublisherSupportUrl: $page/issues
PackageName: RustDebloat
PackageUrl: $page
License: GPL-3.0-only
LicenseUrl: $page/blob/main/LICENSE
ShortDescription: Cleans up and customizes Windows 10 and 11.
Description: |-
  RustDebloat removes preinstalled apps, turns off telemetry and ads, customizes the taskbar, Start and the right-click menu, and installs or updates apps.
  It shows what each change does before you apply it, and settings can be undone.
Moniker: rustdebloat
Tags:
- cleanup
- customization
- debloat
- privacy
- telemetry
- tweaks
- windows
ReleaseNotesUrl: $page/releases/tag/v$version
ManifestType: defaultLocale
$tail
"@
    }
    New-Item -ItemType Directory -Force $Out | Out-Null
    foreach ($name in $files.Keys) {
        $kind = [regex]::Match($files[$name], 'ManifestType: (\w+)').Groups[1].Value
        $first = "# yaml-language-server: `$schema=https://aka.ms/winget-manifest.$kind.$schema.schema.json`n`n"
        $text = $first + $files[$name].Replace("`r", '').TrimEnd() + "`n"
        [IO.File]::WriteAllText("$Out\$name", $text, [Text.UTF8Encoding]::new($false))
    }
    winget validate --manifest $Out --disable-interactivity
    if ($LASTEXITCODE) {
        throw "WinGet doesn't accept the manifest ($LASTEXITCODE)"
    }
}

$folder = "$env:LOCALAPPDATA\Programs\RustDebloat"
$exe = "$folder\RustDebloat.exe"
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\RustDebloat'
$menu = "$([Environment]::GetFolderPath('Programs'))\RustDebloat.lnk"

function Test-Setup([string]$What, [bool]$Installed) {
    $end = (Get-Date).AddSeconds(30)
    do {
        $found = @($folder, $entry, $menu | Where-Object { Test-Path $_ }).Count
        $right = $found -eq $(if ($Installed) { 3 } else { 0 })
        if (-not $right) {
            Start-Sleep -Milliseconds 300
        }
    } until ($right -or (Get-Date) -gt $end)
    if ($right -and $Installed) {
        $right = (Get-FileHash $exe).Hash -eq (Get-FileHash $setup).Hash
    }
    if (-not $right) {
        throw "${What}: failed, $found of 3 places"
    }
    "${What}: ok"
}

function Start-Quiet([string]$File, [string]$Arguments) {
    $p = Start-Process $File $Arguments -PassThru
    $null = $p.Handle
    if (-not $p.WaitForExit(60000)) {
        $p.Kill()
        throw "$File $Arguments didn't end"
    }
    if ($p.ExitCode) {
        throw "$File $Arguments ended with $($p.ExitCode)"
    }
}

function Start-WinGet([string]$Arguments) {
    $p = Start-Process winget "$Arguments --silent --accept-source-agreements --disable-interactivity" -PassThru -NoNewWindow
    $null = $p.Handle
    if (-not $p.WaitForExit(90000)) {
        Get-Process | Where-Object MainWindowTitle | Format-Table Id, ProcessName, MainWindowTitle | Out-Host
        $p.Kill()
        throw "winget $Arguments didn't end"
    }
    if ($p.ExitCode) {
        throw "winget $Arguments ended with $($p.ExitCode)"
    }
}

if (-not $Try) {
    Write-Manifest $Url $Out
    "The manifest of $version is in $Out"
    return
}

if (@($folder, $entry, $menu | Where-Object { Test-Path $_ }).Count) {
    throw 'RustDebloat is installed here already, try it on a clean PC'
}
Start-Quiet $setup '--quiet'
Test-Setup 'quiet setup' $true
Start-Quiet $setup '--quiet'
Test-Setup 'setup over itself' $true
Start-Quiet $exe '--uninstall --quiet'
Test-Setup 'quiet uninstall' $false

$server = Start-Process python '-m', 'http.server', '8123', '--bind', '127.0.0.1', '--directory', "`"$PSScriptRoot\dist`"" -PassThru -WindowStyle Hidden
try {
    Write-Manifest 'http://127.0.0.1:8123/RustDebloat-Setup.exe' "$env:TEMP\rustdebloat-winget"
    winget settings --enable LocalManifestFiles --disable-interactivity
    Start-WinGet "install --manifest `"$env:TEMP\rustdebloat-winget`" --accept-package-agreements"
    Test-Setup 'WinGet installs it' $true
    Start-WinGet 'uninstall --product-code RustDebloat'
    Test-Setup 'WinGet removes it' $false
} finally {
    Stop-Process -Id $server.Id -ErrorAction SilentlyContinue
}
