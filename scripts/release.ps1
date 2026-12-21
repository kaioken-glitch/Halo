param(
[Parameter(Mandatory = $true)]
[string]$Version,
[string]$OutDir = ".\release\Halo",
[switch]$Zip,
[switch]$Tag,
[switch]$Push
)

$ErrorActionPreference = "Stop"

cargo build --release

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
Copy-Item ".\target\release\halo.exe", ".\target\release\lb-server.exe" -Destination $OutDir -Force

foreach ($tool in @("yt-dlp.exe", "deno.exe")) {
if (Test-Path ".\$tool") {
    Copy-Item ".\$tool" -Destination $OutDir -Force
}
}

if (Test-Path ".\.env") {
Copy-Item ".\.env" -Destination $OutDir -Force
}

if ($Zip) {
$zipPath = ".\release\Halo-$Version-windows-x64.zip"
Compress-Archive -Path "$OutDir\halo.exe", "$OutDir\lb-server.exe", "$OutDir\yt-dlp.exe" -DestinationPath $zipPath -Force
Write-Host "Created zip: $zipPath"
}

if ($Tag) {
git tag -a $Version -m "Halo $Version"
Write-Host "Tagged: $Version"
if ($Push) {
    git push origin HEAD
    git push origin $Version
}
}

Write-Host "Staged release files to: $OutDir"
