//! Opening the browser and bringing an existing preview tab to the front.

use crate::links::view_url;
use crate::state::State;
use std::path::Path;
use std::sync::Arc;
use tokio::process::Command;

/// Shows `path` in a reused tab or a new one. Returns "reused" or "opened".
pub async fn show(
    state: &Arc<State>,
    path: &Path,
    reuse: bool,
    browser: Option<String>,
) -> Result<&'static str, String> {
    let url = view_url(path);
    let origin = format!("http://127.0.0.1:{}", state.port);
    if reuse && let Some((old_url, user_agent)) = state.reuse_tab(path, &url) {
        // The page is already changing; finding its tab can take a moment longer.
        tokio::spawn(focus(origin, url, old_url, user_agent, browser));
        return Ok("reused");
    }
    open(&format!("{origin}{url}"), browser.as_deref()).await?;
    Ok("opened")
}

async fn open(url: &str, browser: Option<&str>) -> Result<(), String> {
    // Test hook: a command that receives the URL instead of a browser.
    let mut cmd = if let Some(c) = std::env::var_os("MDV_OPEN_CMD") {
        Command::new(c)
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        if let Some(b) = browser {
            c.args(["-a", b]);
        }
        c
    } else {
        Command::new(browser.unwrap_or("xdg-open"))
    };
    let out = cmd.arg(url).output().await.map_err(|e| format!("cannot open browser: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Browsers that understand Chrome's AppleScript dictionary.
const CHROMIUM: &[&str] =
    &["Google Chrome", "Brave Browser", "Microsoft Edge", "Vivaldi", "Arc", "Chromium"];

fn installed(app: &str) -> bool {
    let home = std::env::var("HOME").unwrap_or_default();
    ["/Applications".to_string(), format!("{home}/Applications")]
        .iter()
        .any(|d| Path::new(&format!("{d}/{app}.app")).exists())
}

async fn focus(origin: String, url: String, old: String, ua: String, browser: Option<String>) {
    if !cfg!(target_os = "macos") || std::env::var_os("MDV_OPEN_CMD").is_some() {
        return;
    }
    if ua.contains("Firefox/") {
        // No tab access in Firefox; at least raise its window.
        let app = browser.as_deref().unwrap_or("Firefox");
        let _ = Command::new("open").args(["-a", app]).output().await;
        return;
    }
    let chromium = ua.contains("Chrome/");
    let mut apps: Vec<&str> = if chromium {
        CHROMIUM.iter().copied().filter(|a| installed(a)).collect()
    } else {
        vec!["Safari"]
    };
    if ua.contains("Edg/") {
        apps = vec!["Microsoft Edge"];
    } else if let Some(i) = apps.iter().position(|a| Some(*a) == browser.as_deref()) {
        apps.swap(0, i);
    }
    let (active, index) = if chromium {
        ("set active tab index of w to i", "set index of w to 1")
    } else {
        ("set current tab of w to tab i of w", "set index of w to 1")
    };
    for app in apps {
        // `app` comes from the fixed lists above; URLs are passed as arguments.
        let script = format!(
            r#"on run argv
  if application "{app}" is not running then return "no"
  tell application "{app}"
    repeat with wanted in argv
      repeat with w in windows
        set i to 0
        repeat with u in (get URL of tabs of w)
          set i to i + 1
          if (u as text) starts with (wanted as text) then
            {active}
            {index}
            activate
            return "ok"
          end if
        end repeat
      end repeat
    end repeat
  end tell
  return "no"
end run"#
        );
        let out = Command::new("osascript")
            .args(["-e", &script])
            .args([format!("{origin}{url}"), format!("{origin}{old}"), format!("{origin}/view/")])
            .output()
            .await;
        match out {
            Ok(o) if o.stdout.starts_with(b"ok") => return,
            Ok(o) if !o.status.success() => {
                crate::log!("mdv: focusing {app}: {}", String::from_utf8_lossy(&o.stderr).trim())
            }
            _ => {}
        }
    }
}
