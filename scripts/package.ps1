# Builds dist\BlueSync-win64.zip: the app, the desktop receiver, the Android app, a
# per-user installer and a quick start text. Also works unzipped, without installing.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$build = Join-Path $root 'target\package'
$stage = Join-Path $root 'dist\BlueSync'

# Static C runtime: other PCs may not have the Visual C++ runtime installed.
$oldFlags = $env:RUSTFLAGS
$env:RUSTFLAGS = '-C target-feature=+crt-static'
try {
    cargo build --release -p ui -p receiver --manifest-path (Join-Path $root 'Cargo.toml') --target-dir $build
    if ($LASTEXITCODE -ne 0) { throw 'build failed' }
} finally {
    $env:RUSTFLAGS = $oldFlags
}

# The phone page offers BlueSync.apk when it lies next to bluesync.exe.
$apk = $null
if (Test-Path (Join-Path $root 'android\local.properties')) {
    $studioJava = Join-Path $env:ProgramFiles 'Android\Android Studio\jbr'
    if (Test-Path $studioJava) { $env:JAVA_HOME = $studioJava }
    & (Join-Path $root 'android\gradlew.bat') -p (Join-Path $root 'android') -q assembleRelease
    if ($LASTEXITCODE -ne 0) { throw 'Android build failed' }
    $apk = Join-Path $root 'android\app\build\outputs\apk\release\app-release.apk'
} else {
    Write-Host 'No android\local.properties (sdk.dir=...): packaging without the Android app'
}

New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item (Join-Path $build 'release\bluesync.exe') $stage -Force
Copy-Item (Join-Path $build 'release\receiver.exe') (Join-Path $stage 'bluesync-receiver.exe') -Force
# Signed only if you own a code signing certificate: set BLUESYNC_CERT to its thumbprint.
if ($env:BLUESYNC_CERT) {
    $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" | Select-Object -Last 1
    & $signtool sign /sha1 $env:BLUESYNC_CERT /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 (Join-Path $stage 'bluesync.exe') (Join-Path $stage 'bluesync-receiver.exe')
    if ($LASTEXITCODE -ne 0) { throw 'signing failed' }
}
if ($apk) { Copy-Item $apk (Join-Path $stage 'BlueSync.apk') -Force }
Copy-Item (Join-Path $PSScriptRoot 'installer\*') $stage -Force
@'
BlueSync - quick start

Run Install.cmd to add BlueSync to the Start menu (no admin rights needed), or
just run bluesync.exe from this folder.

Windows may warn about an unknown publisher (the app is not signed):
More info > Run anyway. When the firewall asks, allow private AND public networks.

The first start opens Home: the four things BlueSync can do, and a short guide
with pictures for each.

EARPHONE MODE (up to 5 Bluetooth devices, laptop silent)
1. Connect the Bluetooth devices in Windows.
2. Run bluesync.exe, choose Earphones, press "Use it" below each device, press Start.
3. Press "Test clicks" and use - and + until you hear one click,
   or hold the devices to the laptop mic and press "Align with the mic".

THEATER MODE (phones and other computers, plus the laptop speakers)
1. Put the phones on the same Wi-Fi as the laptop (any router or hotspot).
   Only devices with the room code shown in the app can join; the QR code has it.
2. Choose Theater, press Start, scan the QR code on each phone, tap Start there.
   Keep the page open and the screen on. On Android, "Get the app" on that page
   installs the app, which also plays with the screen off.
3. For the laptop speakers too: install VB-CABLE (https://vb-audio.com/Cable/,
   donationware), capture from "CABLE Input" and press "Use it" below the speakers.
To show the laptop's screen too: "Show my screen on the phones". Everyone with the
room code sees it; use it only on a Wi-Fi you trust.
Messages: type one in the app or on a phone; it pops up on every device.
Another Windows PC can run bluesync-receiver.exe (it asks for the room code), or open the same page.

SCREEN SHARING (two Windows PCs on the same Wi-Fi)
On both: open BlueSync, go to "Share screen". The PC to be seen presses "Share my
screen" and shows an address and a code; enter them on the other PC. The person at
the shared PC decides whether to allow it, and can press Stop at any time.
Allow only people you know.

FROM ANYWHERE (another network, mobile data)
Install Tailscale (https://tailscale.com/download, free for personal use) on the PC
and the phone, same account. In BlueSync: "Share screen", switch on "Let my paired
phones use this PC", scan the QR code, and allow the phone once on the PC.
To use an Android phone from the PC: in the Android app open "My PC from anywhere",
enter the PC's address and press "Let the PC control this phone".
Shared folder: on "Share screen" press "Share a folder". Paired phones and PCs can open,
save and add files there, but not change or delete any.

ONLINE ROOM (anyone, anywhere, with only a browser)
Go to "Online room" and press "Open a room". The first time, press "Install cloudflared"
(free, no account). Send the link, or let people scan the QR code. They hear what this
PC plays about 3 seconds later, can chat and ask for songs. Everything this PC plays is
sent, calls too; your screen only if you press "Show my screen".
To join with only the 6-digit code: open ntfy.sh/bluesync-CODE in a browser, or type
the code in BlueSync on another PC.
An Android phone can host a room too (Android 10+), without a PC: in the Android app
open "Host an online room". At most 10 guests, about 6 seconds later, sound only.

Press Stop or close the app to get your normal sound back. If the app was
killed, open it once more: it restores the sound settings at start.
'@ | Set-Content (Join-Path $stage 'QUICKSTART.txt') -Encoding ascii

$zip = Join-Path $root 'dist\BlueSync-win64.zip'
Compress-Archive -Path $stage -DestinationPath $zip -Force
Write-Host "Created $zip"
