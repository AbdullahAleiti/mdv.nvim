//! Decides where a link or image in a document points.

use crate::paths::{from_web, is_network, to_web};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::path::{Path, PathBuf};

/// Everything except characters that are safe inside a URL path.
const PATH_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b':');

/// URL path under which the daemon serves `path`.
pub fn view_url(path: &Path) -> String {
    format!("/view{}", utf8_percent_encode(&to_web(path), PATH_SET))
}

pub fn decode(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().into_owned()
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "mdown" | "mkd" | "mkdn" | "mdx" | "rmd" | "qmd"
            )
        })
        .unwrap_or(false)
}

fn has_scheme(url: &str) -> bool {
    match url.split_once(':') {
        Some((s, _)) => {
            s.starts_with(|c: char| c.is_ascii_alphabetic())
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        }
        None => false,
    }
}

fn exists(p: &Path) -> bool {
    !is_network(p) && p.exists()
}

/// The existing file `p`, or `p.md` when the link leaves the extension out.
fn existing(p: PathBuf) -> Option<PathBuf> {
    if exists(&p) {
        return Some(p);
    }
    let mut with_ext = p.into_os_string();
    with_ext.push(".md");
    let with_ext = PathBuf::from(with_ext);
    exists(&with_ext).then_some(with_ext)
}

/// Rewrites a link target, or returns `None` when the browser already resolves it
/// correctly (external URLs, anchors, and paths relative to the file itself).
///
/// Order for relative paths: the file's folder, then Neovim's working directory.
pub fn rewrite(url: &str, file_dir: &Path, cwd: Option<&Path>) -> Option<String> {
    let (url, from_file_scheme) = match url.strip_prefix("file://") {
        Some(rest) => (rest, true),
        None => (url, false),
    };
    // C:\x.md or C:/x.md; a scheme has more than one letter.
    let has_drive = cfg!(windows) && url.as_bytes().get(1) == Some(&b':');
    if url.is_empty()
        || url.starts_with('#')
        || url.starts_with('?')
        || url.starts_with("//")
        || (!from_file_scheme && has_scheme(url) && !has_drive)
    {
        return None;
    }
    let (raw_path, frag) = match url.find('#') {
        Some(i) => url.split_at(i),
        None => (url, ""),
    };
    let mut path = decode(raw_path);
    if has_drive {
        path = format!("/{}", path.replace('\\', "/"));
    }
    let to_url = |p: PathBuf| Some(format!("{}{}", view_url(&p), frag));

    if let Some(rest) = path.strip_prefix("~/") {
        let p = std::env::home_dir()?.join(rest);
        return to_url(existing(p.clone()).unwrap_or(p));
    }
    if let Some(root_relative) = path.strip_prefix('/') {
        let abs = from_web(&path);
        let found = abs.clone().and_then(existing)
            .or_else(|| cwd.and_then(|c| existing(c.join(root_relative))));
        return found.or(abs).and_then(to_url);
    }
    let local = file_dir.join(&path);
    if exists(&local) {
        // The browser takes a backslash for part of a name.
        return if cfg!(windows) && path.contains('\\') { to_url(local) } else { None };
    }
    existing(local)
        .or_else(|| cwd.and_then(|c| existing(c.join(&path))))
        .and_then(to_url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_browser_links_alone() {
        let d = Path::new("/nope");
        for u in ["https://a.b/c.md", "mailto:x@y.z", "#top", "//cdn/x", "missing.md", ""] {
            assert_eq!(rewrite(u, d, None), None, "{u}");
        }
    }

    #[test]
    fn falls_back_to_cwd_and_md_extension() {
        let t = std::env::temp_dir().join(format!("mdv-links-{}", std::process::id()));
        let sub = t.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(t.join("ü x.md"), "").unwrap();
        std::fs::write(sub.join("near.md"), "").unwrap();
        let want = format!("{}#h", view_url(&t.join("ü x.md")));
        assert_eq!(rewrite("%C3%BC%20x.md#h", &sub, Some(&t)), Some(want.clone()));
        assert_eq!(rewrite("ü x#h", &sub, Some(&t)), Some(want));
        assert_eq!(rewrite("near.md", &sub, Some(&t)), None);
        assert_eq!(rewrite("near", &sub, None), Some(view_url(&sub.join("near.md"))));
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_links() {
        let t = std::env::temp_dir().join(format!("mdv-winlinks-{}", std::process::id()));
        std::fs::create_dir_all(t.join("sub")).unwrap();
        std::fs::write(t.join("sub").join("a.md"), "").unwrap();
        let want = Some(view_url(&t.join("sub").join("a.md")));
        let native = t.join("sub").join("a.md").to_string_lossy().into_owned();
        assert_eq!(rewrite(r"sub\a.md", &t, None), want);
        assert_eq!(rewrite(&native, &t, None), want);
        assert_eq!(rewrite(&native.replace('\\', "/"), &t, None), want);
        assert_eq!(rewrite(&format!("file:///{}", native.replace('\\', "/")), &t, None), want);
        // Never looked up, as that would log in to the host.
        for u in [r"\\host.invalid\s\x.md", "%5C%5Chost.invalid%5Cs", "~///host.invalid/s", "/%2Fhost.invalid/s"] {
            let out = rewrite(u, &t, Some(&t)).unwrap_or_default();
            assert!(!out.starts_with("/view/C:"), "{u} -> {out}");
        }
        std::fs::remove_dir_all(&t).unwrap();
    }
}
