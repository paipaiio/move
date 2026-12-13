$ErrorActionPreference = "Stop"

$Repo = "paipaiio/move"
$BinName = "move.exe"
$AliasBin = "move-env.exe"
$Version = if ($env:MOVE_VERSION) { $env:MOVE_VERSION } else { "latest" }
$InstallDir = if ($env:MOVE_INSTALL_DIR) { $env:MOVE_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "Programs\move\bin" }

$Arch = $env:PROCESSOR_ARCHITECTURE
switch ($Arch) {
    "AMD64" { $Target = "x86_64-pc-windows-msvc" }
    "ARM64" { $Target = "aarch64-pc-windows-msvc" }
    default { throw "Unsupported Windows architecture: $Arch" }
}

$Archive = "move-$Target.zip"
if ($Version -eq "latest") {
    $Url = "https://github.com/$Repo/releases/latest/download/$Archive"
} else {
    $Url = "https://github.com/$Repo/releases/download/$Version/$Archive"
}

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("move-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $TmpDir -Force | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $Archive
    Write-Host "Installing Move ($Version) for $Target..." -ForegroundColor Cyan
    Write-Host "Downloading $Url"
    Invoke-WebRequest -Uri $Url -OutFile $ZipPath -UseBasicParsing

    Expand-Archive -Path $ZipPath -DestinationPath $TmpDir -Force
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

    $SrcExe = Join-Path $TmpDir $BinName
    $DstExe = Join-Path $InstallDir $BinName
    $DstAlias = Join-Path $InstallDir $AliasBin

    Copy-Item -Path $SrcExe -Destination $DstExe -Force
    # Also install move-env.exe to avoid collision with PowerShell/CMD built-in `move`
    Copy-Item -Path $SrcExe -Destination $DstAlias -Force

    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not $UserPath) { $UserPath = "" }
    $PathParts = $UserPath -split ";" | Where-Object { $_ -ne "" }
    if ($PathParts -notcontains $InstallDir) {
        $NewPath = ($PathParts + $InstallDir) -join ";"
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        $env:Path = "$InstallDir;$env:Path"
        Write-Host "Added $InstallDir to your User PATH." -ForegroundColor Green
    }

    Write-Host ""
    Write-Host "Move installed successfully to: $InstallDir" -ForegroundColor Green
    Write-Host "Note: Because PowerShell/CMD has a built-in 'move' command, run:" -ForegroundColor Yellow
    Write-Host "  move-env doctor"
    Write-Host "  move-env scan --tui"
    Write-Host "  (or invoke 'move.exe' directly)"
} finally {
    Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
