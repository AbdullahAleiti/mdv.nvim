//! Translates between file paths and the form they have in URLs and in the page.
//!
//! In the page every path starts with `/` and uses `/`, so its script needs to know only one
//! kind: `C:\notes\a.md` is `/C:/notes/a.md`, and `/` is the list of drives. Elsewhere the
//! two forms are the same.

use std::path::{Path, PathBuf};

const WINDOWS: bool = cfg!(windows);

/// `/C:` or `/C:/…`
fn has_drive(web: &str) -> bool {
    let b = web.as_bytes();
    b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' && matches!(b.get(3), None | Some(b'/' | b'\\'))
}

fn web_str(native: &str, windows: bool) -> String {
    if !windows {
        return native.to_string();
    }
    let web = format!("/{}", native.replace('\\', "/"));
    // A drive is named like any other folder, without a slash at the end.
    if has_drive(&web) && web.len() == 4 { web[..3].to_string() } else { web }
}

fn native_str(web: &str, windows: bool) -> Option<String> {
    if !windows {
        return Some(web.to_string());
    }
    if !has_drive(web) {
        return None;
    }
    let native = web[1..].replace('/', "\\");
    // `C:` alone would mean the current folder of that drive.
    Some(if native.len() == 2 { native + "\\" } else { native })
}

pub fn to_web(path: &Path) -> String {
    web_str(&path.to_string_lossy(), WINDOWS)
}

/// The file a path from the page stands for. `None` on Windows for anything without a drive
/// letter. That includes network paths on purpose: merely opening `\\host\share` logs in to
/// that host, and any web page could make us do so with an image address.
pub fn from_web(web: &str) -> Option<PathBuf> {
    native_str(web, WINDOWS).map(PathBuf::from)
}

fn network_str(native: &str, windows: bool) -> bool {
    let sep = |c: Option<char>| matches!(c, Some('/' | '\\'));
    let mut c = native.chars();
    windows && sep(c.next()) && sep(c.next())
}

/// Whether `path` is a network or device path, which must not even be looked at.
pub fn is_network(path: &Path) -> bool {
    network_str(&path.to_string_lossy(), WINDOWS)
}

/// One spelling per file, so symlinks and Unicode forms map to the same document.
pub fn canonical(p: &Path) -> PathBuf {
    if is_network(p) {
        return p.to_path_buf();
    }
    if let Some(c) = resolve(p) {
        return c;
    }
    // Not on disk yet (a new buffer): resolve its folder at least.
    match (p.parent().and_then(resolve), p.file_name()) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => p.to_path_buf(),
    }
}

fn resolve(p: &Path) -> Option<PathBuf> {
    let c = p.canonicalize().ok()?;
    if !WINDOWS {
        return Some(c);
    }
    // Windows answers `\\?\C:\…`, and `\\?\UNC\…` for a drive letter mapped to a network
    // folder; that one keeps its letter.
    match c.to_string_lossy().strip_prefix(r"\\?\") {
        Some(plain) if has_drive(&format!("/{plain}")) => Some(PathBuf::from(plain)),
        _ => std::path::absolute(p).ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_in_urls() {
        for (native, web) in [
            (r"C:\notes\ü x.md", "/C:/notes/ü x.md"),
            (r"C:\", "/C:"),
            (r"d:\a", "/d:/a"),
        ] {
            assert_eq!(web_str(native, true), web);
            assert_eq!(native_str(web, true).as_deref(), Some(native));
        }
        assert_eq!(native_str("/C:/", true).as_deref(), Some(r"C:\"));
        for refused in ["/", "//host/share/x", r"/\\host\share", "/x/C:/y", "/C:x", "/CC:/x", "", "/é:/x"] {
            assert_eq!(native_str(refused, true), None, "{refused}");
        }
    }

    #[test]
    fn other_systems_keep_paths_as_they_are() {
        assert_eq!(web_str("/a/b.md", false), "/a/b.md");
        assert_eq!(native_str("/a/b.md", false).as_deref(), Some("/a/b.md"));
        assert!(!network_str("//a/b", false));
    }

    #[test]
    fn network_paths_are_recognised() {
        for p in [r"\\host\share", "//host/share", r"\/host", r"\\?\C:\x", r"\\.\pipe\x"] {
            assert!(network_str(p, true), "{p}");
        }
        for p in [r"C:\x", r"\x", "x", ""] {
            assert!(!network_str(p, true), "{p}");
        }
    }
}
