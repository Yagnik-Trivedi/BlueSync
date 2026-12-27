# Installs BlueSync for the current user only: no admin rights needed.
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\BlueSync'
$files = 'bluesync.exe', 'bluesync-receiver.exe', 'BlueSync.apk', 'QUICKSTART.txt', 'uninstall.ps1'

if (Get-Process bluesync, bluesync-receiver -ErrorAction SilentlyContinue) {
    Write-Host 'BlueSync is running. Close it first, then run Install.cmd again.'
    exit 1
}
New-Item -ItemType Directory -Force $dir | Out-Null
foreach ($f in $files) {
    $from = Join-Path $PSScriptRoot $f
    if (Test-Path $from) { Copy-Item $from $dir -Force }
}

$shell = New-Object -ComObject WScript.Shell
$menu = [Environment]::GetFolderPath('Programs')
foreach ($s in @(@('BlueSync', 'bluesync.exe'), @('BlueSync receiver', 'bluesync-receiver.exe'))) {
    $lnk = $shell.CreateShortcut((Join-Path $menu "$($s[0]).lnk"))
    $lnk.TargetPath = Join-Path $dir $s[1]
    $lnk.WorkingDirectory = $dir
    $lnk.Save()
}

# So that it shows up in Settings > Apps
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BlueSync'
New-Item $key -Force | Out-Null
$values = @{
    DisplayName     = 'BlueSync'
    DisplayIcon     = Join-Path $dir 'bluesync.exe'
    InstallLocation = $dir
    UninstallString = 'powershell -NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $dir 'uninstall.ps1') + '"'
}
foreach ($n in $values.Keys) { Set-ItemProperty $key $n $values[$n] }
Set-ItemProperty $key NoModify 1 -Type DWord
Set-ItemProperty $key NoRepair 1 -Type DWord
Write-Host 'Installed. Find BlueSync in the Start menu.'
