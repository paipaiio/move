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
    # Keep move-env.exe as a fallback for CMD (where `move` is an internal shell keyword)
    Copy-Item -Path $SrcExe -Destination $DstAlias -Force

    # Add InstallDir to User PATH
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not $UserPath) { $UserPath = "" }
    $PathParts = $UserPath -split ";" | Where-Object { $_ -ne "" }
    if ($PathParts -notcontains $InstallDir) {
        $NewPath = ($PathParts + $InstallDir) -join ";"
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        Write-Host "Added $InstallDir to User PATH." -ForegroundColor Green
    }
    if (($env:Path -split ";") -notcontains $InstallDir) {
        $env:Path = "$InstallDir;$env:Path"
    }

    # Fix PowerShell built-in alias conflict (`move` -> `Move-Item`) so typing `move` works directly!
    # (`Move-Item`, `mv`, and `mi` remain completely untouched.)
    if (Test-Path Alias:move) {
        Remove-Item Alias:move -Force -ErrorAction SilentlyContinue
    }

    $MarkerStart = "# >>> Move CLI >>>"
    $MarkerEnd = "# <<< Move CLI <<<"
    $ProfileSnippet = @"

$MarkerStart
# Allow running `move` directly in PowerShell (`Move-Item` / `mv` / `mi` still work as usual)
if (Test-Path Alias:move) { Remove-Item Alias:move -Force -ErrorAction SilentlyContinue }
$MarkerEnd
"@

    $ProfilePaths = @($PROFILE)
    # Also update PowerShell 7 / Windows PowerShell profile path if distinct
    $DocsDir = [Environment]::GetFolderPath("MyDocuments")
    if ($DocsDir) {
        $Ps5Profile = Join-Path $DocsDir "WindowsPowerShell\Microsoft.PowerShell_profile.ps1"
        $Ps7Profile = Join-Path $DocsDir "PowerShell\Microsoft.PowerShell_profile.ps1"
        foreach ($p in @($Ps5Profile, $Ps7Profile)) {
            if ($p -and ($ProfilePaths -notcontains $p)) {
                $ProfilePaths += $p
            }
        }
    }

    foreach ($ProfilePath in $ProfilePaths) {
        if (-not $ProfilePath) { continue }
        try {
            $ProfileDir = Split-Path -Parent $ProfilePath
            if ($ProfileDir -and -not (Test-Path $ProfileDir)) {
                New-Item -ItemType Directory -Path $ProfileDir -Force | Out-Null
            }
            $Existing = if (Test-Path $ProfilePath) { Get-Content -Path $ProfilePath -Raw -ErrorAction SilentlyContinue } else { "" }
            if (-not $Existing -or -not $Existing.Contains($MarkerStart)) {
                Add-Content -Path $ProfilePath -Value $ProfileSnippet -Encoding UTF8
            }
        } catch {
            # Ignore if a specific profile path is not writable
        }
    }

    Write-Host ""
    Write-Host "Move installed successfully to: $InstallDir" -ForegroundColor Green
    Write-Host "PowerShell alias 'move -> Move-Item' has been safely unmasked (Move-Item / mv still work)." -ForegroundColor Cyan
    Write-Host ""
    Write-Host "You can now run right away:" -ForegroundColor Yellow
    Write-Host "  move doctor"
    Write-Host "  move scan --tui"
    Write-Host "  move restore"
    Write-Host "(In legacy CMD, use 'move-env' or 'move.exe'.)" -ForegroundColor DarkGray
} finally {
    Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
