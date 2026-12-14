$ErrorActionPreference = "Stop"

$Repo = "paipaiio/move"
$BinName = "move.exe"
$AliasBin = "move-env.exe"
$Version = if ($env:MOVE_VERSION) { $env:MOVE_VERSION } else { "latest" }
$InstallDir = if ($env:MOVE_INSTALL_DIR) { $env:MOVE_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "Programs\move\bin" }
$AutoYes = ($env:MOVE_YES -eq "1")

$Arch = $env:PROCESSOR_ARCHITECTURE
switch ($Arch) {
    "AMD64" { $Target = "x86_64-pc-windows-msvc" }
    "ARM64" { $Target = "aarch64-pc-windows-msvc" }
    default { throw "Unsupported Windows architecture: $Arch" }
}

$Archive = "move-$Target.zip"
if ($Version -eq "latest") {
    $BaseUrl = "https://github.com/$Repo/releases/latest/download"
} else {
    $BaseUrl = "https://github.com/$Repo/releases/download/$Version"
}
$Url = "$BaseUrl/$Archive"

Write-Host "Move 安装计划:" -ForegroundColor Cyan
Write-Host "  目标平台: $Target"
Write-Host "  安装版本: $Version"
Write-Host "  安装目录: $InstallDir"
Write-Host "  将执行的操作:"
Write-Host "    1. 下载并安装 move.exe 与 move-env.exe"
Write-Host "    2. 将安装目录加入用户 PATH"
Write-Host "    3. 在 PowerShell `$PROFILE 中解除 'move -> Move-Item' 别名冲突（Move-Item / mv 照常可用）"
Write-Host ""

if (-not $AutoYes) {
    $Answer = Read-Host "确认开始安装 Move 吗？ [y/N]"
    if ($Answer -notin @("y", "Y", "yes", "YES", "Yes")) {
        Write-Host "已取消安装（未对系统做任何改动）。" -ForegroundColor Yellow
        return
    }
}

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("move-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $TmpDir -Force | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $Archive
    # Refuse to install an archive whose SHA256 does not match the release's SHA256SUMS.txt
    $SumsPath = Join-Path $TmpDir "SHA256SUMS.txt"
    Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath -UseBasicParsing
    $Expected = $null
    foreach ($Line in Get-Content -Path $SumsPath) {
        $Parts = $Line.Trim() -split "\s+", 2
        if ($Parts.Count -eq 2 -and $Parts[1].TrimStart("*") -eq $Archive) { $Expected = $Parts[0]; break }
    }
    if (-not $Expected) { throw "SHA256SUMS.txt 里没有 $Archive 的记录，已中止安装。" }

    Write-Host "Downloading $Url..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri $Url -OutFile $ZipPath -UseBasicParsing
    $Actual = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash
    if ($Actual -ne $Expected) { throw "SHA256 校验失败（预期 $Expected，实际 $Actual），已中止安装。" }
    Write-Host "✓ SHA256 校验通过" -ForegroundColor Green

    Expand-Archive -Path $ZipPath -DestinationPath $TmpDir -Force
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

    $SrcExe = Join-Path $TmpDir $BinName
    $DstExe = Join-Path $InstallDir $BinName
    $DstAlias = Join-Path $InstallDir $AliasBin

    Copy-Item -Path $SrcExe -Destination $DstExe -Force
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

    # Fix PowerShell built-in alias conflict (`move` -> `Move-Item`)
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
    Write-Host "✓ Move 已安装至: $InstallDir" -ForegroundColor Green
    Write-Host "PowerShell 别名 'move -> Move-Item' 已安全解除（Move-Item / mv 仍可正常使用）。" -ForegroundColor Cyan
    Write-Host ""
    Write-Host "现在可以直接运行：" -ForegroundColor Yellow
    Write-Host "  move doctor"
    Write-Host "  move scan --tui"
    Write-Host "  move update"
    Write-Host "(传统 CMD 窗口请使用 'move-env' 或 'move.exe'。)" -ForegroundColor DarkGray
} finally {
    Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
