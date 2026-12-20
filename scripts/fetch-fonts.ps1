[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
New-Item -ItemType Directory -Force assets\fonts | Out-Null
$zip = "$env:TEMP\Inter-4.0.zip"
$tmp = "$env:TEMP\inter-extract"
Invoke-WebRequest "https://github.com/rsms/inter/releases/download/v4.0/Inter-4.0.zip" -OutFile $zip
Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
Expand-Archive $zip $tmp
foreach ($n in "Inter-Regular","Inter-Medium","Inter-SemiBold","Inter-Bold","InterDisplay-SemiBold","InterDisplay-Bold") {
    $f = Get-ChildItem $tmp -Recurse -Filter "$n.ttf" | Select-Object -First 1
    if ($f) { Copy-Item $f.FullName assets\fonts\ } else { Write-Host "missing: $n" }
}
$l = Get-ChildItem $tmp -Recurse -Filter "LICENSE*" | Select-Object -First 1
if ($l) { Copy-Item $l.FullName assets\fonts\Inter-LICENSE.txt }
Get-ChildItem assets\fonts
