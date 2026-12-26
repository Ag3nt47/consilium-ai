# Installs the latest Consilium release on Windows (per user, no admin rights needed).
#
#   irm https://raw.githubusercontent.com/Ag3nt47/consilium-ai/main/install.ps1 | iex
#
# Downloads only from this repository's GitHub releases and never asks for credentials.
# In a block of its own, so these settings do not stay on in the window that ran it.
& {
  Set-StrictMode -Version Latest
  $ErrorActionPreference = 'Stop'
  $Repo = 'Ag3nt47/consilium-ai'

  Write-Host '==> Finding the latest Consilium release...' -ForegroundColor Yellow
  $release = Invoke-RestMethod -Headers @{ Accept = 'application/vnd.github+json' } "https://api.github.com/repos/$Repo/releases/latest"
  $asset = $release.assets |
    Where-Object { $_.name -match '-setup\.exe$' -and $_.browser_download_url -like "https://github.com/$Repo/releases/download/*" } |
    Select-Object -First 1
  if (-not $asset) { throw 'This release has no Windows installer.' }

  # A folder of its own, so two runs cannot share a half-made file.
  $folder = Join-Path ([IO.Path]::GetTempPath()) "consilium-install-$([Guid]::NewGuid().ToString('N'))"
  New-Item -ItemType Directory -Path $folder | Out-Null
  try {
    $file = Join-Path $folder 'Consilium-setup.exe'
    Write-Host "==> Downloading Consilium $($release.tag_name)..." -ForegroundColor Yellow
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $file -UseBasicParsing

    $digest = if ($asset.PSObject.Properties['digest']) { "$($asset.digest)" } else { '' }
    if ($digest -match '^sha256:([0-9a-f]{64})$') {
      if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $Matches[1]) {
        throw "The download doesn't match its published checksum. Nothing was installed; run this again to retry."
      }
    } else {
      Write-Host '    GitHub gives no checksum for this file, so it was not checked.'
    }

    Write-Host '==> Installing...' -ForegroundColor Yellow
    # The NSIS installer installs per user and installs WebView2 only if it's missing.
    $setup = Start-Process -FilePath $file -ArgumentList '/S' -Wait -PassThru
    if ($setup.ExitCode -ne 0) { throw "The Consilium installer stopped with code $($setup.ExitCode). Close Consilium if it is open and run this again." }
  } finally {
    Remove-Item -LiteralPath $folder -Recurse -Force -ErrorAction SilentlyContinue
  }

  # The terminal command: `consilium chat` and friends (see the README).
  $exe = Get-ChildItem -Path (Join-Path $env:LOCALAPPDATA 'Consilium') -Filter '*.exe' -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -notmatch 'uninstall' } | Select-Object -First 1
  $command = if ($exe) { Start-Process -FilePath $exe.FullName -ArgumentList 'install-cli' -Wait -NoNewWindow -PassThru } else { $null }
  if ($command -and $command.ExitCode -eq 0) {
    Write-Host '==> Installed. Start Consilium from the Start menu, or type consilium chat in a new terminal.' -ForegroundColor Green
  } else {
    Write-Host "==> Installed. Start Consilium from the Start menu. The consilium terminal command couldn't be set up; use Settings > Terminal in the app." -ForegroundColor Yellow
  }
  Write-Host '    Press "Set up AIs" in the app if ChatGPT or Claude isn''t ready yet.'
}
