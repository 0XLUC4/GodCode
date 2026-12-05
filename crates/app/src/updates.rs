use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, FontWeight, HighlightStyle, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    StyledText, Window, div, px,
};

use crate::icon;
use crate::lite::{Color32, Context};
use crate::ui::{self, pal};

const REPO: &str = "0XLUC4/GodCode";
const ASSET_NAME: &str = "GodCode-windows-x64.exe";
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

// ------------------------------------------------------------------- the window

impl Updates {
    pub fn is_open(&self) -> bool {
        self.with(|inner| inner.open).unwrap_or(false)
    }

    pub fn close(&self) {
        self.with(|inner| inner.open = false);
    }

    /// Whether the new version is in place and the app is to close now, to restart in it.
    pub fn take_close_now(&self) -> bool {
        self.with(|inner| std::mem::take(&mut inner.close_now))
            .unwrap_or(false)
    }

    /// The button of the menu bar, with a dot when a newer version is out.
    pub fn button(&self, ctx: &Context) -> Stateful<Div> {
        let p = pal();
        let newest = self.newest();
        let tip: SharedString = match &newest {
            Some(release) => format!("Update available: {}", release.tag).into(),
            None => "Updates".into(),
        };
        let shared = self.clone();
        let ctx = ctx.clone();
        div()
            .id("updates")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(22.0))
            .rounded(px(6.0))
            .text_color(p.text_dim)
            .cursor_pointer()
            .hover(move |style| style.bg(p.hover).text_color(p.text))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(ui::icon(icon::ARROW_CIRCLE_UP))
            .when(newest.is_some(), |button| {
                button.child(
                    div()
                        .absolute()
                        .top(px(1.0))
                        .right(px(1.0))
                        .size(px(7.0))
                        .rounded_full()
                        .bg(ui::hsla(DOWNLOAD_BLUE)),
                )
            })
            .on_click(move |_, window, _| {
                shared.open(&ctx);
                window.refresh();
            })
    }

    /// The window of the versions, when it is open.
    pub fn render(&self, ctx: &Context) -> Option<AnyElement> {
        if !self.is_open() {
            return None;
        }
        let shared = self.clone();
        let dismiss = move |window: &mut Window, _: &mut App| {
            shared.close();
            window.refresh();
        };
        let shared = self.clone();
        let close = ui::button("updates-close", "Close").on_click(move |_, window, _| {
            shared.close();
            window.refresh();
        });
        let dialog = ui::dialog("updates-window", "", 460.0, dismiss.clone())
            .children(self.body(ctx))
            .child(div().flex().child(close));
        Some(ui::backdrop(dialog, dismiss).into_any_element())
    }

    fn body(&self, ctx: &Context) -> Vec<AnyElement> {
        let p = pal();
        let mut parts = vec![
            div()
                .text_size(px(18.0))
                .font_weight(FontWeight::BOLD)
                .child(ui::with_icon(icon::ARROW_CIRCLE_UP, "Updates"))
                .into_any_element(),
        ];
        let current = env!("CARGO_PKG_VERSION");
        let Some(check) = self.with(|inner| inner.check.clone()) else {
            return parts;
        };
        match check {
            Check::Idle | Check::Loading => parts.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Spinner::new())
                    .child("Looking for new versions…")
                    .into_any_element(),
            ),
            Check::Failed(err) => {
                let shared = self.clone();
                let ctx = ctx.clone();
                let again = ui::button("updates-again", "Try again").on_click(move |_, window, _| {
                    shared.check(&ctx);
                    window.refresh();
                });
                parts.push(div().text_color(p.error).child(err).into_any_element());
                parts.push(div().flex().child(again).into_any_element());
            }
            Check::Ready(releases) => {
                let newest = releases.iter().find(|release| release.is_newer());
                let status = match newest {
                    Some(release) => format!("{} is out. You have version {current}.", release.tag),
                    None => format!("You have the latest version ({current})."),
                };
                parts.push(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(status)
                        .into_any_element(),
                );
                if releases.is_empty() {
                    parts.push(ui::dim("No release published yet.").into_any_element());
                }
                let latest = newest.map(|release| release.tag.clone());
                let listed = releases.iter().enumerate().map(|(index, release)| {
                    let latest = latest.as_deref() == Some(release.tag.as_str());
                    self.release(ctx, index, release, latest)
                });
                parts.push(
                    div()
                        .id("updates-releases")
                        .flex()
                        .flex_col()
                        .gap_2()
                        .max_h(px(380.0))
                        .overflow_y_scroll()
                        .children(listed)
                        .into_any_element(),
                );
            }
        }
        let all = format!("https://github.com/{REPO}/releases");
        parts.push(link("updates-all", "All releases on GitHub", all).into_any_element());
        parts
    }

    /// A release: its name, its date, its notes, and how to get it.
    fn release(&self, ctx: &Context, index: usize, release: &Release, latest: bool) -> AnyElement {
        let p = pal();
        let title = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .child(release.name.clone()),
            )
            .when(release.is_newer(), |title| {
                title.child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(ui::hsla(DOWNLOAD_BLUE))
                        .child("New"),
                )
            });
        let mut part = div()
            .flex()
            .flex_col()
            .gap_1()
            .pt_2()
            .border_t_1()
            .border_color(p.border)
            .child(title)
            .child(ui::dim(format!("{} · {}", release.tag, release.date)).text_xs());
        if !release.notes.is_empty() {
            part = part.child(notes(&release.notes));
        }
        match (&release.asset, latest && CAN_INSTALL) {
            (Some(asset), true) => part = part.child(self.install_row(ctx, asset)),
            _ if !release.url.is_empty() => {
                let label = format!("{}  View on GitHub", icon::ARROW_SQUARE_OUT);
                part = part.child(link(("updates-release", index), label, release.url.clone()));
            }
            _ => {}
        }
        part.into_any_element()
    }

    fn install_row(&self, ctx: &Context, asset: &str) -> AnyElement {
        let p = pal();
        let Some(state) = self.with(|inner| inner.install.clone()) else {
            return div().into_any_element();
        };
        if matches!(state, Install::Downloading) {
            let said = format!(
                "Downloading the update… {} restarts when it is done.",
                crate::APP_NAME
            );
            return div()
                .flex()
                .items_center()
                .gap_2()
                .child(Spinner::new())
                .child(said)
                .into_any_element();
        }
        let tip: SharedString =
            format!("Replace {} with this version and restart", crate::APP_NAME).into();
        let shared = self.clone();
        let ctx = ctx.clone();
        let url = asset.to_owned();
        let blue = ui::hsla(DOWNLOAD_BLUE);
        let install = div()
            .id("updates-install")
            .flex()
            .items_center()
            .h(px(30.0))
            .px_3()
            .rounded(px(6.0))
            .cursor_pointer()
            .bg(blue)
            .text_color(ui::hsla(Color32::WHITE))
            .font_weight(FontWeight::BOLD)
            .hover(move |style| style.bg(ui::alpha(blue, 0.85)))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(ui::with_icon(icon::DOWNLOAD_SIMPLE, "Download and install"))
            .on_click(move |_, window, _| {
                shared.install(&ctx, url.clone());
                window.refresh();
            });
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .pt_1()
            .child(install)
            .when_some(
                match state {
                    Install::Failed(err) => Some(err),
                    _ => None,
                },
                |row, err| row.child(div().text_color(p.error).child(err)),
            )
            .into_any_element()
    }
}

/// A line of text that opens `url` in the browser.
fn link(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    url: String,
) -> Stateful<Div> {
    let p = pal();
    div()
        .id(id)
        .text_color(p.accent_text)
        .cursor_pointer()
        .hover(|style| style.underline())
        .child(label.into())
        .on_click(move |_, _, cx| cx.open_url(&url))
}

/// The notes of a release, written in a little Markdown: headings, bullets, `**bold**`.
fn notes(text: &str) -> Div {
    let mut lines = div().flex().flex_col().gap_0p5();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            lines = lines.child(div().h(px(4.0)));
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix('#') {
            let heading = heading.trim_start_matches('#').trim();
            lines = lines.child(div().text_size(px(15.0)).child(rich(heading, true)));
            continue;
        }
        let bullet = ["- ", "* ", "+ "]
            .iter()
            .find_map(|marker| trimmed.strip_prefix(marker));
        lines = lines.child(match bullet {
            Some(item) => div()
                .flex()
                .gap_2()
                .child(div().flex_none().child("•"))
                .child(div().flex_1().min_w_0().child(rich(item, false))),
            None => div().child(rich(trimmed, false)),
        });
    }
    lines
}

/// `line` with what stands between `**` in bold, all of it when `all_bold`.
fn rich(line: &str, all_bold: bool) -> StyledText {
    let bold = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        ..HighlightStyle::default()
    };
    let mut text = String::new();
    let mut highlights = Vec::new();
    for (index, part) in line.split("**").enumerate() {
        let start = text.len();
        text.push_str(&part.replace('`', ""));
        if (all_bold || index % 2 == 1) && text.len() > start {
            highlights.push((start..text.len(), bold));
        }
    }
    StyledText::new(text).with_highlights(highlights)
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
