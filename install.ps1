# Installs Hushwing on Windows, for this user only. No admin rights needed.
#   irm https://raw.githubusercontent.com/saikksub/hushwing/HEAD/install.ps1 | iex
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # the progress bar makes old PowerShell very slow
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    # HUSHWING_URL is for testing the installer against another folder of files.
    $url = if ($env:HUSHWING_URL) { $env:HUSHWING_URL } else { 'https://github.com/saikksub/hushwing/releases/latest/download' }
    $file = 'hushwing-x86_64-pc-windows-msvc.zip'
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\hushwing'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        Write-Host 'Downloading Hushwing ...'
        $web = New-Object Net.WebClient
        $web.DownloadFile("$url/$file", "$tmp\$file")
        $web.DownloadFile("$url/SHA256SUMS", "$tmp\SHA256SUMS")
        $line = Get-Content "$tmp\SHA256SUMS" | Where-Object { ($_ -split '\s+')[1] -eq $file }
        if (-not $line -or ($line -split '\s+')[0] -ne (Get-FileHash "$tmp\$file" -Algorithm SHA256).Hash) {
            throw 'the download is damaged, nothing was installed'
        }
        Expand-Archive "$tmp\$file" "$tmp\new"
        New-Item -ItemType Directory -Force $dir | Out-Null
        Copy-Item "$tmp\new\*" $dir -Force

        $skill = Join-Path $HOME '.claude\skills\enhance-audio\SKILL.md'
        if ((Test-Path $skill) -and -not (Select-String -Path $skill -Pattern 'hushwing' -Quiet)) {
            Write-Host "Kept your own enhance-audio skill. Hushwing's is in $dir\SKILL.md"
        } else {
            New-Item -ItemType Directory -Force (Split-Path $skill) | Out-Null
            Copy-Item "$tmp\new\SKILL.md" $skill -Force
        }

        $path = [Environment]::GetEnvironmentVariable('Path', 'User')
        if (($path -split ';') -notcontains $dir) {
            [Environment]::SetEnvironmentVariable('Path', (@($path, $dir) | Where-Object { $_ }) -join ';', 'User')
        }
        if (($env:Path -split ';') -notcontains $dir) { $env:Path += ";$dir" }
        Write-Host "Installed $(& "$dir\hushwing.exe" --version) in $dir"
        Write-Host 'Try: hushwing clean recording.m4a clean.wav'
        Write-Host 'Or open Claude Code in a new window and say: enhance recording.m4a'
    } finally {
        Remove-Item -Recurse -Force $tmp
    }
}
