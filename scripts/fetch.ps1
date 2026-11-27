$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$dest = Join-Path $root 'vendor/downloads'
New-Item -Type Directory -Force $dest | Out-Null
foreach ($source in (Get-Content -Raw "$PSScriptRoot/sources.json" | ConvertFrom-Json)) {
    $file = Join-Path $dest $source.file
    $algorithm = if ($source.sha512) { 'SHA512' } else { 'SHA256' }
    $digest = $source.$algorithm
    if ((Test-Path $file) -and (Get-FileHash $file -Algorithm $algorithm).Hash -eq $digest) { continue }
    $partial = "$file.$PID.part"
    try {
        & curl.exe --fail --location --silent --show-error --retry 2 --max-time 600 --output $partial $source.url
        if ($LASTEXITCODE) { throw "Download failed for $($source.file)" }
        if ((Get-FileHash $partial -Algorithm $algorithm).Hash -ne $digest) { throw "Checksum mismatch for $($source.file)" }
        Move-Item -LiteralPath $partial -Destination $file -Force
    } finally {
        if (Test-Path $partial) { Remove-Item -LiteralPath $partial }
    }
}
