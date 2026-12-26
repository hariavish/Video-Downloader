# Run on WINDOWS: right-click -> "Run with PowerShell"  (or: powershell -ExecutionPolicy Bypass -File make_zip.ps1)
# Creates Grabber-Mac.zip (source + Mac build script, without Windows-only junk) ready to copy to a Mac.
$ErrorActionPreference = "Stop"

$macDir = $PSScriptRoot                                   # ...\Fixed\Mac
$fixed  = Split-Path -Parent $macDir                      # ...\Fixed
$winSrc = Join-Path $fixed "Grabber\windows"
if (-not (Test-Path (Join-Path $winSrc "server.ts"))) { throw "Cannot find $winSrc\server.ts" }

$tmp   = Join-Path $env:TEMP "Grabber_Mac_Pack"
$stage = Join-Path $tmp "Grabber-Mac"
if (Test-Path $tmp) { Remove-Item $tmp -Recurse -Force }
New-Item -ItemType Directory -Path $stage | Out-Null

# source code (no node_modules, no Windows exe/dll/installer, index.html is rebuilt on the Mac)
robocopy $winSrc (Join-Path $stage "windows") /E /XD node_modules Output /XF Grabber.exe WebView2Loader.dll build.bat installer.iss index.html /NFL /NDL /NJH /NJS | Out-Null
# mac scripts
robocopy $macDir (Join-Path $stage "Mac") /E /XD build_work output /XF *.zip /NFL /NDL /NJH /NJS | Out-Null

$zip = Join-Path $macDir "Grabber-Mac.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
# tar.exe (built into Windows 10/11) writes a zip with correct forward-slash paths for macOS
tar.exe -a -c -f $zip -C $tmp "Grabber-Mac"
Remove-Item $tmp -Recurse -Force

Write-Host ""
Write-Host "Created: $zip" -ForegroundColor Green
Write-Host "Copy this zip to your Mac and follow MAC_BUILD_STEPS.md"
