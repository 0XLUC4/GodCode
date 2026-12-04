//! What the other editors leave to extensions: secrets stopped before a commit, the ports
//! in use and their programs, a look through the whole project, and a pretend API served
//! from the answers written in a `.http` file.

use std::collections::HashMap;

use godcode_core::mock::{self, MockServer, Route};
use godcode_core::ports::{self, Listener};
use godcode_core::secrets;
use godcode_core::xray::{self, Dependency, Registry};

use super::*;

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
    port: u16,
    server: Option<MockServer>,
    routes: Vec<Route>,
    error: Option<String>,
    read_at: f64,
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
    Some(godcode_core::decode(&std::fs::read(path).ok()?)?.text)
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
            let start = godcode_core::line_start(&tab.text, leak.line);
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
            port: 4010,
            server: None,
            routes,
            error: None,
            read_at: 0.0,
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
