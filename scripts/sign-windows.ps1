param([Parameter(Mandatory = $true)][string]$Path)

$ErrorActionPreference = 'Stop'
try {
    $work = Join-Path $env:RUNNER_TEMP ('sign-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $work | Out-Null
    $extension = if ($Path.EndsWith('.dll', [StringComparison]::OrdinalIgnoreCase)) { '.dll' } else { '.exe' }
    $copy = Join-Path $work "unsigned$extension"
    Copy-Item -LiteralPath $Path -Destination $copy
    Import-Module ArtifactSigning -RequiredVersion 0.1.8
    $signing = @{
        Endpoint = $env:SIGNING_ENDPOINT
        CodeSigningAccountName = $env:SIGNING_ACCOUNT
        CertificateProfileName = $env:SIGNING_PROFILE
        Files = $copy
        FileDigest = 'SHA256'
        TimestampRfc3161 = 'http://timestamp.acs.microsoft.com'
        TimestampDigest = 'SHA256'
        Description = 'Code Goblins'
        DescriptionUrl = "https://github.com/$env:GITHUB_REPOSITORY"
        ExcludeEnvironmentCredential = $true
        ExcludeWorkloadIdentityCredential = $true
        ExcludeManagedIdentityCredential = $true
        ExcludeSharedTokenCacheCredential = $true
        ExcludeVisualStudioCredential = $true
        ExcludeVisualStudioCodeCredential = $true
        ExcludeAzurePowerShellCredential = $true
        ExcludeAzureDeveloperCliCredential = $true
        ExcludeInteractiveBrowserCredential = $true
    }
    Invoke-ArtifactSigning @signing
    $signature = Get-AuthenticodeSignature -FilePath $copy
    if ($signature.Status -ne 'Valid') {
        throw "$Path is not validly signed: $($signature.Status) $($signature.StatusMessage)"
    }
    $publisher = $signature.SignerCertificate.GetNameInfo('SimpleName', $false)
    if ($publisher -ne $env:SIGNING_PUBLISHER) {
        throw "$Path is signed by '$publisher', not '$env:SIGNING_PUBLISHER'"
    }
    if (-not $signature.TimeStamperCertificate) {
        throw "$Path carries no timestamp, so its signature would lapse with the certificate"
    }
    Copy-Item -LiteralPath $copy -Destination $Path -Force
    Remove-Item -LiteralPath $work -Recurse -Force
}
catch {
    Add-Content -LiteralPath $env:SIGNING_FAILURES -Value "${Path}: $_"
    throw
}
