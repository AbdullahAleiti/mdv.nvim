//! Decides where a link or image in a document points.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::path::{Path, PathBuf};

/// Everything except characters that are safe inside a URL path.
const PATH_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// URL path under which the daemon serves `path`.
pub fn view_url(path: &Path) -> String {
    let p = path.to_string_lossy();
    format!("/view{}", utf8_percent_encode(&p, PATH_SET))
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

/// The existing file `p`, or `p.md` when the link leaves the extension out.
fn existing(p: PathBuf) -> Option<PathBuf> {
    if p.exists() {
        return Some(p);
    }
    let mut with_ext = p.into_os_string();
    with_ext.push(".md");
    let with_ext = PathBuf::from(with_ext);
    with_ext.exists().then_some(with_ext)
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
    if url.is_empty()
        || url.starts_with('#')
        || url.starts_with('?')
        || url.starts_with("//")
        || (!from_file_scheme && has_scheme(url))
    {
        return None;
    }
    let (raw_path, frag) = match url.find('#') {
        Some(i) => url.split_at(i),
        None => (url, ""),
    };
    let path = decode(raw_path);
    let to_url = |p: PathBuf| Some(format!("{}{}", view_url(&p), frag));

    if let Some(rest) = path.strip_prefix("~/") {
        let p = PathBuf::from(std::env::var_os("HOME")?).join(rest);
        return to_url(existing(p.clone()).unwrap_or(p));
    }
    if let Some(root_relative) = path.strip_prefix('/') {
        let abs = PathBuf::from(&path);
        let found = existing(abs.clone())
            .or_else(|| cwd.and_then(|c| existing(c.join(root_relative))));
        return to_url(found.unwrap_or(abs));
    }
    let local = file_dir.join(&path);
    if local.exists() {
        return None;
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
}
