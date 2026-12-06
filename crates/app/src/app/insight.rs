//! What the other editors leave to extensions: secrets stopped before a commit, the ports
//! in use and their programs, a look through the whole project, and a pretend API served
//! from the answers written in a `.http` file.

use std::collections::HashMap;

use codeeditor_core::mock::{self, MockServer, Route};
use codeeditor_core::ports::{self, Listener};
use codeeditor_core::secrets;
use codeeditor_core::xray::{self, Dependency, Registry};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

use super::view::Cx;
use super::windows::{Frame, checkbox, code, enabled, error, grid, link, spinner, waiting};
use super::*;
use crate::ui::{self, pal};

/// Seconds between two looks at the ports while their window is open.
const PORTS_EVERY: f64 = 3.0;
/// Files bigger than this are counted, not read.
const READ_LIMIT: u64 = 2 * 1024 * 1024;
/// Dependencies asked about online, at most.
const MAX_ASKED: usize = 150;

#[derive(Default)]
pub(super) struct Insight {
    secrets: Option<Secrets>,
    /// The next commit goes on although secrets were found: the user said so.
    allow_commit: bool,
    ports: Option<Ports>,
    xray: Option<Xray>,
    mock: Option<Mock>,
}

/// A line that looks like a secret.
#[derive(Clone)]
struct Leak {
    /// Relative to the folder, with `/`.
    shown: String,
    path: PathBuf,
    /// 1-based; 0 for a whole file.
    line: usize,
    kind: &'static str,
    masked: String,
}

struct Secrets {
    found: Vec<Leak>,
    /// Stopped a commit (and whether it was to push after).
    commit: Option<bool>,
    scanning: Option<Receiver<(usize, Vec<Leak>)>>,
    /// Files looked at by the last scan.
    looked: usize,
}

#[derive(Default)]
struct Ports {
    list: Vec<Listener>,
    error: Option<String>,
    asking: Option<Receiver<Result<Vec<Listener>, String>>>,
    asked_at: f64,
    filter: String,
    /// Windows' own services are listed too.
    system: bool,
    /// Asked once more before a program is ended.
    ending: Option<u32>,
}

struct Report {
    files: usize,
    lines: usize,
    bytes: u64,
    languages: Vec<(String, usize, usize)>,
    biggest: Vec<(String, PathBuf, u64, usize)>,
    notes: Vec<(String, usize)>,
    dependencies: Vec<(String, Dependency)>,
}

/// A dependency as a registry knows it.
type Package = (Registry, String);
/// The latest version of a package, or why it is not known.
type Latest = Result<String, String>;

#[derive(Default)]
struct Xray {
    report: Option<Report>,
    asking: Option<Receiver<Report>>,
    /// Latest version per registry and name, as the registry answered.
    latest: HashMap<Package, Latest>,
    checking: Option<Receiver<(Package, Latest)>>,
}

struct Mock {
    path: PathBuf,
    /// The port as typed.
    port: String,
    server: Option<MockServer>,
    routes: Vec<Route>,
    error: Option<String>,
    read_at: f64,
    /// The list of requests, kept scrolled to the last one; how many it showed.
    log: ScrollHandle,
    logged: usize,
}

/// Files that can be committed: tracked or new, without what Git ignores. Without Git,
/// every file under the folder.
fn project_files(root: &Path) -> Vec<(String, PathBuf)> {
    let listed = tools::git(root, &["ls-files", "-co", "--exclude-standard", "-z"]);
    match listed {
        Ok(text) if !text.is_empty() => text
            .split('\0')
            .filter(|name| !name.is_empty())
            .map(|name| (name.to_owned(), root.join(name)))
            .filter(|(_, path)| path.is_file())
            .collect(),
        _ => search::files(root, &AtomicBool::new(false))
            .into_iter()
            .map(|path| {
                let shown = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                (shown, path)
            })
            .collect(),
    }
}

fn read_text(path: &Path) -> Option<String> {
    let size = std::fs::metadata(path).ok()?.len();
    if size > READ_LIMIT {
        return None;
    }
    Some(codeeditor_core::decode(&std::fs::read(path).ok()?)?.text)
}

fn leaks_in(shown: &str, path: &Path, text: &str) -> Vec<Leak> {
    let mut found = Vec::new();
    if secrets::is_secret_file(shown) {
        found.push(Leak {
            shown: shown.to_owned(),
            path: path.to_path_buf(),
            line: 0,
            kind: "A file made to hold secrets",
            masked: String::new(),
        });
    }
    found.extend(secrets::scan(text).into_iter().map(|finding| Leak {
        shown: shown.to_owned(),
        path: path.to_path_buf(),
        line: finding.line,
        kind: finding.kind,
        masked: finding.masked,
    }));
    found
}

/// What the registry says is the newest stable version.
fn latest_version(registry: Registry, name: &str) -> Result<String, String> {
    let url = match registry {
        Registry::Crates => format!("https://crates.io/api/v1/crates/{name}"),
        Registry::Npm => format!(
            "https://registry.npmjs.org/{}/latest",
            name.replace('/', "%2F")
        ),
    };
    let body = ureq::get(&url)
        .header(
            "User-Agent",
            format!(
                "{APP_NAME}/{} (dependency check)",
                env!("CARGO_PKG_VERSION")
            ),
        )
        .call()
        .map_err(|err| err.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|err| err.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|err| err.to_string())?;
    let version = match registry {
        Registry::Crates => json["crate"]["max_stable_version"]
            .as_str()
            .or_else(|| json["crate"]["max_version"].as_str()),
        Registry::Npm => json["version"].as_str(),
    };
    version
        .map(str::to_owned)
        .ok_or_else(|| "No version given".to_owned())
}

impl GodApp {
    // ------------------------------------------------------------ secrets

    /// Look at the ticked files before they are committed. True when the commit must wait.
    pub(super) fn secrets_stop_commit(&mut self, root: &Path, push: bool) -> bool {
        if std::mem::take(&mut self.insight.allow_commit) {
            return false;
        }
        let ticked: Vec<String> = self
            .repo
            .iter()
            .flat_map(|repo| &repo.changes)
            .filter(|change| change.state != git::State::Deleted)
            .filter(|change| !self.left_out.contains(&change.path))
            .map(|change| change.path.clone())
            .collect();
        let found: Vec<Leak> = ticked
            .iter()
            .flat_map(|shown| {
                let path = root.join(shown);
                leaks_in(shown, &path, &self.text_of(&path))
            })
            .collect();
        if found.is_empty() {
            return false;
        }
        self.insight.secrets = Some(Secrets {
            found,
            commit: Some(push),
            scanning: None,
            looked: ticked.len(),
        });
        true
    }

    pub(super) fn scan_secrets(&mut self, ctx: &Context) {
        let Some(root) = self.folder() else {
            self.toasts.error("Open a folder first");
            return;
        };
        let (sender, receiver) = channel();
        let waking = ctx.clone();
        std::thread::spawn(move || {
            let files = project_files(&root);
            let mut found = Vec::new();
            for (shown, path) in &files {
                if let Some(text) = read_text(path) {
                    found.extend(leaks_in(shown, path, &text));
                }
            }
            let _ = sender.send((files.len(), found));
            waking.request_repaint();
        });
        self.insight.secrets = Some(Secrets {
            found: Vec::new(),
            commit: None,
            scanning: Some(receiver),
            looked: 0,
        });
    }

    fn open_leak(&mut self, ctx: &Context, leak: &Leak) {
        self.record_jump();
        if self.open_file(ctx, &leak.path)
            && leak.line > 0
            && let Some(tab) = self.tabs.get_mut(self.active)
        {
            let start = codeeditor_core::line_start(&tab.text, leak.line);
            tab.select(ctx, start..start);
        }
    }

    // ------------------------------------------------------------ ports

    pub(super) fn open_ports(&mut self, ctx: &Context) {
        self.insight.ports = Some(Ports::default());
        self.ask_ports(ctx);
    }

    fn ask_ports(&mut self, ctx: &Context) {
        let Some(shown) = &mut self.insight.ports else {
            return;
        };
        if shown.asking.is_some() {
            return;
        }
        let (sender, receiver) = channel();
        let waking = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(ports::listening());
            waking.request_repaint();
        });
        shown.asking = Some(receiver);
        shown.asked_at = ctx.input(|input| input.time);
    }

    // ------------------------------------------------------------ project X-ray

    pub(super) fn open_xray(&mut self, ctx: &Context) {
        let Some(root) = self.folder() else {
            self.toasts.error("Open a folder first");
            return;
        };
        let (sender, receiver) = channel();
        let waking = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(survey(&root));
            waking.request_repaint();
        });
        self.insight.xray = Some(Xray {
            asking: Some(receiver),
            ..Xray::default()
        });
    }

    fn check_versions(&mut self, ctx: &Context) {
        let Some(shown) = &mut self.insight.xray else {
            return;
        };
        let Some(report) = &shown.report else {
            return;
        };
        let mut asked: Vec<(Registry, String)> = Vec::new();
        for (_, dependency) in &report.dependencies {
            let key = (dependency.registry, dependency.name.clone());
            if !asked.contains(&key) && asked.len() < MAX_ASKED {
                asked.push(key);
            }
        }
        let (sender, receiver) = channel();
        let waking = ctx.clone();
        std::thread::spawn(move || {
            for key in asked {
                let answer = latest_version(key.0, &key.1);
                if sender.send((key, answer)).is_err() {
                    return;
                }
                waking.request_repaint();
            }
        });
        shown.checking = Some(receiver);
    }

    // ------------------------------------------------------------ mock API

    pub(super) fn open_mock(&mut self) {
        let from_tab = self.tabs.get(self.active).and_then(|tab| {
            let path = tab.path.clone()?;
            let is_http = path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("http") || ext.eq_ignore_ascii_case("rest")
            });
            is_http.then_some(path)
        });
        let Some(path) = from_tab else {
            self.toasts
                .error("Open a .http file first: its answers become the API");
            return;
        };
        let routes = mock::parse(&self.text_of(&path));
        self.insight.mock = Some(Mock {
            path,
            port: "4010".to_owned(),
            server: None,
            routes,
            error: None,
            read_at: 0.0,
            log: ScrollHandle::new(),
            logged: 0,
        });
    }
}

/// Programs of Windows itself, hidden unless asked for: what is left are the servers of
/// the user.
fn is_system(listener: &Listener) -> bool {
    const SYSTEM: [&str; 9] = [
        "system",
        "svchost.exe",
        "lsass.exe",
        "wininit.exe",
        "services.exe",
        "spoolsv.exe",
        "smss.exe",
        "csrss.exe",
        "winlogon.exe",
    ];
    listener.pid <= 4 || SYSTEM.contains(&listener.process.to_lowercase().as_str())
}

fn human_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// Read the whole project once: languages, sizes, notes, dependencies.
fn survey(root: &Path) -> Report {
    let files = project_files(root);
    let mut languages = xray::Languages::default();
    let mut sizes = Vec::new();
    let mut notes: HashMap<String, usize> = HashMap::new();
    let mut dependencies = Vec::new();
    let mut lines = 0;
    let mut bytes = 0;
    for (shown, path) in &files {
        let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
        bytes += size;
        let Some(text) = read_text(path) else {
            sizes.push((shown.clone(), path.clone(), size, 0));
            continue;
        };
        let count = xray::code_lines(&text);
        lines += count;
        let language = Language::of(path).name;
        languages.add(language, count);
        for note in xray::notes(&text) {
            *notes.entry(note.tag).or_default() += 1;
        }
        let name = shown.rsplit('/').next().unwrap_or(shown);
        let found = match name {
            "Cargo.toml" => xray::cargo_dependencies(&text),
            "package.json" => xray::npm_dependencies(&text),
            _ => Vec::new(),
        };
        dependencies.extend(
            found
                .into_iter()
                .map(|dependency| (shown.clone(), dependency)),
        );
        sizes.push((shown.clone(), path.clone(), size, count));
    }
    sizes.sort_by(|a, b| b.2.cmp(&a.2));
    sizes.truncate(10);
    let mut notes: Vec<(String, usize)> = notes.into_iter().collect();
    notes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Report {
        files: files.len(),
        lines,
        bytes,
        languages: languages.sorted(),
        biggest: sizes,
        notes,
        dependencies,
    }
}

// ------------------------------------------------------------------ the windows

/// A list title, as `LANGUAGES`.
fn section(text: impl Into<SharedString>) -> Div {
    ui::heading(text).pt_2()
}

fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui_kit::AnyView {
    let text = text.into();
    move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}

impl GodApp {
    pub(super) fn secrets_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let shown = self.insight.secrets.as_mut()?;
        if let Some(Ok((looked, found))) = shown.scanning.as_ref().map(Receiver::try_recv) {
            shown.scanning = None;
            shown.looked = looked;
            shown.found = found;
        }
        let p = pal();
        let body = if shown.scanning.is_some() {
            waiting("Looking through every file that can be committed…")
        } else if shown.found.is_empty() {
            let text = format!("No secret found in {} files.", shown.looked);
            ui::with_icon(icon::SHIELD_CHECK, text).font_weight(FontWeight::SEMIBOLD)
        } else {
            let title = match shown.commit {
                Some(_) => "The commit waits: these lines look like secrets.".to_owned(),
                None if shown.found.len() == 1 => "1 line looks like a secret.".to_owned(),
                None => format!("{} lines look like secrets.", shown.found.len()),
            };
            let rows = shown
                .found
                .iter()
                .enumerate()
                .map(|(index, leak)| {
                    let place = match leak.line {
                        0 => leak.shown.clone(),
                        line => format!("{}:{line}", leak.shown),
                    };
                    let jump = leak.clone();
                    vec![
                        link(("secret", index), place)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                let ctx = this.ctx.clone();
                                this.open_leak(&ctx, &jump);
                                cx.notify();
                            }))
                            .into_any_element(),
                        div().child(leak.kind).into_any_element(),
                        code(leak.masked.clone(), cx)
                            .text_color(p.text_dim)
                            .into_any_element(),
                    ]
                })
                .collect();
            let hint = format!(
                "Move them to a file Git ignores, or write {} on a line that is meant to stay.",
                secrets::ALLOW_MARKER
            );
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(error(title).font_weight(FontWeight::SEMIBOLD))
                .child(ui::dim(hint))
                .child(grid(3, None, rows))
                .when_some(shown.commit, |body, push| {
                    let label = if push { "Commit and Push anyway" } else { "Commit anyway" };
                    let commit = cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.insight.allow_commit = true;
                        this.insight.secrets = None;
                        let ctx = this.ctx.clone();
                        this.commit(&ctx, push);
                        cx.notify();
                    });
                    body.child(
                        div()
                            .flex()
                            .pt_2()
                            .child(ui::button("secrets-commit", label).on_click(commit)),
                    )
                })
        };
        let frame = Frame::new("secrets-window", "Secrets", 760.0, 420.0).glyph(icon::SHIELD_WARNING);
        Some(self.floating(frame, body, |app| app.insight.secrets = None, window, cx))
    }

    pub(super) fn ports_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let shown = self.insight.ports.as_mut()?;
        if let Some(Ok(answer)) = shown.asking.as_ref().map(Receiver::try_recv) {
            shown.asking = None;
            match answer {
                Ok(list) => {
                    shown.list = list;
                    shown.error = None;
                }
                Err(err) => shown.error = Some(err),
            }
        }
        let ctx = self.ctx.clone();
        if ctx.input(|input| input.time) - shown.asked_at > PORTS_EVERY {
            self.ask_ports(&ctx);
        }
        let shown = self.insight.ports.as_mut()?;
        let filter = self.fields.bind(
            Id::new("ports-filter"),
            &mut shown.filter,
            window,
            cx,
            |state| state.placeholder("Port or program"),
            |app| &mut app.fields,
        );
        let refresh = cx.listener(|this, _: &ClickEvent, _, cx| {
            let ctx = this.ctx.clone();
            this.ask_ports(&ctx);
            cx.notify();
        });
        let system = cx.listener(|this, checked: &bool, _, cx| {
            if let Some(shown) = &mut this.insight.ports {
                shown.system = *checked;
            }
            cx.notify();
        });
        let bar = div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().w(px(220.0)).child(ui::input(&filter)))
            .child(checkbox("ports-system", "Windows services", shown.system, system))
            .child(
                ui::icon_text_button("ports-refresh", icon::ARROWS_CLOCKWISE, "Refresh")
                    .on_click(refresh),
            )
            .when(shown.asking.is_some(), |bar| bar.child(spinner()));
        let needle = shown.filter.trim().to_lowercase();
        let listed: Vec<&Listener> = shown
            .list
            .iter()
            .filter(|listener| shown.system || !is_system(listener))
            .filter(|listener| {
                needle.is_empty()
                    || listener.port.to_string().contains(&needle)
                    || listener.process.to_lowercase().contains(&needle)
            })
            .collect();
        let count = format!("{} ports listen on this computer", listed.len());
        let rows = listed
            .into_iter()
            .enumerate()
            .map(|(index, listener)| {
                let reach = if listener.public() { "The network" } else { "This computer" };
                let (pid, url) = (listener.pid, listener.url());
                let open = ui::icon_text_button(("port-open", index), icon::ARROW_SQUARE_OUT, "Open")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Err(err) = tools::open_in_browser(&url)
                            && let Some(shown) = &mut this.insight.ports
                        {
                            shown.error = Some(err);
                        }
                        cx.notify();
                    }));
                let label = match shown.ending == Some(pid) {
                    true => "Sure? End it",
                    false => "End",
                };
                let end = ui::icon_text_button(("port-end", index), icon::X_CIRCLE, label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.end_program(pid);
                        cx.notify();
                    }));
                vec![
                    code(listener.port.to_string(), cx)
                        .font_weight(FontWeight::BOLD)
                        .into_any_element(),
                    div()
                        .id(("port-reach", index))
                        .child(reach)
                        .tooltip(tooltip(listener.address.clone()))
                        .into_any_element(),
                    div().child(listener.process.clone()).into_any_element(),
                    ui::dim(pid.to_string()).into_any_element(),
                    div().flex().gap_1().child(open).child(end).into_any_element(),
                ]
            })
            .collect();
        let header = ["Port", "Reached from", "Program", "PID", ""].map(SharedString::from);
        let body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(bar)
            .when_some(shown.error.clone(), |body, err| body.child(error(err)))
            .child(ui::dim(count))
            .child(grid(5, Some(header.into()), rows));
        let frame = Frame::new("ports-window", "Ports in use", 760.0, 480.0).glyph(icon::PLUGS);
        Some(self.floating(frame, body, |app| app.insight.ports = None, window, cx))
    }

    /// The first click on End asks again; the second ends the program.
    fn end_program(&mut self, pid: u32) {
        let Some(shown) = &mut self.insight.ports else {
            return;
        };
        if shown.ending != Some(pid) {
            shown.ending = Some(pid);
            return;
        }
        shown.ending = None;
        match ports::kill(pid) {
            Ok(()) => self.toasts.success(format!("Ended process {pid}")),
            Err(err) => self.toasts.error(err),
        }
        let ctx = self.ctx.clone();
        self.ask_ports(&ctx);
    }

    pub(super) fn xray_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let shown = self.insight.xray.as_mut()?;
        if let Some(Ok(report)) = shown.asking.as_ref().map(Receiver::try_recv) {
            shown.asking = None;
            shown.report = Some(report);
        }
        if let Some(receiver) = &shown.checking {
            loop {
                match receiver.try_recv() {
                    Ok((key, answer)) => {
                        shown.latest.insert(key, answer);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        shown.checking = None;
                        break;
                    }
                }
            }
        }
        let frame =
            Frame::new("xray-window", "Project X-ray", 820.0, 620.0).glyph(icon::CHART_PIE_SLICE);
        let Some(report) = &shown.report else {
            let body = waiting("Reading every file of the project…");
            return Some(self.floating(frame, body, |app| app.insight.xray = None, window, cx));
        };
        let p = pal();
        let summary = format!(
            "{} files  ·  {} lines of code  ·  {}",
            report.files,
            report.lines,
            human_size(report.bytes)
        );
        let most = report.languages.first().map_or(1, |entry| entry.2.max(1));
        let languages = report
            .languages
            .iter()
            .take(12)
            .map(|(language, files, lines)| {
                let share = *lines as f32 / most as f32;
                let bar = div()
                    .w(px(220.0))
                    .h(px(8.0))
                    .rounded(px(3.0))
                    .bg(p.border)
                    .child(div().h_full().w(px(220.0 * share)).rounded(px(3.0)).bg(p.accent));
                let plural = if *files == 1 { "" } else { "s" };
                vec![
                    div().child(language.clone()).into_any_element(),
                    bar.into_any_element(),
                    ui::dim(format!("{lines} lines  ·  {files} file{plural}")).into_any_element(),
                ]
            })
            .collect();
        let biggest = report.biggest.iter().enumerate().map(|(index, (shown_path, path, size, lines))| {
            let path = path.clone();
            let open = cx.listener(move |this, _: &ClickEvent, _, cx| {
                let ctx = this.ctx.clone();
                this.record_jump();
                this.open_file(&ctx, &path);
                cx.notify();
            });
            div()
                .flex()
                .gap_2()
                .child(link(("xray-file", index), shown_path.clone()).on_click(open))
                .child(ui::dim(format!("{}  ·  {lines} lines", human_size(*size))))
        });
        let biggest: Vec<Div> = biggest.collect();
        let notes = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .when(report.notes.is_empty(), |notes| notes.child("None"))
            .children(report.notes.iter().map(|(tag, count)| {
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{tag} {count}"))
            }))
            .when(!report.notes.is_empty(), |notes| {
                let todo = GodApp::on_cmd(Cmd::Todo, cx);
                notes.child(ui::button("xray-todo", "Open the TODO list").on_click(todo))
            });
        let checking = shown.checking.is_some();
        let check = ui::icon_text_button("xray-check", icon::PACKAGE, "Check versions online")
            .tooltip(tooltip("Asks crates.io and the npm registry for their latest versions"));
        let check = enabled(check, !checking).when(!checking, |button| {
            button.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let ctx = this.ctx.clone();
                this.check_versions(&ctx);
                cx.notify();
            }))
        });
        let dependencies_title = div()
            .flex()
            .items_center()
            .gap_2()
            .child(section(format!("DEPENDENCIES ({})", report.dependencies.len())))
            .when(!report.dependencies.is_empty(), |title| {
                title.child(check).when(checking, |title| title.child(spinner()))
            });
        let is_outdated = |dependency: &Dependency| {
            let key = (dependency.registry, dependency.name.clone());
            matches!(shown.latest.get(&key), Some(Ok(latest)) if xray::is_outdated(&dependency.requirement, latest))
        };
        let outdated = report
            .dependencies
            .iter()
            .filter(|(_, dependency)| is_outdated(dependency))
            .count();
        let answered = shown.latest.values().filter(|answer| answer.is_ok()).count();
        let failed = shown.latest.values().find_map(|answer| answer.as_ref().err());
        let verdict = if answered > 0 && !checking {
            let text = match outdated {
                0 => "Every dependency is on its latest major version.".to_owned(),
                1 => "1 has a new major version.".to_owned(),
                count => format!("{count} have a new major version."),
            };
            Some(div().font_weight(FontWeight::SEMIBOLD).child(text))
        } else if let (0, Some(err)) = (answered, failed) {
            Some(error(format!("The registries did not answer: {err}")))
        } else {
            None
        };
        let dependencies = report
            .dependencies
            .iter()
            .enumerate()
            .map(|(index, (manifest, dependency))| {
                let key = (dependency.registry, dependency.name.clone());
                let latest = match shown.latest.get(&key) {
                    Some(Ok(latest)) if is_outdated(dependency) => error(format!("{latest}  new major"))
                        .font_weight(FontWeight::SEMIBOLD)
                        .into_any_element(),
                    Some(Ok(latest)) => ui::dim(latest.clone()).into_any_element(),
                    Some(Err(err)) => ui::dim("?")
                        .id(("xray-unknown", index))
                        .tooltip(tooltip(err.clone()))
                        .into_any_element(),
                    None => div().into_any_element(),
                };
                vec![
                    code(dependency.name.clone(), cx).into_any_element(),
                    ui::dim(manifest.clone()).into_any_element(),
                    div().child(dependency.requirement.clone()).into_any_element(),
                    latest,
                    ui::dim(if dependency.dev { "dev" } else { "" }).into_any_element(),
                ]
            })
            .collect();
        let body = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(summary))
            .child(section("LANGUAGES"))
            .child(grid(3, None, languages))
            .child(section("BIGGEST FILES"))
            .children(biggest)
            .child(section("NOTES LEFT IN THE CODE"))
            .child(notes)
            .child(dependencies_title)
            .children(verdict)
            .child(grid(5, None, dependencies));
        Some(self.floating(frame, body, |app| app.insight.xray = None, window, cx))
    }

    pub(super) fn mock_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        // The answers follow the file as it is edited.
        let now = self.ctx.input(|input| input.time);
        let path = self.insight.mock.as_ref()?.path.clone();
        let reread = self.insight.mock.as_ref()?.read_at;
        let routes = (now - reread > 1.0).then(|| mock::parse(&self.text_of(&path)));
        let shown = self.insight.mock.as_mut()?;
        if let Some(routes) = routes {
            shown.read_at = now;
            if routes != shown.routes {
                if let Some(server) = &shown.server {
                    server.set_routes(routes.clone());
                }
                shown.routes = routes;
            }
        }
        let port = self.fields.bind(
            Id::new("mock-port"),
            &mut shown.port,
            window,
            cx,
            |state| state,
            |app| &mut app.fields,
        );
        let p = pal();
        let serving = match &shown.server {
            Some(server) => {
                let url = server.url();
                let (opened, copied) = (url.clone(), url.clone());
                let stop = cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(shown) = &mut this.insight.mock {
                        shown.server = None;
                    }
                    cx.notify();
                });
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        ui::with_icon(icon::BROADCAST, "Serving").font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(link("mock-url", url).on_click(move |_, _, _| {
                        let _ = tools::open_in_browser(&opened);
                    }))
                    .child(
                        ui::small_icon_button("mock-copy", icon::COPY, "Copy the address")
                            .on_click(move |_, _, cx| {
                                let copied = gpui_kit::ClipboardItem::new_string(copied.clone());
                                cx.write_to_clipboard(copied);
                            }),
                    )
                    .child(
                        ui::icon_text_button("mock-stop", icon::STOP, "Stop")
                            .on_click(stop),
                    )
            }
            None => {
                let ready = !shown.routes.is_empty();
                let start = ui::icon_text_button("mock-start", icon::PLAY, "Start");
                let start = enabled(start, ready).when(ready, |button| {
                    button.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.start_mock();
                        cx.notify();
                    }))
                });
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child("Port")
                    .child(div().w(px(90.0)).child(ui::input(&port)))
                    .child(start)
            }
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(ui::dim(format!("Answers from {}", file_name(&shown.path))))
            .child(serving)
            .when_some(shown.error.clone(), |body, err| body.child(error(err)));
        if shown.routes.is_empty() {
            let example = "### One user\nGET /users/{id}\n\nHTTP/1.1 200 OK\n\
                           Content-Type: application/json\n\n{\"id\": 1, \"name\": \"Ada\"}";
            let font = ui::code_font(cx);
            body = body
                .child("No answer in this file yet. Write one under a request:")
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .font_family(font)
                        .children(example.lines().map(|line| div().min_h(px(16.0)).child(line))),
                );
        } else {
            let routes = shown
                .routes
                .iter()
                .map(|route| {
                    vec![
                        code(format!("{} {}", route.method, route.path), cx)
                            .font_weight(FontWeight::SEMIBOLD)
                            .into_any_element(),
                        div()
                            .child(format!("{} {}", route.status, route.reason))
                            .into_any_element(),
                        ui::dim(route.name.clone()).into_any_element(),
                    ]
                })
                .collect();
            body = body
                .child(section(format!("ROUTES ({})", shown.routes.len())))
                .child(grid(3, None, routes));
        }
        if let Some(server) = &shown.server {
            let log = server.log();
            // Kept on the last request as new ones come.
            if log.len() != shown.logged {
                shown.logged = log.len();
                shown.log.scroll_to_bottom();
            }
            let hits = log.iter().rev().take(100).rev().map(|hit| {
                let color = if hit.status >= 400 { p.error } else { p.text };
                div()
                    .text_color(color)
                    .child(format!("{} {}  →  {}", hit.method, hit.path, hit.status))
            });
            body = body
                .child(section(format!("REQUESTS ({})", log.len())))
                .child(
                    div()
                        .id("mock-log")
                        .flex()
                        .flex_col()
                        .max_h(px(200.0))
                        .overflow_y_scroll()
                        .track_scroll(&shown.log)
                        .font_family(ui::code_font(cx))
                        .children(hits),
                );
        }
        let frame = Frame::new("mock-window", "Mock API", 680.0, 520.0).glyph(icon::BROADCAST);
        Some(self.floating(frame, body, |app| app.insight.mock = None, window, cx))
    }

    /// Serve the answers of the file on the port typed.
    fn start_mock(&mut self) {
        let Some(shown) = &mut self.insight.mock else {
            return;
        };
        let port = match shown.port.trim().parse::<u16>() {
            Ok(port) if port >= 1024 => port,
            _ => {
                shown.error = Some("The port is a number from 1024 to 65535".to_owned());
                return;
            }
        };
        match MockServer::start(port, shown.routes.clone()) {
            Ok(server) => {
                self.toasts.success(format!("Mock API on {}", server.url()));
                shown.server = Some(server);
                shown.error = None;
                shown.logged = 0;
            }
            Err(err) => shown.error = Some(err),
        }
    }
}
