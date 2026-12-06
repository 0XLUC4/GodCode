//! The file tree of the open folder.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use codeeditor_core::git::{Change, State};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::icon;
use crate::lite::{Key, Modifiers};
use crate::tools::{self, ADDED_COLOR, MODIFIED_COLOR};
use crate::ui::{self, Pal, pal};

const ROW_HEIGHT: f32 = 24.0;
const INDENT: f32 = 14.0;
/// How long a dragged item waits over a closed folder before it opens.
const OPEN_DELAY: Duration = Duration::from_millis(700);
/// How often the folders on disk are looked at, for changes made elsewhere.
const POLL: Duration = Duration::from_secs(2);

/// What is carried while lines of the tree are dragged.
#[derive(Clone)]
struct Dragged(Vec<PathBuf>);

/// What follows the pointer while lines are dragged: their name, or how many they are.
struct DragLabel {
    text: SharedString,
    /// Where in its line the drag started.
    offset: Point<Pixels>,
}

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = pal();
        // The view is drawn where the line was grabbed: the label goes beside the pointer.
        div()
            .pl(self.offset.x + px(14.0))
            .pt(self.offset.y + px(4.0))
            .child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.panel)
                    .text_color(p.text)
                    .text_size(px(13.0))
                    .child(self.text.clone()),
            )
    }
}

#[derive(Clone)]
struct Entry {
    path: PathBuf,
    name: String,
    is_dir: bool,
}

/// One visible line of the tree.
struct Row {
    entry: Entry,
    depth: usize,
    open: bool,
}

/// Files copied or cut in the tree, waiting to be pasted.
struct Clipboard {
    paths: Vec<PathBuf>,
    cut: bool,
    /// What was put on the system clipboard with them: a paste of other text is not theirs.
    text: String,
}

/// What the user asked for in the tree.
#[derive(Clone)]
pub enum Action {
    Open(PathBuf),
    /// Create a file / folder in this folder.
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    Delete(Vec<PathBuf>),
    /// Move these files / folders into this folder.
    Move(Vec<PathBuf>, PathBuf),
    /// Copy these files / folders into this folder, under a new name where one is taken.
    Copy(Vec<PathBuf>, PathBuf),
    /// Copy each next to itself.
    Duplicate(Vec<PathBuf>),
    /// Show it in the file manager of the system.
    Reveal(PathBuf),
    /// Files changed on disk outside the editor.
    Changed,
}

/// The view that holds the tree: it lends it, and carries out what is asked in it.
pub trait Host: Sized + 'static {
    fn explorer(&mut self) -> Option<&mut Explorer>;
    fn act(&mut self, action: Action);
}

pub struct Explorer {
    root: PathBuf,
    expanded: HashSet<PathBuf>,
    /// Folder contents read so far, with when the folder last changed.
    listed: HashMap<PathBuf, (Option<SystemTime>, Vec<Entry>)>,
    /// The visible lines, rebuilt after a folder opens, closes or is re-read.
    rows: Option<Vec<Row>>,
    /// Bring the line of this file into view on the next frame.
    reveal: Option<PathBuf>,
    /// The lines selected, in the order they were picked: new files go in the last.
    selected: Vec<PathBuf>,
    /// Where a Shift+click range starts.
    anchor: Option<PathBuf>,
    /// The line the arrow keys move from: the one last clicked or moved to.
    lead: Option<PathBuf>,
    clipboard: Option<Clipboard>,
    /// The closed folder a dragged item waits over, and since when.
    waiting: Option<(PathBuf, Instant)>,
    /// When the folders were last looked at on disk.
    polled: Instant,
    /// What Git says of the files and folders, and the paths it ignores.
    git: HashMap<PathBuf, State>,
    ignored: Vec<PathBuf>,
    /// The keyboard of the tree, for the arrows, F2, Delete and the clipboard keys.
    focus: Option<FocusHandle>,
    scroll: UniformListScrollHandle,
}

/// Folders first, then by name without regard to case.
fn list(dir: &Path) -> (Option<SystemTime>, Vec<Entry>) {
    let stamp = modified(dir);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (stamp, Vec::new());
    };
    let mut listed: Vec<Entry> = entries
        .flatten()
        .map(|entry| Entry {
            path: entry.path(),
            name: entry.file_name().to_string_lossy().into_owned(),
            is_dir: entry.file_type().is_ok_and(|kind| kind.is_dir()),
        })
        .collect();
    listed.sort_by_cached_key(|entry| (!entry.is_dir, entry.name.to_lowercase()));
    (stamp, listed)
}

/// When a folder last gained, lost or renamed an entry.
fn modified(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir).and_then(|meta| meta.modified()).ok()
}

/// The color Git gives a file in this state.
fn git_color(state: State, p: &Pal) -> Hsla {
    match state {
        State::Modified | State::Renamed => ui::hsla(MODIFIED_COLOR),
        State::Added | State::Untracked => ui::hsla(ADDED_COLOR),
        State::Deleted | State::Conflict => p.error,
    }
}

/// What of `paths` can move into `folder`: none if `folder` is inside one of them,
/// and not those already there.
fn movable(paths: &[PathBuf], folder: &Path) -> Vec<PathBuf> {
    if paths.iter().any(|path| folder.starts_with(path)) {
        return Vec::new();
    }
    paths
        .iter()
        .filter(|path| path.parent() != Some(folder))
        .cloned()
        .collect()
}

/// Whether the tree, holding the keyboard, takes this key.
pub fn takes(key: Key, modifiers: Modifiers) -> bool {
    match key {
        Key::ArrowUp | Key::ArrowDown => !modifiers.alt && !modifiers.command,
        Key::ArrowLeft | Key::ArrowRight | Key::Enter | Key::F2 | Key::Delete => {
            modifiers.is_none()
        }
        Key::C | Key::X | Key::V | Key::D => modifiers.command_only(),
        _ => false,
    }
}

/// A line under a dragged item it can take.
fn drop_target(style: StyleRefinement) -> StyleRefinement {
    let p = pal();
    style.bg(p.hover).border_1().border_color(p.accent)
}

/// A listener that runs `run` on the tree of the host, then what it asks of the host.
fn listen<H: Host, E: ?Sized + 'static>(
    cx: &mut Context<H>,
    run: impl Fn(&mut Explorer, &E, &mut Window, &mut Context<H>) -> Option<Action> + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    cx.listener(move |host, event, window, cx| {
        let Some(tree) = host.explorer() else {
            return;
        };
        if let Some(action) = run(tree, event, window, cx) {
            host.act(action);
        }
        cx.notify();
    })
}

/// A button of the title bar of the tree.
fn tool(id: &'static str, glyph: &'static str, tip: &'static str) -> Stateful<Div> {
    ui::small_icon_button(id, glyph, tip).size(px(24.0)).text_size(px(15.0))
}

/// An entry of the context menu that runs `run` on the tree, then what it asks of the host.
fn menu_entry<H: Host>(
    host: &WeakEntity<H>,
    glyph: &'static str,
    label: impl Into<SharedString>,
    run: impl Fn(&mut Explorer, &mut App) -> Option<Action> + 'static,
) -> PopupMenuItem {
    let host = host.clone();
    let label: SharedString = label.into();
    PopupMenuItem::element(move |_, _| ui::with_icon(glyph, label.clone())).on_click(
        move |_, _, cx| {
            let _ = host.update(cx, |host, cx| {
                let Some(tree) = host.explorer() else {
                    return;
                };
                if let Some(action) = run(tree, cx) {
                    host.act(action);
                }
                cx.notify();
            });
        },
    )
}

impl Explorer {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            expanded: HashSet::new(),
            listed: HashMap::new(),
            rows: None,
            reveal: None,
            selected: Vec::new(),
            anchor: None,
            lead: None,
            clipboard: None,
            waiting: None,
            polled: Instant::now(),
            git: HashMap::new(),
            ignored: Vec::new(),
            focus: None,
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// Open the folders above `file` and scroll to it.
    pub fn reveal(&mut self, file: &Path) {
        if let Some(folder) = file.parent() {
            self.expand(folder);
        }
        self.reveal = Some(file.to_path_buf());
        self.selected.clear();
        self.lead = None;
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Read the folders again: something changed on disk.
    pub fn refresh(&mut self) {
        self.listed.clear();
        self.rows = None;
    }

    /// Open `dir` and the folders above it, so what is inside shows.
    pub fn expand(&mut self, dir: &Path) {
        for folder in dir.ancestors() {
            if folder == self.root || !folder.starts_with(&self.root) {
                break;
            }
            self.expanded.insert(folder.to_path_buf());
        }
        self.rows = None;
    }

    /// Open the folder `dir` when closed, close it when open.
    fn toggle(&mut self, dir: &Path) {
        if !self.expanded.remove(dir) {
            self.expanded.insert(dir.to_path_buf());
        }
        self.rows = None;
    }

    /// Take what Git says: `changes` and `ignored` are relative to `top`, with `/`.
    pub fn set_git(&mut self, top: &Path, changes: &[Change], ignored: &[String]) {
        self.git.clear();
        self.ignored.clear();
        // The root may sit below the top of the repository, and be spelt another way.
        let canonical = |path: &Path| std::fs::canonicalize(path).ok();
        let (Some(top), Some(root)) = (canonical(top), canonical(&self.root)) else {
            return;
        };
        let Ok(below) = root.strip_prefix(&top) else {
            return;
        };
        let local = |relative: &str| -> Option<PathBuf> {
            let path: PathBuf = relative
                .split('/')
                .filter(|part| !part.is_empty())
                .collect();
            let inside = path.strip_prefix(below).ok()?;
            Some(self.root.join(inside))
        };
        let mut git = HashMap::new();
        for change in changes {
            let Some(path) = local(&change.path) else {
                continue;
            };
            // The folders above show the change too; a conflict outweighs the rest.
            for folder in path.ancestors().skip(1) {
                if folder == self.root || !folder.starts_with(&self.root) {
                    break;
                }
                let state = git.entry(folder.to_path_buf()).or_insert(change.state);
                if change.state == State::Conflict {
                    *state = State::Conflict;
                }
            }
            git.insert(path, change.state);
        }
        self.ignored = ignored.iter().filter_map(|path| local(path)).collect();
        self.git = git;
    }

    /// Whether the tree holds the keyboard.
    pub fn has_focus(&self, window: &Window) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
    }

    /// The folder new files go in: the selected one, or the one of the selected
    /// or active file, else the root.
    fn target(&self, active: Option<&Path>) -> PathBuf {
        let Some(path) = self.selected.last().map(PathBuf::as_path).or(active) else {
            return self.root.clone();
        };
        let folder = if path.is_dir() {
            Some(path)
        } else {
            path.parent()
        };
        folder
            .filter(|folder| folder.starts_with(&self.root))
            .map_or_else(|| self.root.clone(), Path::to_path_buf)
    }

    /// The selection when it holds `path`, else `path` alone.
    fn picked(&self, path: &Path) -> Vec<PathBuf> {
        if self.selected.iter().any(|selected| selected == path) {
            self.selected.clone()
        } else {
            vec![path.to_path_buf()]
        }
    }

    /// Keep `paths` to paste later, and put them on the system clipboard as text.
    fn keep(&mut self, paths: Vec<PathBuf>, cut: bool, cx: &mut App) {
        let text = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.clipboard = Some(Clipboard { paths, cut, text });
    }

    /// Paste what was copied or cut into `folder`.
    fn paste(&mut self, folder: PathBuf) -> Option<Action> {
        let clipboard = self.clipboard.as_ref()?;
        if !clipboard.cut {
            return Some(Action::Copy(clipboard.paths.clone(), folder));
        }
        let paths = movable(&clipboard.paths, &folder);
        self.clipboard = None;
        (!paths.is_empty()).then_some(Action::Move(paths, folder))
    }

    /// Whether a folder read on disk changed since, looked at every few seconds.
    pub fn changed_on_disk(&mut self) -> bool {
        if self.polled.elapsed() < POLL {
            return false;
        }
        self.polled = Instant::now();
        self.listed
            .iter()
            .any(|(dir, (stamp, _))| modified(dir) != *stamp)
    }

    fn collect(&mut self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        let entries = self
            .listed
            .entry(dir.to_path_buf())
            .or_insert_with(|| list(dir))
            .1
            .clone();
        for entry in entries {
            let open = entry.is_dir && self.expanded.contains(&entry.path);
            let path = entry.path.clone();
            rows.push(Row { entry, depth, open });
            if open {
                self.collect(&path, depth + 1, rows);
            }
        }
    }

    /// The visible lines, the folders read where they were not yet.
    fn rows(&mut self) -> &[Row] {
        if self.rows.is_none() {
            let mut rows = Vec::new();
            let root = self.root.clone();
            self.collect(&root, 0, &mut rows);
            self.rows = Some(rows);
        }
        self.rows.as_deref().unwrap_or_default()
    }

    /// A click on `path`: alone it selects the line; Ctrl adds or removes it;
    /// Shift selects up to the last line clicked. A right click keeps a selection holding it.
    fn select(&mut self, path: PathBuf, secondary: bool, modifiers: Modifiers) {
        self.lead = Some(path.clone());
        if secondary {
            if !self.selected.contains(&path) {
                self.selected = vec![path.clone()];
                self.anchor = Some(path);
            }
        } else if modifiers.command {
            if let Some(at) = self.selected.iter().position(|selected| *selected == path) {
                self.selected.remove(at);
            } else {
                self.selected.push(path.clone());
            }
            self.anchor = Some(path);
        } else if modifiers.shift {
            let rows = self.rows.as_deref().unwrap_or_default();
            let place = |wanted: &Path| rows.iter().position(|row| row.entry.path == wanted);
            let from = self.anchor.as_deref().and_then(place);
            match (from, place(&path)) {
                (Some(from), Some(to)) => {
                    let (low, high) = (from.min(to), from.max(to));
                    self.selected = rows[low..=high]
                        .iter()
                        .map(|row| row.entry.path.clone())
                        .collect();
                }
                _ => {
                    self.selected = vec![path.clone()];
                    self.anchor = Some(path);
                }
            }
        } else {
            self.selected = vec![path.clone()];
            self.anchor = Some(path);
        }
    }

    /// A click on the line of `path`: a file opens, a folder opens or closes.
    fn click(&mut self, path: &Path, is_dir: bool, modifiers: Modifiers) -> Option<Action> {
        self.select(path.to_path_buf(), false, modifiers);
        if modifiers.command || modifiers.shift {
            None
        } else if is_dir {
            self.toggle(path);
            None
        } else {
            Some(Action::Open(path.to_path_buf()))
        }
    }

    /// The line the keys work from: the one last clicked or moved to, else the last
    /// selected, else the file in front.
    fn lead(&self, active: Option<&Path>) -> Option<PathBuf> {
        self.lead
            .clone()
            .or_else(|| self.selected.last().cloned())
            .or_else(|| active.map(Path::to_path_buf))
    }

    /// Select the line of `path`, from the anchor with `extend`, and bring it into view.
    fn go_to(&mut self, path: PathBuf, extend: bool) {
        if let Some(at) = self.rows().iter().position(|row| row.entry.path == path) {
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
        let modifiers = if extend {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        self.select(path, false, modifiers);
    }

    /// Up or down a line; with Shift the selection grows from where it started.
    fn step(&mut self, down: bool, extend: bool, active: Option<&Path>) {
        let lead = self.lead(active);
        if extend && self.anchor.is_none() {
            self.anchor.clone_from(&lead);
        }
        let rows = self.rows();
        let Some(last) = rows.len().checked_sub(1) else {
            return;
        };
        let at = lead.and_then(|lead| rows.iter().position(|row| row.entry.path == lead));
        let to = match at {
            Some(at) if down => (at + 1).min(last),
            Some(at) => at.saturating_sub(1),
            None => 0,
        };
        let path = rows[to].entry.path.clone();
        self.go_to(path, extend);
    }

    /// Right opens the folder of the lead line, or goes into it; left closes it, or goes
    /// up to the folder holding it.
    fn fold(&mut self, open: bool, active: Option<&Path>) {
        let Some(lead) = self.lead(active) else {
            return;
        };
        let row = self.rows().iter().find(|row| row.entry.path == lead);
        let Some((is_dir, is_open)) = row.map(|row| (row.entry.is_dir, row.open)) else {
            return;
        };
        match (open, is_dir, is_open) {
            (true, true, false) | (false, true, true) => self.toggle(&lead),
            (true, true, true) => self.step(true, false, active),
            (false, ..) => {
                if let Some(folder) = lead.parent().filter(|folder| *folder != self.root) {
                    self.go_to(folder.to_path_buf(), false);
                }
            }
            _ => {}
        }
    }

    /// A key the tree [`takes`], pressed while it holds the keyboard; `active` is the
    /// file in front.
    pub fn key(
        &mut self,
        key: Key,
        modifiers: Modifiers,
        active: Option<&Path>,
        cx: &mut App,
    ) -> Option<Action> {
        let selected = self.selected.clone();
        match key {
            Key::ArrowUp | Key::ArrowDown => {
                self.step(key == Key::ArrowDown, modifiers.shift, active);
                None
            }
            Key::ArrowLeft | Key::ArrowRight => {
                self.fold(key == Key::ArrowRight, active);
                None
            }
            Key::Enter => {
                let path = self.lead(active)?;
                if path.is_dir() {
                    self.toggle(&path);
                    None
                } else {
                    Some(Action::Open(path))
                }
            }
            Key::F2 if selected.len() == 1 => Some(Action::Rename(selected[0].clone())),
            Key::Delete if !selected.is_empty() => Some(Action::Delete(selected)),
            Key::D if !selected.is_empty() => Some(Action::Duplicate(selected)),
            Key::C | Key::X if !selected.is_empty() => {
                self.keep(selected, key == Key::X, cx);
                None
            }
            Key::V => {
                let text = cx.read_from_clipboard().and_then(|item| item.text());
                let ours = self
                    .clipboard
                    .as_ref()
                    .is_some_and(|clipboard| text.as_ref() == Some(&clipboard.text));
                ours.then(|| self.paste(self.target(active))).flatten()
            }
            _ => None,
        }
    }

    /// A dragged item is over the closed folder `folder`, or has left it: held there a
    /// moment, the folder opens to drop deeper.
    fn hover_folder<H: Host>(&mut self, folder: &Path, over: bool, cx: &mut Context<H>) {
        let waiting = self
            .waiting
            .as_ref()
            .is_some_and(|(waited, _)| waited == folder);
        if !over || waiting {
            if !over && waiting {
                self.waiting = None;
            }
            return;
        }
        let since = Instant::now();
        let folder = folder.to_path_buf();
        self.waiting = Some((folder.clone(), since));
        cx.spawn(async move |host, cx| {
            cx.background_executor().timer(OPEN_DELAY).await;
            let _ = host.update(cx, |host, cx| {
                let Some(tree) = host.explorer() else {
                    return;
                };
                if tree.waiting.as_ref() != Some(&(folder.clone(), since)) {
                    return;
                }
                tree.waiting = None;
                if cx.has_active_drag() {
                    tree.expanded.insert(folder);
                    tree.rows = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The tree with its title bar; `active` is the file of the editor in front.
    pub fn view<H: Host>(&mut self, active: Option<&Path>, cx: &mut Context<H>) -> AnyElement {
        let focus = self.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let count = self.rows().len();
        let revealed = self
            .reveal
            .take()
            .and_then(|file| self.rows().iter().position(|row| row.entry.path == file));
        if let Some(at) = revealed {
            // A few lines above stay in view, to see where the file sits.
            self.scroll
                .scroll_to_item_with_offset(at, ScrollStrategy::Top, 4);
        }
        let active = active.map(Path::to_path_buf);
        let shown = active.clone();
        let rows = uniform_list(
            "explorer-rows",
            count,
            cx.processor(move |host: &mut H, range: Range<usize>, _, cx| {
                let Some(tree) = host.explorer() else {
                    return Vec::new();
                };
                range
                    .filter_map(|index| tree.row(index, shown.as_deref(), cx))
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        // The space under the last line: a click there selects nothing, a drop there
        // goes in the root.
        let tree = div()
            .id("explorer-tree")
            .relative()
            .flex_1()
            .min_h_0()
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.focus(&focus, cx);
            })
            .on_click(listen(cx, |tree, _: &ClickEvent, _, _| {
                tree.selected.clear();
                tree.anchor = None;
                tree.lead = None;
                None
            }))
            .on_drop(listen(cx, |tree, dragged: &Dragged, _, _| {
                let paths = movable(&dragged.0, &tree.root);
                (!paths.is_empty()).then(|| Action::Move(paths, tree.root.clone()))
            }))
            .on_drop(listen(cx, |tree, dropped: &ExternalPaths, _, _| {
                Some(Action::Copy(dropped.paths().to_vec(), tree.root.clone()))
            }))
            .child(rows)
            .child(Scrollbar::vertical(&self.scroll));
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .child(self.title_bar(active, cx))
            .child(tree)
            .into_any_element()
    }

    /// The name of the folder and the buttons of the tree.
    fn title_bar<H: Host>(&self, active: Option<PathBuf>, cx: &mut Context<H>) -> Div {
        let name = self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let whole: SharedString = self.root.display().to_string().into();
        let place = active.clone();
        let p = pal();
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(32.0))
            .pl(px(12.0))
            .pr(px(6.0))
            .gap(px(2.0))
            .text_color(p.text_dim)
            .child(
                div()
                    .id("explorer-title")
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.to_uppercase())
                    .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx)),
            )
            .child(
                tool("explorer-new-file", icon::FILE_PLUS, "New file").on_click(
                    listen(cx, move |tree, _: &ClickEvent, _, _| {
                        Some(Action::NewFile(tree.target(active.as_deref())))
                    }),
                ),
            )
            .child(
                tool("explorer-new-folder", icon::FOLDER_PLUS, "New folder")
                    .on_click(listen(cx, move |tree, _: &ClickEvent, _, _| {
                        Some(Action::NewFolder(tree.target(place.as_deref())))
                    })),
            )
            .child(
                tool("explorer-refresh", icon::ARROWS_CLOCKWISE, "Refresh")
                    .on_click(listen(cx, |tree, _: &ClickEvent, _, _| {
                        tree.refresh();
                        None
                    })),
            )
            .child(
                tool("explorer-collapse", icon::ARROWS_IN_SIMPLE, "Collapse all")
                    .on_click(listen(cx, |tree, _: &ClickEvent, _, _| {
                        tree.expanded.clear();
                        tree.rows = None;
                        None
                    })),
            )
    }

    /// The line `index` of the tree.
    fn row<H: Host>(
        &self,
        index: usize,
        active: Option<&Path>,
        cx: &mut Context<H>,
    ) -> Option<AnyElement> {
        let p = pal();
        let row = self.rows.as_ref()?.get(index)?;
        let entry = &row.entry;
        let path = entry.path.clone();
        // A drop on a file goes into the folder holding it.
        let folder = if entry.is_dir {
            path.clone()
        } else {
            path.parent().unwrap_or(&self.root).to_path_buf()
        };
        let selected = self.selected.contains(&path)
            || (self.selected.is_empty() && active == Some(path.as_path()));
        let state = self.git.get(&path).copied();
        let cut = self
            .clipboard
            .as_ref()
            .is_some_and(|clipboard| clipboard.cut && clipboard.paths.contains(&path));
        let ignored = self.ignored.iter().any(|ignored| path.starts_with(ignored));
        let color = match state {
            Some(state) => git_color(state, &p),
            None if ignored || cut => p.text_dim,
            None => p.text,
        };
        let caret = if row.open {
            icon::CARET_DOWN
        } else {
            icon::CARET_RIGHT
        };
        let kind = if entry.is_dir {
            let (glyph, tint) = tools::folder_icon(&entry.name, row.open);
            ui::icon_filled(glyph)
                .flex()
                .justify_center()
                .w(px(18.0))
                .text_size(px(16.0))
                .text_color(ui::hsla(tint))
        } else {
            ui::file_icon(&tools::file_icon(&entry.name))
        };
        // The Git letter of a file sits at the right end of its line.
        let letter = state.filter(|_| !entry.is_dir).map(|state| {
            div()
                .flex_none()
                .text_xs()
                .text_color(color)
                .child(state.letter().to_string())
        });
        let host = cx.entity().downgrade();
        let is_dir = entry.is_dir;
        let element = div()
            .id(SharedString::from(format!("explorer:{}", path.display())))
            .flex()
            .items_center()
            .w_full()
            .h(px(ROW_HEIGHT))
            .pl(px(8.0 + row.depth as f32 * INDENT))
            .pr(px(6.0))
            .gap_1p5()
            .cursor_pointer()
            .when(selected, |line| line.bg(p.selected))
            .when(!selected, |line| line.hover(move |style| style.bg(p.hover)))
            .child(
                div()
                    .flex_none()
                    .w(px(9.0))
                    .text_size(px(11.0))
                    .text_color(p.text_dim)
                    .when(is_dir, |slot| slot.child(ui::icon(caret))),
            )
            .child(kind)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_color(color)
                    .child(entry.name.clone()),
            )
            .children(letter)
            .on_click(listen(cx, {
                let path = path.clone();
                move |tree, event: &ClickEvent, _, cx| {
                    // Not a click on the space under the lines as well.
                    cx.stop_propagation();
                    tree.click(&path, is_dir, Modifiers::from_gpui(&event.modifiers()))
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                listen(cx, {
                    let path = path.clone();
                    move |tree, _: &MouseDownEvent, window, cx| {
                        if let Some(focus) = &tree.focus {
                            window.focus(focus, cx);
                        }
                        tree.select(path.clone(), true, Modifiers::NONE);
                        None
                    }
                }),
            )
            .on_drag(Dragged(self.picked(&path)), |dragged, offset, _, cx| {
                let text = match dragged.0.as_slice() {
                    [one] => one.file_name().unwrap_or_default().to_string_lossy().into(),
                    many => format!("{} items", many.len()).into(),
                };
                cx.new(|_| DragLabel { text, offset })
            })
            .drag_over::<Dragged>({
                let folder = folder.clone();
                move |style, dragged, _, _| {
                    if movable(&dragged.0, &folder).is_empty() {
                        style
                    } else {
                        drop_target(style)
                    }
                }
            })
            .drag_over::<ExternalPaths>(|style, _, _, _| drop_target(style))
            .on_drop(listen(cx, {
                let folder = folder.clone();
                move |_, dragged: &Dragged, _, _| {
                    let paths = movable(&dragged.0, &folder);
                    (!paths.is_empty()).then(|| Action::Move(paths, folder.clone()))
                }
            }))
            .on_drop(listen(cx, {
                let folder = folder.clone();
                move |_, dropped: &ExternalPaths, _, _| {
                    Some(Action::Copy(dropped.paths().to_vec(), folder.clone()))
                }
            }))
            .when(is_dir && !row.open, |line| {
                let path = path.clone();
                line.on_drag_move(cx.listener(
                    move |host: &mut H, event: &DragMoveEvent<Dragged>, _, cx| {
                        let over = event.bounds.contains(&event.event.position);
                        if let Some(tree) = host.explorer() {
                            tree.hover_folder(&path, over, cx);
                        }
                    },
                ))
            })
            .context_menu(move |menu, _, cx| tree_menu(menu, &host, &path, &folder, cx));
        Some(element.into_any_element())
    }
}

/// The context menu of the line of `path`, whose drops go in `folder`.
fn tree_menu<H: Host>(
    menu: PopupMenu,
    host: &WeakEntity<H>,
    path: &Path,
    folder: &Path,
    cx: &mut App,
) -> PopupMenu {
    // Read when the menu opens: the right click has just chosen the lines it acts on.
    let Some((picked, can_paste, root)) = host.upgrade().and_then(|host| {
        host.update(cx, |host, _| {
            let tree = host.explorer()?;
            Some((
                tree.picked(path),
                tree.clipboard.is_some(),
                tree.root.clone(),
            ))
        })
    }) else {
        return menu;
    };
    let many = picked.len();
    let (path, folder) = (path.to_path_buf(), folder.to_path_buf());
    let delete = if many > 1 {
        format!("Delete {many} items")
    } else {
        "Delete".to_owned()
    };
    let with = |run: fn(Vec<PathBuf>, PathBuf, PathBuf) -> Option<Action>| {
        let (picked, path, folder) = (picked.clone(), path.clone(), folder.clone());
        move |_: &mut Explorer, _: &mut App| run(picked.clone(), path.clone(), folder.clone())
    };
    let keep = |cut: bool| {
        let picked = picked.clone();
        move |tree: &mut Explorer, cx: &mut App| {
            tree.keep(picked.clone(), cut, cx);
            None
        }
    };
    let relative = path
        .strip_prefix(&root)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/");
    let whole = path.display().to_string();
    let paste_into = folder.clone();
    menu.item(menu_entry(
        host,
        icon::FILE_PLUS,
        "New file…",
        with(|_, _, folder| Some(Action::NewFile(folder))),
    ))
    .item(menu_entry(
        host,
        icon::FOLDER_PLUS,
        "New folder…",
        with(|_, _, folder| Some(Action::NewFolder(folder))),
    ))
    .separator()
    .item(menu_entry(host, icon::SCISSORS, "Cut", keep(true)))
    .item(menu_entry(host, icon::COPY, "Copy", keep(false)))
    .item(
        menu_entry(host, icon::CLIPBOARD, "Paste", move |tree, _| {
            tree.paste(paste_into.clone())
        })
        .disabled(!can_paste),
    )
    .item(menu_entry(
        host,
        icon::COPY_SIMPLE,
        "Duplicate",
        with(|picked, _, _| Some(Action::Duplicate(picked))),
    ))
    .separator()
    .item(
        menu_entry(
            host,
            icon::PENCIL_SIMPLE,
            "Rename…",
            with(|_, path, _| Some(Action::Rename(path))),
        )
        .disabled(many > 1),
    )
    .item(menu_entry(host, icon::COPY, "Copy path", move |_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(whole.clone()));
        None
    }))
    .item(menu_entry(
        host,
        icon::COPY,
        "Copy relative path",
        move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(relative.clone()));
            None
        },
    ))
    .item(menu_entry(
        host,
        icon::FOLDER_OPEN,
        "Reveal in file manager",
        with(|_, path, _| Some(Action::Reveal(path))),
    ))
    .separator()
    .item(menu_entry(
        host,
        icon::TRASH,
        delete,
        with(|picked, _, _| Some(Action::Delete(picked))),
    ))
}

/// Copy the file or folder `from` into `folder`, as `name copy` when its name is taken there.
pub fn copy_into(from: &Path, folder: &Path) -> Result<PathBuf, String> {
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    if folder.starts_with(from) {
        return Err(format!("Cannot copy {name} into itself"));
    }
    let to = free_name(from, folder);
    copy_tree(from, &to).map_err(|err| format!("Cannot copy {name}: {err}"))?;
    Ok(to)
}

/// A copy of the file or folder `from` at `to`, folders with all they hold.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    // Links are not followed into folders: a link to a folder above would never end.
    if !std::fs::symlink_metadata(from)?.is_dir() {
        return std::fs::copy(from, to).map(|_| ());
    }
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        copy_tree(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

/// The name of `from` in `folder`, or `name copy.ext`, `name copy 2.ext`… when it is taken.
fn free_name(from: &Path, folder: &Path) -> PathBuf {
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    let first = folder.join(&*name);
    if !first.exists() {
        return first;
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 && !from.is_dir() => name.split_at(dot),
        _ => (&*name, ""),
    };
    (1..)
        .map(|count| {
            let copy = if count == 1 {
                " copy".to_owned()
            } else {
                format!(" copy {count}")
            };
            folder.join(format!("{stem}{copy}{extension}"))
        })
        .find(|path| !path.exists())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::{copy_into, movable};
    use std::path::{Path, PathBuf};

    #[test]
    fn copies() {
        let base = std::env::temp_dir().join(format!("codeeditor-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        std::fs::create_dir_all(src.join("inner")).unwrap();
        std::fs::write(src.join("inner").join("a.rs"), "a").unwrap();
        std::fs::write(base.join("main.rs"), "m").unwrap();

        let copy = copy_into(&src, &base).unwrap();
        assert_eq!(copy, base.join("src copy"));
        assert_eq!(
            std::fs::read_to_string(copy.join("inner/a.rs")).unwrap(),
            "a"
        );
        assert_eq!(
            copy_into(&base.join("main.rs"), &base).unwrap(),
            base.join("main copy.rs")
        );
        assert_eq!(
            copy_into(&base.join("main.rs"), &base).unwrap(),
            base.join("main copy 2.rs")
        );
        assert_eq!(
            copy_into(&base.join("main.rs"), &src).unwrap(),
            src.join("main.rs")
        );
        assert!(copy_into(&src, &src.join("inner")).is_err());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn moves() {
        let src = vec![PathBuf::from("/p/src")];
        let file = vec![PathBuf::from("/p/src/a.rs")];
        assert_eq!(movable(&src, Path::new("/p/lib")), src);
        assert!(movable(&src, Path::new("/p")).is_empty());
        assert!(movable(&src, &src[0]).is_empty());
        assert!(movable(&src, Path::new("/p/src/inner")).is_empty());
        assert_eq!(movable(&file, Path::new("/p")), file);
        // One already there stays; the others go.
        let both = vec![file[0].clone(), PathBuf::from("/p/lib/b.rs")];
        assert_eq!(movable(&both, Path::new("/p/src")), both[1..]);
    }
}
