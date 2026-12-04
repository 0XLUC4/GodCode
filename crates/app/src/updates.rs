use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::lite::{Color32, Context};

const REPO: &str = "0XLUC4/GodCode";
const ASSET_NAME: &str = "GodCode-windows-x64.exe";
const BOLD_FAMILY: &str = "updates-bold";
const DOWNLOAD_BLUE: Color32 = Color32::from_rgb(0x25, 0x63, 0xEB);
const CAN_INSTALL: bool = cfg!(windows);

#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub name: String,
    pub date: String,
    pub notes: String,
    pub url: String,
    pub asset: Option<String>,
}

impl Release {
    fn is_newer(&self) -> bool {
        is_newer(&self.tag, env!("CARGO_PKG_VERSION"))
    }
}

#[derive(Clone)]
enum Check {
    Idle,
    Loading,
    Ready(Vec<Release>),
    Failed(String),
}

#[derive(Clone)]
enum Install {
    Idle,
    Downloading,
    Failed(String),
}

struct Inner {
    check: Check,
    install: Install,
    open: bool,
    restart: Option<PathBuf>,
    close_now: bool,
}

#[derive(Clone)]
pub struct Updates(Arc<Mutex<Inner>>);

impl Default for Updates {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Inner {
            check: Check::Idle,
            install: Install::Idle,
            open: false,
            restart: None,
            close_now: false,
        })))
    }
}

fn bold_font() -> Option<Vec<u8>> {
    let windows =
        std::env::var_os("WINDIR").map(|dir| PathBuf::from(dir).join("Fonts").join("arialbd.ttf"));
    let unix = [
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/Library/Fonts/Arial Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/liberation-sans/LiberationSans-Bold.ttf",
        "/usr/share/fonts/TTF/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    ];
    windows
        .into_iter()
        .chain(unix.iter().map(PathBuf::from))
        .find_map(|path| std::fs::read(path).ok())
}

impl Updates {
    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> Option<T> {
        self.0.lock().ok().map(|mut inner| f(&mut inner))
    }

    pub fn start(&self, ctx: &Context) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::remove_file(old_program(&exe));
        }
        self.check(ctx);
    }

    fn check(&self, ctx: &Context) {
        let busy = self
            .with(|inner| {
                let busy = matches!(inner.check, Check::Loading);
                if !busy {
                    inner.check = Check::Loading;
                }
                busy
            })
            .unwrap_or(true);
        if busy {
            return;
        }
        let shared = self.clone();
        let ctx = ctx.clone();
        self.background("updates", move || {
            let check = match fetch() {
                Ok(releases) => Check::Ready(releases),
                Err(err) => Check::Failed(err),
            };
            shared.with(|inner| inner.check = check);
            ctx.request_repaint();
        });
    }

    fn background(&self, name: &str, work: impl FnOnce() + Send + 'static) {
        if std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(work)
            .is_err()
        {
            self.with(|inner| inner.check = Check::Failed("Cannot start in the background".into()));
        }
    }

    fn newest(&self) -> Option<Release> {
        self.with(|inner| match &inner.check {
            Check::Ready(releases) => releases.iter().find(|release| release.is_newer()).cloned(),
            _ => None,
        })
        .flatten()
    }

    pub fn open(&self, ctx: &Context) {
        let ready = self
            .with(|inner| {
                inner.open = true;
                matches!(inner.check, Check::Ready(_))
            })
            .unwrap_or(false);
        if !ready {
            self.check(ctx);
        }
    }

    pub fn relaunch(&self) {
        if let Some(Some(program)) = self.with(|inner| inner.restart.take()) {
            let _ = std::process::Command::new(program).spawn();
        }
    }

    fn install(&self, ctx: &Context, url: String) {
        self.with(|inner| inner.install = Install::Downloading);
        let shared = self.clone();
        let ctx = ctx.clone();
        self.background("install", move || {
            let result = replace_program(&url);
            shared.with(|inner| match result {
                Ok(program) => {
                    inner.install = Install::Idle;
                    inner.open = false;
                    inner.restart = Some(program);
                    inner.close_now = true;
                }
                Err(err) => inner.install = Install::Failed(err),
            });
            ctx.request_repaint();
        });
    }
}

fn user_agent() -> String {
    format!("{}/{}", crate::APP_NAME, env!("CARGO_PKG_VERSION"))
}

fn fetch() -> Result<Vec<Release>, String> {
    let body = ureq::get(format!("https://api.github.com/repos/{REPO}/releases"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", user_agent())
        .call()
        .map_err(|err| format!("Cannot reach GitHub: {err}"))?
        .body_mut()
        .read_to_string()
        .map_err(|err| format!("Cannot read the releases: {err}"))?;
    parse(&body)
}

fn old_program(exe: &Path) -> PathBuf {
    exe.with_extension("old.exe")
}

fn replace_program(url: &str) -> Result<PathBuf, String> {
    let name = crate::APP_NAME;
    let exe = std::env::current_exe().map_err(|err| format!("Cannot find {name}: {err}"))?;
    let new = exe.with_extension("new.exe");
    let old = old_program(&exe);
    let mut response = ureq::get(url)
        .header("User-Agent", user_agent())
        .call()
        .map_err(|err| format!("Cannot download the update: {err}"))?;
    let mut file =
        std::fs::File::create(&new).map_err(|err| format!("Cannot write the update: {err}"))?;
    let written = std::io::copy(&mut response.body_mut().as_reader(), &mut file)
        .map_err(|err| format!("Download interrupted: {err}"));
    drop(file);
    match written {
        Ok(bytes) if bytes > 0 => {}
        Ok(_) => {
            let _ = std::fs::remove_file(&new);
            return Err("The download is empty".to_owned());
        }
        Err(err) => {
            let _ = std::fs::remove_file(&new);
            return Err(err);
        }
    }
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|err| {
        let _ = std::fs::remove_file(&new);
        format!("Cannot replace {name}: {err}")
    })?;
    if let Err(err) = std::fs::rename(&new, &exe) {
        let _ = std::fs::rename(&old, &exe);
        let _ = std::fs::remove_file(&new);
        return Err(format!("Cannot replace {name}: {err}"));
    }
    Ok(exe)
}

fn parse(body: &str) -> Result<Vec<Release>, String> {
    let list: Vec<serde_json::Value> = serde_json::from_str(body)
        .map_err(|err| format!("Unexpected answer from GitHub: {err}"))?;
    let text = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let mut releases: Vec<Release> = list
        .iter()
        .filter(|value| {
            !value
                .get("draft")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
        })
        .map(|value| {
            let tag = text(value, "tag_name");
            let name = text(value, "name");
            let assets = value
                .get("assets")
                .and_then(serde_json::Value::as_array)
                .cloned()
                .unwrap_or_default();
            let asset = assets
                .iter()
                .find(|asset| text(asset, "name") == ASSET_NAME)
                .or_else(|| {
                    assets
                        .iter()
                        .find(|asset| text(asset, "name").to_ascii_lowercase().ends_with(".exe"))
                })
                .map(|asset| text(asset, "browser_download_url"))
                .filter(|url| !url.is_empty());
            Release {
                asset,
                name: if name.is_empty() { tag.clone() } else { name },
                date: text(value, "published_at").chars().take(10).collect(),
                notes: text(value, "body").replace("\r\n", "\n"),
                url: text(value, "html_url"),
                tag,
            }
        })
        .collect();
    releases.sort_by(|a, b| version(&b.tag).cmp(&version(&a.tag)));
    Ok(releases)
}

fn version(tag: &str) -> Vec<u64> {
    tag.trim_start_matches(|ch: char| !ch.is_ascii_digit())
        .split(|ch: char| !ch.is_ascii_digit())
        .take(3)
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

fn is_newer(tag: &str, current: &str) -> bool {
    let tag = version(tag);
    !tag.is_empty() && tag > version(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v1.1.0", "1.0.0"));
        assert!(is_newer("1.0.10", "1.0.9"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("nightly", "1.0.0"));
    }

    #[test]
    fn parses_releases_newest_first_with_their_program() {
        let body = format!(
            r#"[
            {{"tag_name": "v1.0.0", "name": "", "published_at": "2026-09-01T10:00:00Z",
             "body": "First", "html_url": "https://example.com/1", "draft": false}},
            {{"tag_name": "v1.2.0", "name": "Big one", "published_at": "2026-10-01T10:00:00Z",
             "body": "Second\r\nline", "html_url": "https://example.com/2", "draft": false,
             "assets": [{{"name": "notes.txt", "browser_download_url": "https://example.com/n"}},
                        {{"name": "{ASSET_NAME}", "browser_download_url": "https://example.com/exe"}}]}},
            {{"tag_name": "v9.0.0", "name": "Draft", "draft": true}}
        ]"#
        );
        let releases = parse(&body).unwrap();
        assert_eq!(releases.len(), 2);
        assert_eq!(releases[0].name, "Big one");
        assert_eq!(releases[0].date, "2026-10-01");
        assert_eq!(releases[0].notes, "Second\nline");
        assert_eq!(
            releases[0].asset.as_deref(),
            Some("https://example.com/exe")
        );
        assert_eq!(releases[1].asset, None);
    }
}
