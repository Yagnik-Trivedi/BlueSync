//! Windows platform layer: WASAPI capture/render, default device, endpoint volume/mute,
//! QPC clock, Wi-Fi band, Ctrl+C hook. All `unsafe` in the engine lives here, in screen.rs and in clip.rs.

use std::net::Ipv4Addr;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::OnceLock;

use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_EnumeratorName, PKEY_Device_FriendlyName,
};
use windows::Win32::Foundation::{E_NOTIMPL, HANDLE, RPC_E_CHANGED_MODE};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    DEVICE_STATE_ACTIVE, IAudioCaptureClient, IAudioClient, IAudioRenderClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole, eRender,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::WiFi::{
    WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
    wlan_interface_state_connected, wlan_intf_opcode_channel_number,
};
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, STGM_READ,
};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MessageBoxW, SW_SHOWNORMAL};
use windows::core::{BOOL, Error, HSTRING, PCWSTR, Result, w};

const BUFFER_100NS: i64 = 1_000_000; // 100 ms WASAPI buffer, in 100 ns units

/// Call once on every thread that touches audio. A thread already in single-threaded
/// COM (a UI thread) is fine too: the audio objects we use work in either mode.
pub fn com_init() -> Result<()> {
    // SAFETY: plain per-thread COM initialisation.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr == RPC_E_CHANGED_MODE {
        return Ok(());
    }
    hr.ok()
}

/// Call first thing on a UI thread: single-threaded COM, as the window system wants.
pub fn com_init_ui() -> Result<()> {
    // SAFETY: plain per-thread COM initialisation.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: standard COM object creation.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// `Some(id)`: that endpoint. `None`: default output, or default mic when `mic`.
fn device(id: Option<&str>, mic: bool) -> Result<IMMDevice> {
    let e = enumerator()?;
    // SAFETY: MMDevice lookups; id is copied into an HSTRING.
    unsafe {
        match id {
            Some(id) => e.GetDevice(&HSTRING::from(id)),
            None if mic => e.GetDefaultAudioEndpoint(eCapture, eConsole),
            None => e.GetDefaultAudioEndpoint(eRender, eConsole),
        }
    }
}

fn device_id(d: &IMMDevice) -> Result<String> {
    // ponytail: id buffer never CoTaskMemFree'd (a few bytes per call, rare calls)
    // SAFETY: GetId returns a valid wide string.
    unsafe { Ok(d.GetId()?.to_string().unwrap_or_default()) }
}

#[derive(Clone)]
pub struct Output {
    pub id: String,
    pub name: String,
    /// Bluetooth device, as far as Windows tells us (false when unknown).
    pub bluetooth: bool,
}

impl Output {
    /// A virtual device nobody hears (VB-CABLE, or AudioRelay's): captured without
    /// muting, enables Theater speakers.
    pub fn is_cable(&self) -> bool {
        ["CABLE Input", "Virtual Speakers for AudioRelay"]
            .iter()
            .any(|n| self.name.contains(n))
    }
}

/// Every active render endpoint, in Windows' order (numbered from 1 in the CLI).
pub fn list_outputs() -> Result<Vec<Output>> {
    // SAFETY: plain MMDevice enumeration; strings are copied before use.
    unsafe {
        let devices = enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        (0..devices.GetCount()?)
            .map(|i| {
                let d = devices.Item(i)?;
                let props = d.OpenPropertyStore(STGM_READ)?;
                let text = |key| -> Result<String> {
                    let v = props.GetValue(key)?;
                    Ok(PropVariantToStringAlloc(&v)?
                        .to_string()
                        .unwrap_or_default())
                };
                let name = text(&PKEY_Device_FriendlyName)?;
                let bus = text(&PKEY_Device_EnumeratorName).unwrap_or_default();
                Ok(Output {
                    id: device_id(&d)?,
                    name,
                    bluetooth: bus.starts_with("BTH"),
                })
            })
            .collect()
    }
}

pub fn default_output_id() -> Result<String> {
    device_id(&device(None, false)?)
}

/// Undocumented but long-stable Windows interface used by every "switch default
/// device" tool (PLAN problem #11). Only SetDefaultEndpoint is called; the other
/// slots just keep the vtable layout.
#[allow(non_snake_case)] // method names must match the Windows interface
mod policy {
    use std::ffi::c_void;
    use windows::Win32::Media::Audio::{eConsole, eMultimedia};
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    use windows::core::{GUID, HRESULT, HSTRING, IUnknown, PCWSTR, Result};

    #[windows_core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: IUnknown {
        fn GetMixFormat(&self, id: PCWSTR, f: *mut *mut c_void) -> HRESULT;
        fn GetDeviceFormat(&self, id: PCWSTR, d: i32, f: *mut *mut c_void) -> HRESULT;
        fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
        fn SetDeviceFormat(&self, id: PCWSTR, a: *mut c_void, b: *mut c_void) -> HRESULT;
        fn GetProcessingPeriod(&self, id: PCWSTR, d: i32, a: *mut i64, b: *mut i64) -> HRESULT;
        fn SetProcessingPeriod(&self, id: PCWSTR, p: *mut i64) -> HRESULT;
        fn GetShareMode(&self, id: PCWSTR, m: *mut c_void) -> HRESULT;
        fn SetShareMode(&self, id: PCWSTR, m: *mut c_void) -> HRESULT;
        fn GetPropertyValue(&self, id: PCWSTR, k: *const c_void, v: *mut c_void) -> HRESULT;
        fn SetPropertyValue(&self, id: PCWSTR, k: *const c_void, v: *mut c_void) -> HRESULT;
        fn SetDefaultEndpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
        fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
    }

    const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

    /// Makes `id` the Windows default output (console + multimedia roles).
    pub fn set_default_output(id: &str) -> Result<()> {
        let wide = HSTRING::from(id);
        // SAFETY: COM object creation and two calls with a valid wide string.
        unsafe {
            let pc: IPolicyConfig = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)?;
            pc.SetDefaultEndpoint(PCWSTR(wide.as_ptr()), eConsole.0)
                .ok()?;
            pc.SetDefaultEndpoint(PCWSTR(wide.as_ptr()), eMultimedia.0)
                .ok()
        }
    }
}
pub use policy::set_default_output;

fn endpoint_volume(id: &str) -> Result<IAudioEndpointVolume> {
    // SAFETY: activation on a live device.
    unsafe { device(Some(id), false)?.Activate(CLSCTX_ALL, None) }
}

pub fn is_muted(id: &str) -> Result<bool> {
    // SAFETY: plain getter.
    unsafe { Ok(endpoint_volume(id)?.GetMute()?.as_bool()) }
}

pub fn set_mute(id: &str, mute: bool) -> Result<()> {
    // SAFETY: plain setter; null event context.
    unsafe { endpoint_volume(id)?.SetMute(mute, std::ptr::null()) }
}

/// Lowers the Windows volume of output `id` to `max` (0..1) if it is above.
/// Returns the old volume when it was lowered.
pub fn cap_volume(id: &str, max: f32) -> Result<Option<f32>> {
    let v = endpoint_volume(id)?;
    // SAFETY: plain getter/setter; null event context.
    unsafe {
        let old = v.GetMasterVolumeLevelScalar()?;
        if old <= max {
            return Ok(None);
        }
        v.SetMasterVolumeLevelScalar(max, std::ptr::null())?;
        Ok(Some(old))
    }
}

/// QPC master clock (CLAUDE.md) in 100 ns units, same scale as WASAPI packet timestamps.
pub fn qpc_100ns() -> i64 {
    static FREQ: OnceLock<i64> = OnceLock::new();
    let freq = *FREQ.get_or_init(|| {
        let mut f = 0;
        // SAFETY: out-pointer to a local.
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1)
    });
    let mut c = 0;
    // SAFETY: out-pointer to a local.
    let _ = unsafe { QueryPerformanceCounter(&mut c) };
    (c as i128 * 10_000_000 / freq as i128) as i64
}

/// Gives the calling audio thread Windows' "Pro Audio" priority, so a busy laptop
/// doesn't starve it (gaps). Best effort; ends with the thread.
pub fn boost_audio_thread() {
    let mut task = 0;
    // SAFETY: static task name and an out-pointer to a local.
    let _ = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) };
}

/// Error box for problems before (or without) a window: the release app has no console.
pub fn message_box(text: &str) {
    // SAFETY: both strings outlive the call, which blocks until the box is closed.
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("BlueSync"), MB_ICONWARNING);
    }
}

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_NAME: PCWSTR = w!("BlueSync");

/// Does Windows start this program when the user signs in?
pub fn starts_with_windows() -> bool {
    // SAFETY: only asks whether the value exists; no buffers are passed.
    let r = unsafe {
        let (key, any) = (HKEY_CURRENT_USER, RRF_RT_REG_SZ);
        RegGetValueW(key, RUN_KEY, RUN_NAME, any, None, None, None)
    };
    r.is_ok()
}

/// For this user only. It then starts with `--background`: in the tray, silent.
pub fn set_starts_with_windows(on: bool) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let command = HSTRING::from(format!("\"{}\" --background", exe.display()));
    let r = if on {
        let bytes = (command.len() + 1) as u32 * 2;
        let data = Some(command.as_ptr() as *const _);
        // SAFETY: `command` is NUL-terminated, `bytes` long with the NUL, and outlives the call.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, REG_SZ.0, data, bytes) }
    } else {
        // SAFETY: constant, NUL-terminated names.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME) }
    };
    r.ok().map_err(|e| std::io::Error::other(e.message()))
}

/// Stops the laptop from going to sleep for as long as the calling thread lives.
/// The screen may still turn off.
pub fn keep_awake() {
    // SAFETY: plain flag call for the current thread.
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
}

/// Opens a web address in the user's browser. On its own thread: Windows may handle other
/// events of the calling one meanwhile, which a window's code does not expect.
pub fn open_url(url: &str) {
    let url = HSTRING::from(url);
    std::thread::spawn(move || {
        let _ = com_init_ui();
        // SAFETY: the strings outlive the call.
        unsafe { ShellExecuteW(None, w!("open"), &url, None, None, SW_SHOWNORMAL) };
    });
}

/// Lets the person choose a folder; `then` runs on another thread, and only if they did.
pub fn choose_folder(then: impl FnOnce(PathBuf) + Send + 'static) {
    std::thread::spawn(move || {
        let _ = com_init_ui();
        // SAFETY: standard COM calls on this thread; the text is freed after it was copied.
        let chosen = unsafe {
            CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_ALL).and_then(
                |d| {
                    d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
                    d.SetTitle(w!("BlueSync: folder to share with your paired devices"))?;
                    d.Show(None)?;
                    let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                    let text = name.to_string();
                    CoTaskMemFree(Some(name.0 as *const _));
                    Ok(text)
                },
            )
        };
        if let Ok(Ok(folder)) = chosen {
            then(folder.into());
        }
    });
}

/// Starts a command line program in a window of its own.
pub fn new_console(command: &mut Command) -> std::io::Result<Child> {
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    command.creation_flags(CREATE_NEW_CONSOLE).spawn()
}

/// Windows ends `child` when this program ends, however that happens.
pub fn end_with_us(child: &Child) -> Result<()> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `limits` outlives the call and its size is passed; the child's handle is open.
    // The job's handle stays open on purpose: Windows closes it when this process ends.
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const _,
            size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()))
    }
}

#[derive(Clone, Copy)]
pub struct Format {
    pub channels: usize,
    pub rate_hz: u32,
}

/// Shared-mode client, float32 mix format.
fn open_client(dev: IMMDevice, loopback: bool) -> Result<(IAudioClient, Format)> {
    // SAFETY: WASAPI setup; the mix-format pointer comes from WASAPI and is only read.
    unsafe {
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
        let fmt = client.GetMixFormat()?; // ponytail: never CoTaskMemFree'd, once per stream
        let (bits, channels, rate_hz) = (
            (*fmt).wBitsPerSample,
            (*fmt).nChannels,
            (*fmt).nSamplesPerSec,
        );
        // Shared-mode mix format is float32 on Windows 10/11 (confirmed in s1/s2).
        // An error, not a panic: a panic would leave the output thread marked as running.
        if bits != 32 {
            return Err(Error::new(E_NOTIMPL, "expected float32 mix format"));
        }
        let flags = if loopback {
            AUDCLNT_STREAMFLAGS_LOOPBACK
        } else {
            0
        };
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_100NS, 0, fmt, None)?;
        let format = Format {
            channels: channels as usize,
            rate_hz,
        };
        Ok((client, format))
    }
}

pub struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    pub format: Format,
}

impl Capture {
    /// Loopback of render endpoint `id` (S1 laptop speakers, S2 "CABLE Input").
    pub fn open_loopback(id: &str) -> Result<Self> {
        Self::new(device(Some(id), false)?, true)
    }

    /// Default microphone (calibration).
    pub fn open_mic() -> Result<Self> {
        Self::new(device(None, true)?, false)
    }

    fn new(dev: IMMDevice, loopback: bool) -> Result<Self> {
        let (client, format) = open_client(dev, loopback)?;
        // SAFETY: client is initialised.
        let capture = unsafe { client.GetService()? };
        Ok(Self {
            client,
            capture,
            format,
        })
    }

    pub fn start(&self) -> Result<()> {
        // SAFETY: client is initialised.
        unsafe { self.client.Start() }
    }

    /// Calls `f(samples, frames, qpc_100ns)` for every pending packet. `samples` is
    /// interleaved float32, or `None` for a silent packet; `qpc_100ns` is the capture
    /// time of its first frame.
    pub fn drain(&mut self, mut f: impl FnMut(Option<&[f32]>, usize, i64)) -> Result<()> {
        // SAFETY: GetBuffer yields `frames * channels` f32 samples valid until ReleaseBuffer.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let (mut frames, mut flags, mut qpc) = (0u32, 0u32, 0u64);
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))?;
                let n = frames as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    f(None, n, qpc as i64);
                } else {
                    let len = n * self.format.channels;
                    let s = std::slice::from_raw_parts(data as *const f32, len);
                    f(Some(s), n, qpc as i64);
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

pub struct Render {
    client: IAudioClient,
    render: IAudioRenderClient,
    pub format: Format,
}

impl Render {
    pub fn open(id: &str) -> Result<Self> {
        let (client, format) = open_client(device(Some(id), false)?, false)?;
        // SAFETY: client is initialised.
        let render = unsafe { client.GetService()? };
        Ok(Self {
            client,
            render,
            format,
        })
    }

    pub fn start(&self) -> Result<()> {
        // SAFETY: client is initialised.
        unsafe { self.client.Start() }
    }

    /// Frames queued in WASAPI and not yet played.
    pub fn padding(&self) -> Result<u32> {
        // SAFETY: client is initialised.
        unsafe { self.client.GetCurrentPadding() }
    }

    /// Hands `fill` an interleaved float32 buffer of `frames` frames to write.
    pub fn write(&mut self, frames: u32, fill: impl FnOnce(&mut [f32])) -> Result<()> {
        // SAFETY: GetBuffer yields `frames * channels` writable f32 samples until ReleaseBuffer.
        unsafe {
            let data = self.render.GetBuffer(frames)? as *mut f32;
            let len = frames as usize * self.format.channels;
            fill(std::slice::from_raw_parts_mut(data, len));
            self.render.ReleaseBuffer(frames, 0)
        }
    }
}

/// This PC's address in the user's Tailscale network, while Tailscale is connected.
/// The adapter's name is checked too: some mobile providers use the same address range.
pub fn tailscale_ip() -> Option<Ipv4Addr> {
    let mut size = 32 * 1024u32;
    for _ in 0..3 {
        let mut buf = vec![0u64; size as usize / 8 + 1]; // u64: aligned for the structs
        let first = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        // SAFETY: `buf` is `size` bytes and outlives the linked list Windows writes into it;
        // every pointer in the list is checked for null and points into `buf`.
        unsafe {
            let family = AF_INET.0 as u32;
            let r =
                GetAdaptersAddresses(family, GAA_FLAG_SKIP_ANYCAST, None, Some(first), &mut size);
            if r == 111 {
                continue; // ERROR_BUFFER_OVERFLOW: `size` now says how much it needs
            }
            if r != 0 {
                return None;
            }
            let mut a = first as *const IP_ADAPTER_ADDRESSES_LH;
            while let Some(adapter) = a.as_ref() {
                a = adapter.Next;
                let name = adapter.FriendlyName.to_string().unwrap_or_default();
                let Some(u) = adapter.FirstUnicastAddress.as_ref() else {
                    continue;
                };
                let addr = u.Address.lpSockaddr as *const SOCKADDR_IN;
                if name.starts_with("Tailscale")
                    && let Some(addr) = addr.as_ref()
                {
                    let ip = Ipv4Addr::from(addr.sin_addr.S_un.S_addr.to_ne_bytes());
                    if ip.octets()[0] == 100 {
                        return Some(ip); // 169.254… while Tailscale is off
                    }
                }
            }
        }
        return None;
    }
    None
}

/// True when any connected Wi-Fi interface is on a 2.4 GHz channel (1–14),
/// which shares the band (and often the antenna) with Bluetooth.
pub fn wifi_on_2_4ghz() -> bool {
    // SAFETY: WLAN API with out-pointers we own; returned memory freed with WlanFreeMemory.
    unsafe {
        let (mut version, mut handle) = (0u32, HANDLE::default());
        if WlanOpenHandle(2, None, &mut version, &mut handle) != 0 {
            return false; // no Wi-Fi service: nothing to warn about
        }
        let mut found = false;
        let mut list = std::ptr::null_mut();
        if WlanEnumInterfaces(handle, None, &mut list) == 0 {
            let l = &*list;
            let infos =
                std::slice::from_raw_parts(l.InterfaceInfo.as_ptr(), l.dwNumberOfItems as usize);
            for info in infos
                .iter()
                .filter(|i| i.isState == wlan_interface_state_connected)
            {
                let (mut size, mut data) = (0u32, std::ptr::null_mut());
                let ok = WlanQueryInterface(
                    handle,
                    &info.InterfaceGuid,
                    wlan_intf_opcode_channel_number,
                    None,
                    &mut size,
                    &mut data,
                    None,
                ) == 0;
                if ok {
                    found |= *(data as *const u32) <= 14;
                    WlanFreeMemory(data);
                }
            }
            WlanFreeMemory(list as *const _);
        }
        WlanCloseHandle(handle, None);
        found
    }
}

static CTRL_HANDLER: OnceLock<fn()> = OnceLock::new();

unsafe extern "system" fn on_console_ctrl(_kind: u32) -> BOOL {
    if let Some(f) = CTRL_HANDLER.get() {
        f();
    }
    BOOL(0) // let Windows run the default handler (exit) afterwards
}

/// Runs `f` when the console gets Ctrl+C / close, before the process exits.
pub fn on_ctrl_c(f: fn()) {
    if CTRL_HANDLER.set(f).is_ok() {
        // SAFETY: registers a static extern "system" function.
        let _ = unsafe { SetConsoleCtrlHandler(Some(on_console_ctrl), true) };
    }
}
