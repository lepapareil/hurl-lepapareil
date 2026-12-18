Set-StrictMode -Version latest
$ErrorActionPreference = 'Stop'

$target = Resolve-Path "$PSScriptRoot\..\..\packages\hurlui\target"
$binary = "$target\release\hurlui.exe"
$info = & $binary --version
if ($LASTEXITCODE -or $info -notmatch '^hurlui (\S+)$') { throw "Cannot determine Hurl UI version" }
$version = $Matches[1]
New-Item -ItemType Directory -Force -Path "$target\upload" | Out-Null
Compress-Archive -Path $binary, "$PSScriptRoot\..\..\LICENSE" -DestinationPath "$target\upload\hurlui-$version-x86_64-pc-windows-msvc.zip" -Force

if (-not (Get-Command makensis -ErrorAction SilentlyContinue)) {
    choco install --confirm --no-progress nsis
    if ($LASTEXITCODE) { throw "Cannot install NSIS" }
    $env:Path = "C:\Program Files (x86)\NSIS;$env:Path"
}
Push-Location $target
try {
    makensis.exe /NOCD /V2 "/DVERSION=$version" "$PSScriptRoot\..\windows\hurlui.nsi"
    if ($LASTEXITCODE) { throw "Cannot create Hurl UI installer" }
} finally {
    Pop-Location
}
