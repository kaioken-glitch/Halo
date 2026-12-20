# Usage: .\scripts\dev.ps1 server   |   .\scripts\dev.ps1 app
param([ValidateSet("server","app")][string]$Target = "app")
if (Test-Path .env) {
    Get-Content .env | ForEach-Object {
        if ($_ -match '^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*?)\s*$' -and -not $_.TrimStart().StartsWith('#')) {
            if ($matches[2] -ne '') { Set-Item -Path "Env:$($matches[1])" -Value $matches[2] }
        }
    }
}
if (-not $env:YT_DLP) { $env:YT_DLP = Join-Path $PWD "yt-dlp.exe" }
if ($Target -eq "server") { cargo run --release -p lb-server } else { cargo run --release -p halo }
