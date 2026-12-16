# Puts ludusavi.exe where Tauri expects its sidecar. Run with: npm run setup
# Pass -ZipPath to use a zip you already have instead of downloading one.
param([string]$ZipPath)
$ErrorActionPreference = 'Stop'

$version = 'v0.31.0'
$sha256 = 'f47a8ad8c708f01d2eb124704973beffab205e292f5287a10fc4a101f8d68706'
$target = Join-Path $PSScriptRoot '..\src-tauri\binaries\ludusavi-x86_64-pc-windows-msvc.exe'
$work = Join-Path ([IO.Path]::GetTempPath()) "saveship-ludusavi-$PID"

New-Item -ItemType Directory -Force $work, (Split-Path $target) | Out-Null
try {
    if (-not $ZipPath) {
        $ZipPath = Join-Path $work 'ludusavi.zip'
        $url = "https://github.com/mtkennerly/ludusavi/releases/download/$version/ludusavi-$version-win64.zip"
        Invoke-WebRequest -UseBasicParsing $url -OutFile $ZipPath
    }
    if ((Get-FileHash $ZipPath -Algorithm SHA256).Hash -ne $sha256) {
        throw "Checksum mismatch for $ZipPath. Not using this file."
    }
    Expand-Archive $ZipPath (Join-Path $work 'out')
    Copy-Item (Join-Path $work 'out\ludusavi.exe') $target -Force
    Write-Output "Ludusavi $version is ready."
}
finally {
    Remove-Item $work -Recurse -Force
}