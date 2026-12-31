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
    try {
        $release = Invoke-RestMethod 'https://api.github.com/repos/kuzey1337/RustDebloat/releases/latest'
    } catch {
        if (Test-Path -LiteralPath $exe) {
            Start-Process $exe
            return
        }
        $answer = $_.Exception.Response
        $reset = try { @($answer.Headers.GetValues('X-RateLimit-Reset'))[0] } catch { }
        if ($reset -and [int]$answer.StatusCode -in 403, 429) {
            $time = [DateTimeOffset]::FromUnixTimeSeconds([long]$reset).LocalDateTime.AddMinutes(1).ToString('t')
            throw "GitHub's request limit is reached. Try again at $time."
        }
        throw "GitHub can't be reached: $($_.Exception.Message)"
    }
    $file = $release.assets | Where-Object { $_.name -eq 'RustDebloat.exe' }
    $hash = "$($file.digest)" -replace '^sha256:'
    if ($hash.Length -ne 64) {
        throw 'GitHub gave no checksum, nothing was downloaded.'
    }

    if (-not (Test-Path -LiteralPath $exe) -or (Get-FileHash -LiteralPath $exe).Hash -ne $hash) {
        Write-Host "Downloading RustDebloat $($release.tag_name.TrimStart('v'))"
        New-Item -ItemType Directory -Force $folder | Out-Null
        Get-ChildItem -LiteralPath $folder -Filter 'RustDebloat*.download' |
            Where-Object { $_.LastWriteTime -lt (Get-Date).AddHours(-1) } |
            Remove-Item -Force -ErrorAction SilentlyContinue
        $new = "$folder\RustDebloat-$([Guid]::NewGuid().ToString('N')).download"
        try {
            Invoke-WebRequest $file.browser_download_url -OutFile $new -UseBasicParsing
            if ((Get-FileHash -LiteralPath $new).Hash -ne $hash) {
                throw 'The download is damaged, try again.'
            }
            try {
                if (Test-Path -LiteralPath $exe) {
                    $spare = 0..8 | ForEach-Object { "$folder\RustDebloat.replaced$(if ($_) { $_ })" } | Where-Object {
                        Remove-Item -LiteralPath $_ -Force -ErrorAction SilentlyContinue
                        -not (Test-Path -LiteralPath $_)
                    } | Select-Object -First 1
                    Move-Item -LiteralPath $exe $spare
                }
                Move-Item -LiteralPath $new $exe
            } catch {
                throw 'RustDebloat.exe is in use, so it was not updated. Close it and try again.'
            }
        } finally {
            Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue
        }
        if ((Get-FileHash -LiteralPath $exe).Hash -ne $hash) {
            throw 'RustDebloat.exe changed after the download, so it was not opened. Try again.'
        }
    }
    Start-Process $exe
}
