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
    # .NET instead of Get-FileHash and Expand-Archive: on GitHub's runners those
    # cmdlets can be missing when Windows PowerShell is started from PowerShell 7.
    $stream = [IO.File]::OpenRead((Resolve-Path $ZipPath))
    try { $hash = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($stream)) -replace '-' }
    finally { $stream.Dispose() }
    if ($hash -ne $sha256) {
        throw "Checksum mismatch for $ZipPath. Not using this file."
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory((Resolve-Path $ZipPath), (Join-Path $work 'out'))
    Copy-Item (Join-Path $work 'out\ludusavi.exe') $target -Force
    Write-Output "Ludusavi $version is ready."
}
finally {
    Remove-Item $work -Recurse -Force
}