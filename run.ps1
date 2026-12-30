& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $installed = "$env:LOCALAPPDATA\Programs\RustDebloat\RustDebloat.exe"
    if (Test-Path -LiteralPath $installed) {
        Start-Process $installed
        return
    }

    $folder = "$env:LOCALAPPDATA\RustDebloat"
    $exe = "$folder\RustDebloat.exe"
    $release = Invoke-RestMethod 'https://api.github.com/repos/kuzey1337/RustDebloat/releases/latest'
    $file = $release.assets | Where-Object { $_.name -eq 'RustDebloat.exe' }
    $hash = "$($file.digest)" -replace '^sha256:'
    if ($hash.Length -ne 64) {
        throw 'GitHub gave no checksum, nothing was downloaded.'
    }

    if (-not (Test-Path -LiteralPath $exe) -or (Get-FileHash -LiteralPath $exe).Hash -ne $hash) {
        Write-Host "Downloading RustDebloat $($release.tag_name.TrimStart('v'))"
        New-Item -ItemType Directory -Force $folder | Out-Null
        $new = "$folder\RustDebloat.download"
        Invoke-WebRequest $file.browser_download_url -OutFile $new -UseBasicParsing
        if ((Get-FileHash -LiteralPath $new).Hash -ne $hash) {
            Remove-Item -LiteralPath $new
            throw 'The download is damaged, try again.'
        }
        try {
            Move-Item -LiteralPath $new $exe -Force
        } catch {
            Remove-Item -LiteralPath $new
        }
    }
    Start-Process $exe
}
