//! Message pop-ups. All `unsafe` of the receiver lives here.

/// Shows a box on top of other windows; blocks until it is closed.
#[cfg(windows)]
pub fn show(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_TOPMOST, MessageBoxW};
    use windows::core::{HSTRING, w};
    // SAFETY: both strings outlive the call.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("BlueSync message"),
            MB_TOPMOST,
        );
    }
}

/// Other systems: the message is printed in the terminal only.
#[cfg(not(windows))]
pub fn show(_text: &str) {}
