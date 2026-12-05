$inputFile = Join-Path $PSScriptRoot "bleedroute-release.jks"
$outputFile = Join-Path $PSScriptRoot "bleedroute-release.base64"

[Convert]::ToBase64String([IO.File]::ReadAllBytes($inputFile)) |
    Set-Content -Path $outputFile -NoNewline