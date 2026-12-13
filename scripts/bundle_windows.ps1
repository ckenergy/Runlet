$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$DistDir = Join-Path $RootDir "dist\Runlet-windows-x64"

Write-Host "[1/3] Building release binary for Windows..."
Set-Location $RootDir
cargo build --release

Write-Host "[2/3] Packaging into $DistDir..."
if (Test-Path $DistDir) { Remove-Item -Recurse -Force $DistDir }
New-Item -ItemType Directory -Path $DistDir | Out-Null
Copy-Item (Join-Path $RootDir "target\release\runlet.exe") (Join-Path $DistDir "runlet.exe")

Write-Host "[3/3] Done!"
$Size = (Get-Item (Join-Path $DistDir "runlet.exe")).Length / 1MB
Write-Host ("  Built: {0} ({1:N1} MB)" -f (Join-Path $DistDir "runlet.exe"), $Size)
Write-Host "  Tip: Add $DistDir to your User PATH to run 'runlet .' from PowerShell / Terminal."
