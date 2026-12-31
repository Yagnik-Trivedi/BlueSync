//! The one folder that paired devices may open (served by access.rs). Everything here that
//! comes from another device is checked: nothing outside the folder can be reached.

use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const HIDDEN: u32 = 2;

/// `sub/file` inside `root`, both real paths. Links that lead out of the folder are refused.
pub fn resolve(root: &Path, rel: &str) -> io::Result<PathBuf> {
    let root = root.canonicalize()?;
    let mut path = root.clone();
    for part in rel.split('/').filter(|p| !p.is_empty()) {
        if part == "." || part == ".." || part.contains(['\\', ':', '\0']) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        path.push(part);
    }
    let path = path.canonicalize()?;
    if !path.starts_with(&root) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(path)
}

/// One line per entry: `d` or `f`, size, changed (ms since 1970), name, with tabs between.
/// Windows allows neither tabs nor line breaks in names. Hidden files are left out.
pub fn list(dir: &Path) -> io::Result<String> {
    let mut out = String::new();
    for e in std::fs::read_dir(dir)?.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.file_attributes() & HIDDEN != 0 {
            continue;
        }
        let changed = m.modified().ok();
        let ms = changed.and_then(|t| Some(t.duration_since(UNIX_EPOCH).ok()?.as_millis()));
        // A link counts as what it leads to; `resolve` decides whether it may be opened.
        let kind = if e.path().is_dir() { 'd' } else { 'f' };
        let name = e.file_name().to_string_lossy().into_owned();
        out += &format!("{kind}\t{}\t{}\t{name}\n", m.len(), ms.unwrap_or(0));
    }
    Ok(out)
}

/// Types a browser may show itself. Never html or svg: they could run scripts as our page.
pub fn media_type(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        _ => return None,
    })
}

/// `Range: bytes=…` → first byte and length. `Ok(None)`: send everything.
/// `Err`: the range lies outside the file.
pub fn range(header: Option<&str>, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some((from, to)) = header
        .and_then(|h| h.strip_prefix("bytes="))
        .and_then(|r| r.split_once('-'))
    else {
        return Ok(None);
    };
    let (first, last) = match (from.parse::<u64>(), to.parse::<u64>()) {
        (Ok(a), Ok(b)) if a <= b => (a, b),
        (Ok(a), Err(_)) if to.is_empty() => (a, u64::MAX),
        (Err(_), Ok(n)) if from.is_empty() && n > 0 => (len.saturating_sub(n), u64::MAX),
        _ => return Ok(None), // several ranges, or nonsense
    };
    if first >= len {
        return Err(());
    }
    Ok(Some((first, last.min(len - 1) - first + 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_outside_the_folder() {
        let base = std::env::temp_dir().join(format!("bluesync-folder-{}", std::process::id()));
        let root = base.join("shared");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(base.join("shared-not")).unwrap();
        std::fs::write(base.join("secret.txt"), "x").unwrap();
        std::fs::write(root.join("sub/a b.txt"), "x").unwrap();
        // A junction needs no admin rights, unlike a symbolic link.
        let link = root.join("out");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, &base])
            .output()
            .unwrap();
        assert!(made.status.success());

        assert!(resolve(&root, "").is_ok() && resolve(&root, "/sub/a b.txt").is_ok());
        for bad in [
            "../secret.txt",
            "sub/../../secret.txt",
            r"..\secret.txt",
            "C:/Windows",
            "sub/a b.txt:stream",
            "../shared-not",
            "out/secret.txt",
            "out",
            "NUL",
            "missing",
        ] {
            assert!(resolve(&root, bad).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir(&link); // only the link
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn ranges() {
        assert_eq!(range(None, 10), Ok(None));
        assert_eq!(range(Some("bytes=0-"), 10), Ok(Some((0, 10))));
        assert_eq!(range(Some("bytes=2-4"), 10), Ok(Some((2, 3))));
        assert_eq!(range(Some("bytes=5-99"), 10), Ok(Some((5, 5))));
        assert_eq!(range(Some("bytes=-3"), 10), Ok(Some((7, 3))));
        assert_eq!(range(Some("bytes=10-"), 10), Err(()));
        assert_eq!(range(Some("bytes=0-1,4-5"), 10), Ok(None));
    }

    #[test]
    fn scripts_are_only_saved() {
        assert_eq!(media_type(Path::new("a.JPG")), Some("image/jpeg"));
        assert_eq!(media_type(Path::new("a.html")), None);
        assert_eq!(media_type(Path::new("a.svg")), None);
    }
}
