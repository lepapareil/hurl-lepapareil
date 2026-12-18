Set-StrictMode -Version latest
$ErrorActionPreference = 'Stop'

powershell write-host -foregroundcolor Cyan "----- install windows64 installer -----"

$actual_dir=(Get-Location).Path
$project_root_path=(Resolve-Path -LiteralPath $PSScriptRoot\..\..).path

# install windows64 installer
$package_dir="$project_root_path\target\win-package"
$installer = Get-Item "$package_dir\*installer.exe"
$process = Start-Process -FilePath $installer.FullName -ArgumentList '/S' -Wait -PassThru
if ($process.ExitCode) { Throw "Installer failed: $($process.ExitCode)" }

# refresh env
$registry_user_path=(Get-ItemProperty -Path 'HKCU:\Environment').Path
$registry_machine_path=(Get-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').Path
$env:Path = "$registry_user_path;$registry_machine_path"
sleep 10


# hurl infos
foreach ($program in 'hurl', 'hurlfmt') {
    & "$env:ProgramFiles\hurl\$program.exe" --version | Out-Host
    if ($LASTEXITCODE) { Throw "Installed $program failed to start" }
}

cd $actual_dir

