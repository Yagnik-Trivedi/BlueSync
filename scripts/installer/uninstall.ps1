# Removes BlueSync for the current user. Remembered devices in %APPDATA%\BlueSync are kept.
$dir = Join-Path $env:LOCALAPPDATA 'Programs\BlueSync'
if (Get-Process bluesync, bluesync-receiver -ErrorAction SilentlyContinue) {
    Write-Host 'BlueSync is running. Close it first, then uninstall again.'
    Start-Sleep 5
    exit 1
}
$menu = [Environment]::GetFolderPath('Programs')
Remove-Item (Join-Path $menu 'BlueSync.lnk'), (Join-Path $menu 'BlueSync receiver.lnk') -ErrorAction SilentlyContinue
foreach ($f in 'bluesync.exe', 'bluesync-receiver.exe', 'BlueSync.apk', 'QUICKSTART.txt', 'uninstall.ps1') {
    Remove-Item (Join-Path $dir $f) -ErrorAction SilentlyContinue
}
# Only if nothing else was put there
if ((Test-Path $dir) -and -not (Get-ChildItem $dir -Force)) { Remove-Item $dir }
Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' BlueSync -ErrorAction SilentlyContinue
Remove-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BlueSync' -ErrorAction SilentlyContinue
