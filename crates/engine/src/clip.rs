//! The Windows clipboard, and files that arrive during remote control. They are saved to
//! Downloads\BlueSync and never opened. Platform module: `unsafe` is allowed here.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Error, Result};

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;

pub enum Clip {
    Empty,
    Text(String),
    /// Files copied in Explorer (folders are left out).
    Files(Vec<PathBuf>),
}

/// Holds the clipboard open; other programs wait meanwhile.
struct Open;

impl Open {
    fn new() -> Result<Open> {
        let mut r = Ok(());
        for _ in 0..10 {
            // SAFETY: closed again in Drop, on the same thread.
            r = unsafe { OpenClipboard(None) };
            if r.is_ok() {
                return Ok(Open);
            }
            std::thread::sleep(Duration::from_millis(20)); // another program has it
        }
        r.map(|()| Open)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: opened in new().
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn get() -> Result<Clip> {
    let _open = Open::new()?;
    // SAFETY: the handles belong to the clipboard, which stays open while they are read; the
    // text is read only within the size of its memory block.
    unsafe {
        if let Ok(h) = GetClipboardData(CF_HDROP) {
            let drop = HDROP(h.0);
            let count = DragQueryFileW(drop, u32::MAX, None);
            let files = (0..count).filter_map(|i| {
                let mut name = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                let n = DragQueryFileW(drop, i, Some(&mut name)) as usize;
                let path = PathBuf::from(String::from_utf16(&name[..n]).ok()?);
                path.is_file().then_some(path)
            });
            return Ok(Clip::Files(files.collect()));
        }
        let Ok(h) = GetClipboardData(CF_UNICODETEXT) else {
            return Ok(Clip::Empty);
        };
        let mem = HGLOBAL(h.0);
        let p = GlobalLock(mem) as *const u16;
        if p.is_null() {
            return Err(Error::from_thread());
        }
        let all = std::slice::from_raw_parts(p, GlobalSize(mem) / 2);
        let len = all.iter().position(|&c| c == 0).unwrap_or(all.len());
        let text = String::from_utf16_lossy(&all[..len]);
        let _ = GlobalUnlock(mem);
        Ok(Clip::Text(text))
    }
}

pub fn set_text(text: &str) -> Result<()> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let _open = Open::new()?;
    // SAFETY: the block is as large as the text; Windows owns it once SetClipboardData
    // succeeds, and it is freed here otherwise.
    unsafe {
        EmptyClipboard()?;
        let mem = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2)?;
        let p = GlobalLock(mem) as *mut u16;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
            let _ = GlobalUnlock(mem);
        }
        if let Err(e) = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(mem.0))) {
            let _ = GlobalFree(Some(mem));
            return Err(e);
        }
    }
    Ok(())
}

/// The file name alone, safe on Windows. It comes from another device.
fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = (last.chars())
        .filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c))
        .take(120)
        .collect();
    let clean = clean.trim_matches(['.', ' ']);
    let stem = clean.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = |p: &str| {
        let rest = stem.strip_prefix(p);
        rest.is_some_and(|r| r.chars().count() == 1)
    };
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str());
    if clean.is_empty() || device || numbered("COM") || numbered("LPT") {
        format!("file {clean}").trim_end().to_string()
    } else {
        clean.to_string()
    }
}

/// A file on its way in. Removed again unless `finish` is called.
pub struct Saving {
    file: Option<File>,
    part: PathBuf,
    name: String,
}

impl Saving {
    pub fn new(name: &str) -> io::Result<Saving> {
        let home = std::env::var_os("USERPROFILE").ok_or(io::ErrorKind::NotFound)?;
        let dir = Path::new(&home).join("Downloads").join("BlueSync");
        std::fs::create_dir_all(&dir)?;
        Saving::within(&dir, name)
    }

    pub fn within(dir: &Path, name: &str) -> io::Result<Saving> {
        let name = safe_name(name);
        let mut n = 0;
        loop {
            let part = dir.join(format!("{name}.{n}.part"));
            match File::create_new(&part) {
                Ok(file) => {
                    return Ok(Saving {
                        file: Some(file),
                        part,
                        name,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
                Err(e) => return Err(e),
            }
        }
    }

    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.file.as_mut().map_or(Ok(()), |f| f.write_all(data))
    }

    /// Gives the file its name (with a number if that is taken) and returns it.
    pub fn finish(mut self) -> io::Result<String> {
        self.file = None; // closes it
        let path = Path::new(&self.name);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let ext = (path.extension()).map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
        for n in 1..1000 {
            let name = match n {
                1 => self.name.clone(),
                _ => format!("{stem} ({n}){ext}"),
            };
            let to = self.part.with_file_name(&name);
            // ponytail: checked first, as a rename overwrites; two arriving at once could race
            if !to.exists() && std::fs::rename(&self.part, &to).is_ok() {
                return Ok(name);
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        self.file = None;
        let _ = std::fs::remove_file(&self.part); // already renamed: nothing there
    }
}

#[cfg(test)]
mod tests {
    use super::safe_name;

    #[test]
    fn names_from_outside_are_harmless() {
        assert_eq!(safe_name(r"..\..\Windows\x.dll"), "x.dll");
        assert_eq!(safe_name("a/b/photo 1.jpg"), "photo 1.jpg");
        assert_eq!(safe_name("a:b?.txt"), "ab.txt");
        assert_eq!(safe_name("con.txt"), "file con.txt");
        assert_eq!(safe_name("COM1"), "file COM1");
        assert_eq!(safe_name("comic.pdf"), "comic.pdf");
        assert_eq!(safe_name("..."), "file");
    }
}
