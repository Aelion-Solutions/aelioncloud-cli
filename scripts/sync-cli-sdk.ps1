param(
    [string]$Repo,
    [string]$Ref,
    [string]$SourcePath = "shared/sdk/cli",
    [switch]$Worktree,
    [switch]$Build,
    [switch]$KeepTemp,
    [string]$MetadataFile = "schemas/cli-sdk/source.json",
    [string]$ReportFile
)

$ErrorActionPreference = 'Stop'

function Write-Step {
    param([string]$Message)
    Write-Host "[sync-cli-sdk] $Message"
}

function Get-SchemaSnapshot {
    param([string]$Directory)

    $snapshot = @{}
    if (-not (Test-Path $Directory)) {
        return $snapshot
    }

    foreach ($file in Get-ChildItem -Path $Directory -Filter '*.schema.json' -File) {
        $snapshot[$file.Name] = @{
            Path = $file.FullName
            Hash = (Get-FileHash -Path $file.FullName -Algorithm SHA256).Hash
        }
    }

    return $snapshot
}

function New-ReportText {
    param(
        [string]$RepoValue,
        [string]$RefValue,
        [string]$ResolvedRefValue,
        [string]$SourcePathValue,
        [string[]]$Added,
        [string[]]$Changed,
        [string[]]$Removed,
        [string[]]$Unchanged
    )

    $lines = @(
        '# CLI SDK Schema Sync Report',
        '',
        "- Repo: $RepoValue",
        "- Ref: $RefValue",
        "- Resolved ref: $ResolvedRefValue",
        "- Source path: $SourcePathValue",
        ''
    )

    foreach ($section in @(
        @{ Title = 'Added'; Items = $Added },
        @{ Title = 'Changed'; Items = $Changed },
        @{ Title = 'Removed'; Items = $Removed },
        @{ Title = 'Unchanged'; Items = $Unchanged }
    )) {
        $lines += "## $($section.Title)"
        $lines += ''
        if ($section.Items.Count -eq 0) {
            $lines += '_None._'
        } else {
            foreach ($item in $section.Items) {
                $lines += "- $item"
            }
        }
        $lines += ''
    }

    return ($lines -join [Environment]::NewLine) + [Environment]::NewLine
}

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Resolve-Path (Join-Path $scriptDir '..')
$schemaDir = Join-Path $repoRoot 'schemas/cli-sdk'
$reportPath = if ($ReportFile) { Join-Path $repoRoot $ReportFile } else { $null }

if (-not $Repo) {
    if ($env:AELION_CLOUD_REPO) {
        $Repo = $env:AELION_CLOUD_REPO
    } else {
        throw 'Missing -Repo. Pass a git clone URL or local path, or set AELION_CLOUD_REPO.'
    }
}

if ($Worktree -and $Ref) {
    throw 'Do not combine -Worktree with -Ref. Worktree mode always uses the current local working tree.'
}

if (-not $Worktree -and -not $Ref) {
    Write-Warning 'No -Ref was provided. The sync metadata will record HEAD. For committed schema updates, prefer a pinned tag or commit SHA.'
}

New-Item -ItemType Directory -Force -Path $schemaDir | Out-Null
$beforeSnapshot = Get-SchemaSnapshot -Directory $schemaDir

$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("aelion-cli-sdk-" + [System.Guid]::NewGuid().ToString('N'))

$sourceDir = $null
$resolvedRef = $null
$refValue = $null
$repoMetadataValue = $Repo

try {
    if ($Worktree) {
        $sourceRepoRoot = (Resolve-Path $Repo).Path
        $sourceDir = Join-Path $sourceRepoRoot $SourcePath
        if (-not (Test-Path $sourceDir)) {
            throw "Schema source path not found in worktree repo: $SourcePath"
        }

        Write-Step "Using worktree source from $sourceRepoRoot"
        $resolvedRef = (git -C $sourceRepoRoot rev-parse HEAD).Trim()
        $refValue = 'WORKTREE'
        $repoMetadataValue = $sourceRepoRoot
    } else {
        Write-Step "Cloning $Repo"
        git clone --quiet $Repo $tempDir | Out-Null

        if ($Ref) {
            Write-Step "Checking out ref $Ref"
            Push-Location $tempDir
            try {
                git checkout --quiet $Ref
            } finally {
                Pop-Location
            }
        }

        $sourceDir = Join-Path $tempDir $SourcePath
        if (-not (Test-Path $sourceDir)) {
            throw "Schema source path not found in cloned repo: $SourcePath"
        }

        $resolvedRef = (git -C $tempDir rev-parse HEAD).Trim()
        $refValue = if ($Ref) { $Ref } else { 'HEAD' }
    }

    $schemaFiles = Get-ChildItem -Path $sourceDir -Filter '*.schema.json' -File
    if (-not $schemaFiles) {
        throw "No schema files found in $SourcePath"
    }

    $sourceSnapshot = @{}
    foreach ($file in $schemaFiles) {
        $sourceSnapshot[$file.Name] = @{
            Path = $file.FullName
            Hash = (Get-FileHash -Path $file.FullName -Algorithm SHA256).Hash
        }
    }

    $added = New-Object System.Collections.Generic.List[string]
    $changed = New-Object System.Collections.Generic.List[string]
    $removed = New-Object System.Collections.Generic.List[string]
    $unchanged = New-Object System.Collections.Generic.List[string]

    foreach ($name in ($sourceSnapshot.Keys | Sort-Object)) {
        if (-not $beforeSnapshot.ContainsKey($name)) {
            $added.Add($name)
        } elseif ($beforeSnapshot[$name].Hash -ne $sourceSnapshot[$name].Hash) {
            $changed.Add($name)
        } else {
            $unchanged.Add($name)
        }
    }

    foreach ($name in ($beforeSnapshot.Keys | Sort-Object)) {
        if (-not $sourceSnapshot.ContainsKey($name)) {
            $removed.Add($name)
        }
    }

    Write-Step "Copying schema snapshots into $schemaDir"
    foreach ($name in $removed) {
        Remove-Item -Path $beforeSnapshot[$name].Path -Force
    }

    foreach ($name in $sourceSnapshot.Keys) {
        if ($added.Contains($name) -or $changed.Contains($name)) {
            Copy-Item -Path $sourceSnapshot[$name].Path -Destination (Join-Path $schemaDir $name) -Force
        }
    }

    $metadata = [ordered]@{
        repo = $repoMetadataValue
        ref = $refValue
        resolvedRef = $resolvedRef
        sourcePath = $SourcePath
        syncedAtUtc = [DateTime]::UtcNow.ToString('o')
    } | ConvertTo-Json

    Set-Content -Path (Join-Path $repoRoot $MetadataFile) -Value ($metadata + [Environment]::NewLine)
    Write-Step ("Summary: +{0} ~{1} -{2} ={3}" -f $added.Count, $changed.Count, $removed.Count, $unchanged.Count)

    if ($reportPath) {
        $reportDir = Split-Path -Parent $reportPath
        if ($reportDir) {
            New-Item -ItemType Directory -Force -Path $reportDir | Out-Null
        }

        $reportText = New-ReportText -RepoValue $repoMetadataValue -RefValue $refValue -ResolvedRefValue $resolvedRef -SourcePathValue $SourcePath -Added $added.ToArray() -Changed $changed.ToArray() -Removed $removed.ToArray() -Unchanged $unchanged.ToArray()
        Set-Content -Path $reportPath -Value $reportText
        Write-Step "Wrote sync report to $ReportFile"
    }

    Write-Step "Schema sync complete"

    if ($Build) {
        Write-Step 'Running cargo build'
        Push-Location $repoRoot
        try {
            cargo build
        } finally {
            Pop-Location
        }
    }
}
finally {
    if (-not $KeepTemp -and (Test-Path $tempDir)) {
        Remove-Item -Path $tempDir -Recurse -Force
    }
}