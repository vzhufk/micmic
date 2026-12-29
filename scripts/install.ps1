# Install micmic and its virtual mic driver (VB-CABLE) on Windows from a GitHub
# release, after checking SHA-256 sums. In PowerShell:
#
#   irm https://raw.githubusercontent.com/vzhufk/micmic/main/scripts/install.ps1 | iex
#
# $env:MICMIC_VERSION = '2.0.0'   that release instead of the latest
# $env:MICMIC_DIST = 'dist'       packages and SHA256SUMS from a folder (CI, offline)
# $env:MICMIC_SKIP_DRIVER = '1'   micmic only
# $env:MICMIC_NO_LAUNCH = '1'     do not offer to start micmic at the end

# A function, so that nothing leaks into the session `iex` runs in.
function Install-Micmic {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'  # Windows PowerShell downloads crawl with it
    $repo = 'https://github.com/vzhufk/micmic'
    $work = Join-Path $env:TEMP "micmic-install-$PID"
    New-Item -ItemType Directory -Force $work | Out-Null

    function Get-ReleaseFile($name) {
        $to = Join-Path $work $name
        if ($env:MICMIC_DIST) {
            Copy-Item (Join-Path $env:MICMIC_DIST $name) $to
        } else {
            $from = if ($env:MICMIC_VERSION) { "download/v$env:MICMIC_VERSION" } else { 'latest/download' }
            Invoke-WebRequest -UseBasicParsing "$repo/releases/$from/$name" -OutFile $to
        }
        $to
    }

    function Assert-Sha256($path, $sum) {
        if ((Get-FileHash -Algorithm SHA256 $path).Hash -ne $sum) {
            throw "Checksum of $path does not match: not installed."
        }
    }

    $line = Get-Content (Get-ReleaseFile 'SHA256SUMS') |
        Where-Object { $_ -match '-windows-x64\.msi$' -and $_ -notmatch 'micmic-desktop-' } | Select-Object -First 1
    if (-not $line) { throw 'This release has no Windows installer.' }
    $sum, $name = $line -split '\s+\*?', 2
    $msi = Get-ReleaseFile $name
    Assert-Sha256 $msi $sum

    # /qn: the installer's own driver step stays off, this script does it below.
    $done = Start-Process msiexec -ArgumentList '/i', "`"$msi`"", '/qn', '/norestart' -Wait -PassThru
    if ($done.ExitCode -notin 0, 3010) { throw "The installer failed (msiexec $($done.ExitCode))." }
    $exe = Join-Path $env:LOCALAPPDATA 'Programs\micmic\micmic.exe'
    if (-not (Test-Path $exe)) { throw "micmic.exe is not at $exe." }
    Write-Host "micmic is installed: $exe"

    # The .msi adds this; releases from before it did get it here. `cmd /k` keeps the
    # window, and any error in it, on screen.
    $open = "/k `"`"$exe`"`""
    $link = Join-Path ([Environment]::GetFolderPath('Programs')) 'micmic.lnk'
    if (-not (Test-Path $link)) {
        try {
            $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
            $shortcut.TargetPath = $env:ComSpec
            $shortcut.Arguments = $open
            $shortcut.WorkingDirectory = Split-Path $exe
            $shortcut.Save()
        } catch {
            Write-Warning "No Start menu shortcut: $_"
        }
    }
    $restart = $false

    if (-not $env:MICMIC_SKIP_DRIVER) {
        $cable = Get-CimInstance Win32_SoundDevice | Where-Object { $_.Name -like '*VB-Audio Virtual Cable*' }
        # Releases from 2.0.0 carry VB-CABLE next to micmic.exe and set it up themselves.
        $restart = -not $cable
        $carried = Test-Path (Join-Path (Split-Path $exe) 'VBCABLE_Driver_Pack46.zip')
        if ($cable -or $carried) {
            & $exe virtual-mic
            if ($LASTEXITCODE -ne 0) { Write-Warning 'Run `micmic virtual-mic` again after a restart.' }
        } else {
            # VB-Audio's own package, unmodified, from VB-Audio.
            Write-Host 'VB-CABLE by VB-Audio (www.vb-cable.com) is donationware, all participations are welcome.'
            $zip = Join-Path $work 'VBCABLE_Driver_Pack46.zip'
            Invoke-WebRequest -UseBasicParsing 'https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip' -OutFile $zip
            Assert-Sha256 $zip 'bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90'
            $dir = Join-Path $work 'vbcable'
            Expand-Archive -Force $zip $dir
            Write-Host 'Click "Install Driver" in VB-Audio''s window, then restart Windows.'
            Start-Process (Join-Path $dir 'VBCABLE_Setup_x64.exe') -WorkingDirectory $dir -Verb RunAs -Wait
            # Names the mic "MicMic" at the next sign-in.
            New-ItemProperty -Force -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce' `
                -Name 'micmic-virtual-mic' -Value "`"$exe`" virtual-mic" | Out-Null
        }
    }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
    if ($restart) {
        Write-Host 'Done. Restart Windows, then run: micmic doctor (tune your voice) and micmic autostart on.'
        return
    }
    Write-Host 'Done. Type micmic in a new terminal (or open micmic from the Start menu) for the commands.'
    if (-not $env:MICMIC_NO_LAUNCH -and [Environment]::UserInteractive -and -not [Console]::IsInputRedirected) {
        if ((Read-Host 'Open a micmic terminal now? [Y/n]') -notmatch '^\s*n') { Start-Process $env:ComSpec $open }
    }
}

Install-Micmic
