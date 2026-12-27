<#
.SYNOPSIS
    Official installer for Aelion Cloud CLI (aecli) on Windows.

.DESCRIPTION
    Downloads the release archive, SHA256SUMS.txt, and SHA256SUMS.txt.sig from
    GitHub Releases over HTTPS, verifies the Ed25519 signature against the
    embedded release public key, strictly verifies the SHA256 digest before
    extracting, safely extracts aecli.exe (defending against zip-slip path
    traversal and symlink entries), installs it to %LOCALAPPDATA%\Programs\aecli
    (or -InstallDir / $env:AECLI_INSTALL_DIR), and adds the install directory
    to the User PATH.

.EXAMPLE
    irm https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.ps1 | iex

.EXAMPLE
    $env:AECLI_VERSION = "v0.1.59"
    irm https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.ps1 | iex
#>
[CmdletBinding()]
param(
    [string]$Version = $env:AECLI_VERSION,
    [string]$InstallDir = $env:AECLI_INSTALL_DIR,
    [switch]$NoPathUpdate,
    [switch]$AllowUnsigned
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
if ($Repo -notmatch '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$') {
    throw "Invalid repository slug '$Repo'."
}
$GitHubApi = if ($env:AECLI_GITHUB_API) { $env:AECLI_GITHUB_API.TrimEnd('/') } else { 'https://api.github.com' }
$DownloadBase = if ($env:AECLI_DOWNLOAD_BASE) { $env:AECLI_DOWNLOAD_BASE.TrimEnd('/') } else { "https://github.com/$Repo/releases/download" }
$DefaultReleasePubkey = 'nxs46zrzWzGhUhfYgmpK3wUgBXNTp/iYLNUt0JWZmyw='
$ReleasePubkey = if ($null -ne $env:AECLI_RELEASE_PUBKEY) { $env:AECLI_RELEASE_PUBKEY } else { $DefaultReleasePubkey }
$AllowUnsignedEffective = $AllowUnsigned.IsPresent -or ($env:AECLI_ALLOW_UNSIGNED -match '^(1|true|yes)$')
$MaxBinaryBytes = 256MB
$MaxArchiveEntries = 1024
$MaxRedirects = 10

function Assert-SafeUrl {
    param([string]$Url)

    if ([string]::IsNullOrWhiteSpace($Url) -or $Url -match '[\s\x00-\x1f\x7f]') {
        throw "Invalid download URL '$Url'."
    }
    $uri = $null
    if (-not [Uri]::TryCreate($Url, [UriKind]::Absolute, [ref]$uri)) {
        throw "Invalid download URL '$Url'."
    }
    if (-not [string]::IsNullOrEmpty($uri.UserInfo) -or $uri.Authority.Contains('@')) {
        throw "Refusing URL with embedded userinfo '$Url'."
    }
    if ($uri.Scheme -eq 'https') {
        return $uri
    }
    if ($uri.Scheme -eq 'http' -and ($uri.Host -in @('localhost', '127.0.0.1', '::1', '[::1]'))) {
        return $uri
    }
    throw "Refusing insecure URL '$Url' (HTTPS is required)."
}

function Invoke-SafeHttpRequest {
    param(
        [string]$Url,
        [hashtable]$Headers,
        [string]$OutFile,
        [long]$MaxBytes = 268435456
    )

    $currentUri = Assert-SafeUrl -Url $Url
    $startedHttps = ($currentUri.Scheme -eq 'https')

    for ($hop = 0; $hop -le $MaxRedirects; $hop++) {
        $req = [System.Net.HttpWebRequest]::Create($currentUri)
        $req.Method = 'GET'
        $req.AllowAutoRedirect = $false
        $req.Timeout = 120000
        $req.ReadWriteTimeout = 120000
        foreach ($key in $Headers.Keys) {
            if ($key -eq 'User-Agent') {
                $req.UserAgent = $Headers[$key]
            } elseif ($key -eq 'Accept') {
                $req.Accept = $Headers[$key]
            } else {
                $req.Headers[$key] = $Headers[$key]
            }
        }

        $resp = $null
        try {
            $resp = [System.Net.HttpWebResponse]$req.GetResponse()
        } catch [System.Net.WebException] {
            if ($null -ne $_.Exception.Response) {
                $resp = [System.Net.HttpWebResponse]$_.Exception.Response
            } else {
                throw
            }
        }

        try {
            $code = [int]$resp.StatusCode
            if ($code -in @(301, 302, 303, 307, 308)) {
                $location = $resp.Headers['Location']
                if ([string]::IsNullOrWhiteSpace($location)) {
                    throw "Redirect response ($code) from '$currentUri' is missing a Location header."
                }
                if ($hop -eq $MaxRedirects) {
                    throw "Exceeded maximum HTTP redirects ($MaxRedirects) downloading '$Url'."
                }
                $nextUri = New-Object System.Uri($currentUri, $location)
                $nextUri = Assert-SafeUrl -Url $nextUri.AbsoluteUri
                if ($startedHttps -and $nextUri.Scheme -ne 'https') {
                    throw "Refusing HTTPS-to-HTTP redirect downgrade from '$currentUri' to '$($nextUri.AbsoluteUri)'."
                }
                $currentUri = $nextUri
                continue
            }

            if ($code -lt 200 -or $code -ge 300) {
                $err = New-Object System.Exception("HTTP $code downloading '$($currentUri.AbsoluteUri)'")
                $err.Data['StatusCode'] = $code
                throw $err
            }

            if ($resp.ContentLength -gt 0 -and $resp.ContentLength -gt $MaxBytes) {
                throw "Download rejected: '$($currentUri.AbsoluteUri)' exceeds safety limit of $MaxBytes bytes."
            }

            $respStream = $resp.GetResponseStream()
            try {
                if (-not [string]::IsNullOrWhiteSpace($OutFile)) {
                    $outStream = [System.IO.File]::Open($OutFile, [System.IO.FileMode]::Create, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
                    try {
                        $buf = New-Object byte[] 65536
                        [long]$total = 0
                        while (($read = $respStream.Read($buf, 0, $buf.Length)) -gt 0) {
                            $total += $read
                            if ($total -gt $MaxBytes) {
                                throw "Download rejected: '$($currentUri.AbsoluteUri)' exceeded safety limit of $MaxBytes bytes."
                            }
                            $outStream.Write($buf, 0, $read)
                        }
                    } finally {
                        $outStream.Dispose()
                    }
                    return $null
                } else {
                    $ms = New-Object System.IO.MemoryStream
                    try {
                        $buf = New-Object byte[] 65536
                        [long]$total = 0
                        while (($read = $respStream.Read($buf, 0, $buf.Length)) -gt 0) {
                            $total += $read
                            if ($total -gt $MaxBytes) {
                                throw "Download rejected: '$($currentUri.AbsoluteUri)' exceeded safety limit of $MaxBytes bytes."
                            }
                            $ms.Write($buf, 0, $read)
                        }
                        return [System.Text.Encoding]::UTF8.GetString($ms.ToArray())
                    } finally {
                        $ms.Dispose()
                    }
                }
            } finally {
                $respStream.Dispose()
            }
        } finally {
            $resp.Dispose()
        }
    }
}

function Assert-NotReparsePoint {
    param([string]$Path)

    if (-not (Test-Path -LiteralPath $Path)) {
        return
    }
    $attrs = [System.IO.File]::GetAttributes($Path)
    if (($attrs -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "Refusing unsafe reparse point / symlink path '$Path'."
    }
}

function Copy-ZipEntryBounded {
    param(
        [System.IO.Compression.ZipArchiveEntry]$Entry,
        [string]$DestinationPath,
        [long]$MaxBytes
    )

    $src = $Entry.Open()
    try {
        $dst = [System.IO.File]::Open($DestinationPath, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
        try {
            $buf = New-Object byte[] 65536
            [long]$total = 0
            while (($read = $src.Read($buf, 0, $buf.Length)) -gt 0) {
                $total += $read
                if ($total -gt $MaxBytes) {
                    throw "Archive rejected: extracted '$($Entry.FullName)' exceeded safety limit of $MaxBytes bytes."
                }
                $dst.Write($buf, 0, $read)
            }
            if ($total -le 0) {
                throw "Archive rejected: extracted '$($Entry.FullName)' is empty."
            }
            $dst.Flush($true)
        } finally {
            $dst.Dispose()
        }
    } catch {
        if (Test-Path -LiteralPath $DestinationPath) {
            Remove-Item -LiteralPath $DestinationPath -Force -ErrorAction SilentlyContinue
        }
        throw
    } finally {
        $src.Dispose()
    }
}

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
        $releaseUrl = "$GitHubApi/repos/$Repo/releases/latest"
        $headers = @{
            'User-Agent'           = 'aecli-installer'
            'Accept'               = 'application/vnd.github+json'
            'X-GitHub-Api-Version' = '2022-11-28'
        }
        $releaseJson = Invoke-SafeHttpRequest -Url $releaseUrl -Headers $headers -MaxBytes 4MB
        $release = $releaseJson | ConvertFrom-Json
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

function ConvertFrom-Ed25519PublicKey {
    param([string]$RawKey)

    if ([string]::IsNullOrWhiteSpace($RawKey) -or $RawKey.Trim().Equals('UNCONFIGURED', [System.StringComparison]::OrdinalIgnoreCase)) {
        throw 'Ed25519 release public key is empty or unconfigured. Refusing unverified installation.'
    }

    $stripped = ($RawKey -split "\r?\n" | ForEach-Object { $_.Trim() } | Where-Object { $_ -and -not $_.StartsWith('-----') }) -join ''
    if ([string]::IsNullOrWhiteSpace($stripped)) {
        throw 'Ed25519 release public key is empty. Refusing unverified installation.'
    }

    if ($stripped -match '^[0-9a-fA-F]{64}$') {
        $rawBytes = New-Object byte[] 32
        for ($i = 0; $i -lt 32; $i++) {
            $rawBytes[$i] = [Convert]::ToByte($stripped.Substring($i * 2, 2), 16)
        }
        return ,$rawBytes
    }

    $decoded = [Convert]::FromBase64String($stripped)
    if ($decoded.Length -eq 32) {
        return ,$decoded
    }
    $spkiPrefix = [byte[]](0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00)
    if ($decoded.Length -eq 44) {
        $matchesPrefix = $true
        for ($i = 0; $i -lt $spkiPrefix.Length; $i++) {
            if ($decoded[$i] -ne $spkiPrefix[$i]) {
                $matchesPrefix = $false
                break
            }
        }
        if ($matchesPrefix) {
            $keyBytes = New-Object byte[] 32
            [Array]::Copy($decoded, 12, $keyBytes, 0, 32)
            return ,$keyBytes
        }
    }

    throw "Invalid Ed25519 release public key length ($($decoded.Length) bytes; expected 32 raw or 44 SPKI DER)."
}

function ConvertFrom-Ed25519Signature {
    param([byte[]]$SigFileBytes)

    if ($SigFileBytes.Length -eq 64) {
        return ,$SigFileBytes
    }
    $text = [System.Text.Encoding]::UTF8.GetString($SigFileBytes)
    $cleaned = ($text -replace '\s+', '')
    $decoded = [Convert]::FromBase64String($cleaned)
    if ($decoded.Length -ne 64) {
        throw "Invalid Ed25519 signature length in SHA256SUMS.txt.sig ($($decoded.Length) bytes; expected 64)."
    }
    return ,$decoded
}

function Initialize-Ed25519Verifier {
    if ('AecliEd25519Verifier' -as [type]) {
        return
    }

    $csharp = @'
using System;
using System.Numerics;
using System.Security.Cryptography;

public static class AecliEd25519Verifier
{
    private static readonly BigInteger P = (BigInteger.One << 255) - 19;
    private static readonly BigInteger L = (BigInteger.One << 252) + BigInteger.Parse("27742317777372353535851937790883648493");
    private static readonly BigInteger D = Mod(new BigInteger(-121665) * ModInv(new BigInteger(121666)));
    private static readonly BigInteger I = BigInteger.ModPow(new BigInteger(2), (P - 1) >> 2, P);
    private static readonly BigInteger By = Mod(new BigInteger(4) * ModInv(new BigInteger(5)));
    private static readonly BigInteger Bx = RecoverX(By, 0);

    private struct Point
    {
        public BigInteger X, Y, Z, T;
        public Point(BigInteger x, BigInteger y, BigInteger z, BigInteger t) { X = x; Y = y; Z = z; T = t; }
    }

    private static readonly Point Identity = new Point(BigInteger.Zero, BigInteger.One, BigInteger.One, BigInteger.Zero);
    private static readonly Point BasePoint = new Point(Bx, By, BigInteger.One, Mod(Bx * By));

    private static BigInteger Mod(BigInteger a)
    {
        BigInteger r = a % P;
        return r.Sign < 0 ? r + P : r;
    }

    private static BigInteger ModInv(BigInteger a)
    {
        return BigInteger.ModPow(Mod(a), P - 2, P);
    }

    private static BigInteger RecoverX(BigInteger y, int sign)
    {
        if (y >= P) return new BigInteger(-1);
        BigInteger y2 = Mod(y * y);
        BigInteger x2 = Mod((y2 - 1) * ModInv(Mod(D * y2 + 1)));
        if (x2.IsZero)
        {
            return sign != 0 ? new BigInteger(-1) : BigInteger.Zero;
        }
        BigInteger x = BigInteger.ModPow(x2, (P + 3) >> 3, P);
        if (Mod(x * x - x2) != BigInteger.Zero)
        {
            x = Mod(x * I);
        }
        if (Mod(x * x - x2) != BigInteger.Zero)
        {
            return new BigInteger(-1);
        }
        if ((int)(x & BigInteger.One) != sign)
        {
            x = P - x;
        }
        return x;
    }

    private static BigInteger FromLittleEndian(byte[] bytes, int offset, int count)
    {
        byte[] buf = new byte[count + 1];
        Array.Copy(bytes, offset, buf, 0, count);
        buf[count] = 0;
        return new BigInteger(buf);
    }

    private static bool DecodePoint(byte[] enc, out Point pt)
    {
        pt = Identity;
        if (enc == null || enc.Length != 32) return false;
        byte[] copy = new byte[32];
        Array.Copy(enc, copy, 32);
        int sign = (copy[31] >> 7) & 1;
        copy[31] &= 0x7F;
        BigInteger y = FromLittleEndian(copy, 0, 32);
        if (y >= P) return false;
        BigInteger x = RecoverX(y, sign);
        if (x.Sign < 0) return false;
        pt = new Point(x, y, BigInteger.One, Mod(x * y));
        return true;
    }

    private static Point PointAdd(Point a, Point b)
    {
        BigInteger A = Mod((a.Y - a.X) * (b.Y - b.X));
        BigInteger B = Mod((a.Y + a.X) * (b.Y + b.X));
        BigInteger C = Mod(new BigInteger(2) * a.T * b.T * D);
        BigInteger DD = Mod(new BigInteger(2) * a.Z * b.Z);
        BigInteger E = Mod(B - A);
        BigInteger F = Mod(DD - C);
        BigInteger G = Mod(DD + C);
        BigInteger H = Mod(B + A);
        return new Point(Mod(E * F), Mod(G * H), Mod(F * G), Mod(E * H));
    }

    private static Point ScalarMul(Point p, BigInteger s)
    {
        Point q = Identity;
        Point r = p;
        while (s > BigInteger.Zero)
        {
            if ((s & BigInteger.One) == BigInteger.One)
            {
                q = PointAdd(q, r);
            }
            r = PointAdd(r, r);
            s >>= 1;
        }
        return q;
    }

    private static bool PointEqual(Point a, Point b)
    {
        return Mod(a.X * b.Z - b.X * a.Z).IsZero && Mod(a.Y * b.Z - b.Y * a.Z).IsZero;
    }

    private static bool IsSmallOrder(Point p)
    {
        return PointEqual(ScalarMul(p, new BigInteger(8)), Identity);
    }

    public static bool Verify(byte[] publicKey, byte[] message, byte[] signature)
    {
        if (publicKey == null || publicKey.Length != 32 || message == null || signature == null || signature.Length != 64)
        {
            return false;
        }

        Point A;
        if (!DecodePoint(publicKey, out A)) return false;
        if (IsSmallOrder(A)) return false;

        byte[] rBytes = new byte[32];
        Array.Copy(signature, 0, rBytes, 0, 32);
        Point R;
        if (!DecodePoint(rBytes, out R)) return false;
        if (IsSmallOrder(R)) return false;

        BigInteger S = FromLittleEndian(signature, 32, 32);
        if (S >= L) return false;

        byte[] hashInput = new byte[64 + message.Length];
        Array.Copy(rBytes, 0, hashInput, 0, 32);
        Array.Copy(publicKey, 0, hashInput, 32, 32);
        Array.Copy(message, 0, hashInput, 64, message.Length);

        byte[] digest;
        using (SHA512 sha = SHA512.Create())
        {
            digest = sha.ComputeHash(hashInput);
        }

        BigInteger k = FromLittleEndian(digest, 0, 64) % L;
        Point lhs = ScalarMul(BasePoint, S);
        Point rhs = PointAdd(R, ScalarMul(A, k));
        return PointEqual(lhs, rhs);
    }
}
'@

    Add-Type -TypeDefinition $csharp -ReferencedAssemblies System.Numerics | Out-Null
}

function Assert-Ed25519Signature {
    param(
        [string]$ChecksumsPath,
        [string]$SignaturePath,
        [string]$PublicKeyRaw
    )

    $pubBytes = ConvertFrom-Ed25519PublicKey -RawKey $PublicKeyRaw
    $sigFileBytes = [System.IO.File]::ReadAllBytes($SignaturePath)
    $sigBytes = ConvertFrom-Ed25519Signature -SigFileBytes $sigFileBytes
    $payloadBytes = [System.IO.File]::ReadAllBytes($ChecksumsPath)

    Initialize-Ed25519Verifier
    $valid = [AecliEd25519Verifier]::Verify($pubBytes, $payloadBytes, $sigBytes)
    if (-not $valid) {
        throw 'Ed25519 signature verification FAILED for SHA256SUMS.txt! Refusing tampered or untrusted release.'
    }
    Write-Host 'Verified Ed25519 signature on SHA256SUMS.txt'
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

function Assert-SafeArchiveEntry {
    param(
        [System.IO.Compression.ZipArchiveEntry]$Entry,
        [string]$DestinationRoot
    )

    $entryName = $Entry.FullName
    if ($entryName.Contains([char]0)) {
        throw 'Archive rejected: entry path contains NUL character.'
    }
    $normalized = $entryName -replace '\\', '/'
    if ($normalized.StartsWith('/')) {
        throw "Archive rejected: absolute path '$entryName' is not permitted."
    }
    foreach ($segment in ($normalized -split '/')) {
        if ([string]::IsNullOrEmpty($segment) -or $segment -eq '.') {
            continue
        }
        if ($segment -eq '..') {
            throw "Archive rejected: path traversal detected in entry '$entryName'."
        }
        if ($segment.Contains(':')) {
            throw "Archive rejected: drive prefix detected in entry '$entryName'."
        }
    }

    # Reject Unix symlink, device, FIFO, and socket entries encoded in external attributes.
    $unixMode = ($Entry.ExternalAttributes -shr 16) -band 0xFFFF
    $fileType = $unixMode -band 0xF000
    if ($fileType -in @(0xA000, 0x6000, 0x2000, 0x1000, 0xC000)) {
        throw "Archive rejected: symlink or special file entry '$entryName' is not permitted."
    }

    # Secondary defense: verify canonicalized target stays strictly inside DestinationRoot.
    $rootFull = [System.IO.Path]::GetFullPath($DestinationRoot).TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
    $candidateFull = [System.IO.Path]::GetFullPath((Join-Path $DestinationRoot $entryName))
    if (-not $candidateFull.StartsWith($rootFull, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "Archive rejected: zip-slip escape detected in entry '$entryName'."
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
if ($InstallDir.Contains(';')) {
    throw "Invalid install directory '$InstallDir': ';' is not permitted in PATH entries."
}

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("aecli-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $TempDir -Force | Out-Null
Assert-NotReparsePoint -Path $TempDir
try {
    $currentUser = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
    $acl = New-Object System.Security.AccessControl.DirectorySecurity
    $acl.SetAccessRuleProtection($true, $false)
    $rule = New-Object System.Security.AccessControl.FileSystemAccessRule(
        $currentUser,
        [System.Security.AccessControl.FileSystemRights]::FullControl,
        ([System.Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [System.Security.AccessControl.InheritanceFlags]::ObjectInherit),
        [System.Security.AccessControl.PropagationFlags]::None,
        [System.Security.AccessControl.AccessControlType]::Allow
    )
    $acl.AddAccessRule($rule)
    Set-Acl -LiteralPath $TempDir -AclObject $acl
} catch {
    # Non-Windows or restricted filesystem without NTFS ACL support
}
$StagedExe = $null

try {
    $ChecksumsUrl = "$DownloadBase/$Tag/SHA256SUMS.txt"
    $SignatureUrl = "$DownloadBase/$Tag/SHA256SUMS.txt.sig"
    $ArchiveUrl = "$DownloadBase/$Tag/$ArchiveName"
    $null = Assert-SafeUrl -Url $ChecksumsUrl
    $null = Assert-SafeUrl -Url $SignatureUrl
    $null = Assert-SafeUrl -Url $ArchiveUrl

    $ChecksumsPath = Join-Path $TempDir 'SHA256SUMS.txt'
    $SignaturePath = Join-Path $TempDir 'SHA256SUMS.txt.sig'
    $ArchivePath = Join-Path $TempDir $ArchiveName
    $Headers = @{ 'User-Agent' = 'aecli-installer' }

    Write-Host "Installing aecli $Tag ($Platform)..."
    $null = Invoke-SafeHttpRequest -Url $ChecksumsUrl -Headers $Headers -OutFile $ChecksumsPath -MaxBytes 1MB

    $SigDownloaded = $false
    try {
        $null = Invoke-SafeHttpRequest -Url $SignatureUrl -Headers $Headers -OutFile $SignaturePath -MaxBytes 16KB
        $SigDownloaded = $true
    } catch {
        $statusCode = if ($_.Exception.Data.Contains('StatusCode')) { $_.Exception.Data['StatusCode'] } else { $null }
        if (-not $AllowUnsignedEffective -or $statusCode -ne 404) {
            throw "Failed to download SHA256SUMS.txt.sig for $Tag ($($_.Exception.Message)). Refusing unsigned installation (pass -AllowUnsigned or set AECLI_ALLOW_UNSIGNED=1 to allow missing signature on HTTP 404)."
        }
        Write-Warning "SHA256SUMS.txt.sig was not found for $Tag; continuing with SHA256 verification only (-AllowUnsigned)."
    }

    if ($SigDownloaded) {
        # Forged or invalid signatures are ALWAYS rejected, even when -AllowUnsigned is passed.
        Assert-Ed25519Signature -ChecksumsPath $ChecksumsPath -SignaturePath $SignaturePath -PublicKeyRaw $ReleasePubkey
    }

    $null = Invoke-SafeHttpRequest -Url $ArchiveUrl -Headers $Headers -OutFile $ArchivePath -MaxBytes $MaxBinaryBytes

    $ExpectedSha = Get-ExpectedSha256 -ChecksumsPath $ChecksumsPath -ArchiveName $ArchiveName
    $ActualSha = (Get-FileHash -Path $ArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($ActualSha -ne $ExpectedSha) {
        throw "SHA256 mismatch for ${ArchiveName}: expected $ExpectedSha, got $ActualSha"
    }
    Write-Host "Verified SHA256 ($ActualSha)"

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    Assert-NotReparsePoint -Path $InstallDir

    $TargetExe = Join-Path $InstallDir 'aecli.exe'
    $StagedExe = Join-Path $InstallDir ("aecli.exe.tmp." + [Guid]::NewGuid().ToString('N'))
    $BackupExe = Join-Path $InstallDir ("aecli.exe.old." + [Guid]::NewGuid().ToString('N'))
    Assert-NotReparsePoint -Path $TargetExe
    Assert-NotReparsePoint -Path $StagedExe
    Assert-NotReparsePoint -Path $BackupExe

    $Zip = [System.IO.Compression.ZipFile]::OpenRead($ArchivePath)
    try {
        if ($Zip.Entries.Count -gt $MaxArchiveEntries) {
            throw "Archive rejected: entry count ($($Zip.Entries.Count)) exceeds safety limit of $MaxArchiveEntries."
        }
        $MatchedEntry = $null
        foreach ($entry in $Zip.Entries) {
            Assert-SafeArchiveEntry -Entry $entry -DestinationRoot $InstallDir
            $norm = ($entry.FullName -replace '\\', '/') -replace '^\./', ''
            if ($norm -eq 'aecli.exe') {
                if ($null -ne $MatchedEntry) {
                    throw 'Archive rejected: duplicate aecli.exe entries found.'
                }
                if ($entry.Length -le 0 -or $entry.Length -gt $MaxBinaryBytes) {
                    throw "Archive rejected: aecli.exe size ($($entry.Length) bytes) is outside allowed bounds."
                }
                $MatchedEntry = $entry
            }
        }
        if ($null -eq $MatchedEntry) {
            throw "Expected binary 'aecli.exe' was not found in $ArchiveName."
        }
        Copy-ZipEntryBounded -Entry $MatchedEntry -DestinationPath $StagedExe -MaxBytes $MaxBinaryBytes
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
        $StagedExe = $null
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
            $env:PATH = if ([string]::IsNullOrWhiteSpace($env:PATH)) { $InstallDir } else { "$env:PATH;$InstallDir" }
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
    if (-not [string]::IsNullOrWhiteSpace($StagedExe) -and (Test-Path -LiteralPath $StagedExe)) {
        Remove-Item -LiteralPath $StagedExe -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $TempDir) {
        Remove-Item -LiteralPath $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
