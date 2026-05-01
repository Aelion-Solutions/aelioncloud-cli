$ErrorActionPreference = 'Stop'

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Resolve-Path (Join-Path $scriptDir '..')
$schemaDir = Join-Path $repoRoot 'schemas/cli-sdk'
$metadataPath = Join-Path $schemaDir 'source.json'

$requiredSchemas = @(
    'CliApiErrorEnvelope.schema.json',
    'CliLoginRequest.schema.json',
    'CliLoginResponse.schema.json',
    'CliUser.schema.json',
    'CliServer.schema.json',
    'CliNode.schema.json',
    'CliNodeHealth.schema.json',
    'CliPublicHealth.schema.json',
    'CliDetailedHealth.schema.json'
)

if (-not (Test-Path $schemaDir)) {
    throw "Schema directory missing: $schemaDir"
}

foreach ($schemaFile in $requiredSchemas) {
    $schemaPath = Join-Path $schemaDir $schemaFile
    if (-not (Test-Path $schemaPath)) {
        throw "Required CLI SDK schema missing: $schemaPath"
    }
}

if (-not (Test-Path $metadataPath)) {
    throw "CLI SDK metadata missing: $metadataPath"
}

$metadata = Get-Content $metadataPath -Raw | ConvertFrom-Json

if (-not $metadata.repo) {
    throw 'CLI SDK metadata is missing the repo field.'
}

if (-not $metadata.sourcePath) {
    throw 'CLI SDK metadata is missing the sourcePath field.'
}

if (-not $metadata.resolvedRef -or $metadata.resolvedRef -notmatch '^[0-9a-f]{40}$') {
    throw 'CLI SDK metadata must contain a 40-character resolvedRef commit SHA.'
}

if (-not $metadata.ref) {
    throw 'CLI SDK metadata is missing the ref field.'
}

if ($metadata.ref -in @('HEAD', 'WORKTREE')) {
    throw 'CLI SDK metadata uses ref=HEAD or ref=WORKTREE. Re-sync with an explicit tag or commit SHA before committing.'
}

Write-Host '[validate-cli-sdk] Vendored CLI SDK schemas and metadata look valid.'