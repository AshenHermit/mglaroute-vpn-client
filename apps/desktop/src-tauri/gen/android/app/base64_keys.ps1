$filePath = Join-Path -Path $PSScriptRoot -ChildPath "mglaroute-release.jks"
$fileBytes = [System.IO.File]::ReadAllBytes($filePath)
$base64 = [Convert]::ToBase64String($fileBytes)
echo $base64