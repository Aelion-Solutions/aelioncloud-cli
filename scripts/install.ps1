<#
.SYNOPSIS
    Official installer for Aelion Cloud CLI (aecli) on Windows.

.DESCRIPTION
    Downloads the release archive and SHA256SUMS.txt from GitHub Releases,
    strictly verifies the SHA256 digest before extracting, safely extracts
    aecli.exe (defending against zip-slip path traversal), installs it to
    %LOCALAPPDATA%\Programs\aecli (or -InstallDir / $env:AECLI_INSTALL_DIR),
    and adds the install directory to the User PATH.

.EXAMPLE
    irm https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.ps1 | iex

.EXAMPLE
    $env:AECLI_VERSION = "v0.1.42"
    irm https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.ps1 | iex
#>
[CmdletBinding()]
param(
    [string]$Version = $env:AECLI_VERSION,
    [string]$InstallDir = $env:AECLI_INSTALL_DIR,
    [switch]$NoPathUpdate
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Ensure TLS 1.2+ on Windows PowerShell 5.1
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
    # Ignore on newer runtimes where TLS is OS-managed
}

$Repo = if ($env:AECLI_REPO) { $env:AECLI_REPO } else { 'Aelion-Solutions/aelioncloud-cli' }
$GitHubApi = if ($env:AECLI_GITHUB_API) { $env:AECLI_GITHUB_API.TrimEnd('/') } else { 'https://api.github.com' }
$DownloadBase = if ($env:AECLI_DOWNLOAD_BASE) { $env:AECLI_DOWNLOAD_BASE.TrimEnd('/') } else { "https://github.com/$Repo/releases/download" }

function Get-AecliPlatform {
    $arch = $null
    try {
        $arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    } catch {
        $arch = $env:PROCESSOR_ARCHITECTURE
    }

    switch ($arch.ToUpperInvariant()) {
        'X64'   { return 'windows-x64' }
        'AMD64' { return 'windows-x64' }
        default {
            throw "Unsupported Windows architecture '$arch'. Prebuilt Windows binaries currently target windows-x64."
        }
    }
}

function Resolve-AecliTag {
    param([string]$RequestedVersion)

    $raw = $RequestedVersion
    if ([string]::IsNullOrWhiteSpace($raw)) {
        $headers = @{
            'User-Agent'           = 'aecli-installer'
            'Accept'               = 'application/vnd.github+json'
            'X-GitHub-Api-Version' = '2022-11-28'
        }
        $release = Invoke-RestMethod -Uri "$GitHubApi/repos/$Repo/releases/latest" -Headers $headers -UseBasicParsing
        $raw = $release.tag_name
        if ([string]::IsNullOrWhiteSpace($raw)) {
            throw 'Failed to determine latest release tag from GitHub API.'
        }
    }

    $trimmed = $raw.Trim()
    $tag = if ($trimmed.StartsWith('v')) { $trimmed } else { "v$trimmed" }
    if ($tag -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z._-]+)?$') {
        throw "Invalid release tag '$tag'."
    }
    return $tag
}

function Get-ExpectedSha256 {
    param(
        [string]$ChecksumsPath,
        [string]$ArchiveName
    )

    foreach ($rawLine in Get-Content -Path $ChecksumsPath) {
        $line = $rawLine.Trim()
        if ([string]::IsNullOrWhiteSpace($line) -or $line.StartsWith('#')) {
            continue
        }
        $parts = $line -split '\s+', 2
        if ($parts.Length -lt 2) {
            continue
        }
        $hash = $parts[0].Trim().ToLowerInvariant()
        $fileName = $parts[1].Trim()
        if ($fileName.StartsWith('*')) {
            $fileName = $fileName.Substring(1)
        }
        if ($fileName.StartsWith('./')) {
            $fileName = $fileName.Substring(2)
        }
        if ($fileName -eq $ArchiveName) {
            if ($hash -notmatch '^[0-9a-f]{64}$') {
                throw "Malformed SHA256 digest for '$ArchiveName' in SHA256SUMS.txt."
            }
            return $hash
        }
    }

    throw "Archive '$ArchiveName' was not found in SHA256SUMS.txt. Refusing unverified installation."
}

function Assert-SafeArchiveEntryPath {
    param([string]$EntryName)

    if ($EntryName.Contains([char]0)) {
        throw 'Archive rejected: entry path contains NUL character.'
    }
    $normalized = $EntryName -replace '\\', '/'
    if ($normalized.StartsWith('/')) {
        throw "Archive rejected: absolute path '$EntryName' is not permitted."
    }
    foreach ($segment in ($normalized -split '/')) {
        if ([string]::IsNullOrEmpty($segment) -or $segment -eq '.') {
            continue
        }
        if ($segment -eq '..') {
            throw "Archive rejected: path traversal detected in entry '$EntryName'."
        }
        if ($segment.Contains(':')) {
            throw "Archive rejected: drive prefix detected in entry '$EntryName'."
        }
    }
}

$Platform = Get-AecliPlatform
$Tag = Resolve-AecliTag -RequestedVersion $Version
$ArchiveName = "aecli-$Tag-$Platform.zip"

if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    if ([string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
        throw 'LOCALAPPDATA is not set. Specify -InstallDir or AECLI_INSTALL_DIR.'
    }
    $InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\aecli'
}

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("aecli-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $TempDir -Force | Out-Null

try {
    $ChecksumsUrl = "$DownloadBase/$Tag/SHA256SUMS.txt"
    $ArchiveUrl = "$DownloadBase/$Tag/$ArchiveName"
    $ChecksumsPath = Join-Path $TempDir 'SHA256SUMS.txt'
    $ArchivePath = Join-Path $TempDir $ArchiveName
    $Headers = @{ 'User-Agent' = 'aecli-installer' }

    Write-Host "Installing aecli $Tag ($Platform)..."
    Invoke-WebRequest -Uri $ChecksumsUrl -OutFile $ChecksumsPath -Headers $Headers -UseBasicParsing
    Invoke-WebRequest -Uri $ArchiveUrl -OutFile $ArchivePath -Headers $Headers -UseBasicParsing

    $ExpectedSha = Get-ExpectedSha256 -ChecksumsPath $ChecksumsPath -ArchiveName $ArchiveName
    $ActualSha = (Get-FileHash -Path $ArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($ActualSha -ne $ExpectedSha) {
        throw "SHA256 mismatch for ${ArchiveName}: expected $ExpectedSha, got $ActualSha"
    }
    Write-Host "Verified SHA256 ($ActualSha)"

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

    $TargetExe = Join-Path $InstallDir 'aecli.exe'
    $StagedExe = Join-Path $InstallDir ("aecli.exe.tmp." + $PID)
    $BackupExe = Join-Path $InstallDir 'aecli.exe.old'

    $Zip = [System.IO.Compression.ZipFile]::OpenRead($ArchivePath)
    try {
        $MatchedEntry = $null
        foreach ($entry in $Zip.Entries) {
            Assert-SafeArchiveEntryPath -EntryName $entry.FullName
            $norm = ($entry.FullName -replace '\\', '/') -replace '^\./', ''
            if ($norm -eq 'aecli.exe') {
                if ($null -ne $MatchedEntry) {
                    throw 'Archive rejected: duplicate aecli.exe entries found.'
                }
                $MatchedEntry = $entry
            }
        }
        if ($null -eq $MatchedEntry) {
            throw "Expected binary 'aecli.exe' was not found in $ArchiveName."
        }
        [System.IO.Compression.ZipFileExtensions]::ExtractToFile($MatchedEntry, $StagedExe, $true)
    } finally {
        $Zip.Dispose()
    }

    if (Test-Path -LiteralPath $BackupExe) {
        Remove-Item -LiteralPath $BackupExe -Force -ErrorAction SilentlyContinue
    }

    $HadExisting = Test-Path -LiteralPath $TargetExe
    if ($HadExisting) {
        Move-Item -LiteralPath $TargetExe -Destination $BackupExe -Force
    }
    try {
        Move-Item -LiteralPath $StagedExe -Destination $TargetExe -Force
    } catch {
        if ($HadExisting -and (Test-Path -LiteralPath $BackupExe)) {
            Move-Item -LiteralPath $BackupExe -Destination $TargetExe -Force -ErrorAction SilentlyContinue
        }
        throw
    }
    if ($HadExisting -and (Test-Path -LiteralPath $BackupExe)) {
        Remove-Item -LiteralPath $BackupExe -Force -ErrorAction SilentlyContinue
    }

    Write-Host "Installed aecli to $TargetExe"

    if (-not $NoPathUpdate) {
        $UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $NormalizedTarget = $InstallDir.TrimEnd('\')
        $ExistingEntries = @()
        if (-not [string]::IsNullOrWhiteSpace($UserPath)) {
            $ExistingEntries = $UserPath -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
        }
        $AlreadyInPath = $ExistingEntries | Where-Object { $_.TrimEnd('\').Equals($NormalizedTarget, [System.StringComparison]::OrdinalIgnoreCase) }
        if (-not $AlreadyInPath) {
            $NewUserPath = if ($ExistingEntries.Count -gt 0) { ($ExistingEntries + $InstallDir) -join ';' } else { $InstallDir }
            [Environment]::SetEnvironmentVariable('Path', $NewUserPath, 'User')
            Write-Host "Added $InstallDir to your User PATH (restart your terminal for new sessions to pick it up)."
        }

        $SessionEntries = ($env:PATH -split ';') | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
        $InSessionPath = $SessionEntries | Where-Object { $_.TrimEnd('\').Equals($NormalizedTarget, [System.StringComparison]::OrdinalIgnoreCase) }
        if (-not $InSessionPath) {
            $env:PATH = "$InstallDir;$env:PATH"
        }
    }

    try {
        $VerOut = & $TargetExe --version 2>$null
        if ($VerOut) {
            Write-Host "Verified binary: $VerOut"
        }
    } catch {
        # Best effort version check
    }
} finally {
    if (Test-Path -LiteralPath $TempDir) {
        Remove-Item -LiteralPath $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
