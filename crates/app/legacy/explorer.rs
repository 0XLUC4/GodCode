//! The file tree of the open folder.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use egui::{
    Align2, Color32, Event, FontId, Id, Key, Pos2, Rect, RichText, ScrollArea, Sense, Ui, pos2,
    vec2,
};
use godcode_core::git::{Change, State};

use crate::editor::{ADDED_COLOR, MODIFIED_COLOR};
use crate::platform;
use crate::theme::Palette;
use crate::tools;
use crate::widgets::{self, icon, with_icon};

const ROW_HEIGHT: f32 = 24.0;
const INDENT: f32 = 14.0;
/// Seconds a dragged item waits over a closed folder before it opens.
const OPEN_DELAY: f64 = 0.7;
/// Seconds between two looks at the folders on disk, for changes made elsewhere.
const POLL: f64 = 2.0;

/// What is carried while lines of the tree are dragged.
struct Dragged(Vec<PathBuf>);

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
    /// The line holding the keyboard, for F2, Delete and the clipboard keys.
    keys: Option<Id>,
    clipboard: Option<Clipboard>,
    /// The closed folder a dragged item waits over, and since when.
    waiting: Option<(PathBuf, f64)>,
    /// When the folders were last looked at on disk.
    polled: f64,
    /// What Git says of the files and folders, and the paths it ignores.
    git: HashMap<PathBuf, State>,
    ignored: Vec<PathBuf>,
    /// Where the tree and each drop folder were drawn, for files dropped from other programs.
    tree: Rect,
    targets: Vec<(Rect, PathBuf)>,
    /// The pass the tree was last drawn in: a hidden tree takes no drops.
    drawn: u64,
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
fn git_color(state: State, palette: &Palette) -> Color32 {
    match state {
        State::Modified | State::Renamed => MODIFIED_COLOR,
        State::Added | State::Untracked => ADDED_COLOR,
        State::Deleted | State::Conflict => palette.error,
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
            keys: None,
            clipboard: None,
            waiting: None,
            polled: 0.0,
            git: HashMap::new(),
            ignored: Vec::new(),
            tree: Rect::NOTHING,
            targets: Vec::new(),
            drawn: 0,
        }
    }

    /// Open the folders above `file` and scroll to it.
    pub fn reveal(&mut self, file: &Path) {
        if let Some(folder) = file.parent() {
            self.expand(folder);
        }
        self.reveal = Some(file.to_path_buf());
        self.selected.clear();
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

    /// The folder files dropped at `pos` from another program go in, if it is over the tree.
    pub fn folder_at(&self, ctx: &egui::Context, pos: Pos2) -> Option<PathBuf> {
        if ctx.cumulative_pass_nr() > self.drawn + 1 || !self.tree.contains(pos) {
            return None;
        }
        let folder = self.targets.iter().find(|(rect, _)| rect.contains(pos));
        Some(folder.map_or_else(|| self.root.clone(), |(_, folder)| folder.clone()))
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
    fn keep(&mut self, ui: &Ui, paths: Vec<PathBuf>, cut: bool) {
        let text = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        ui.ctx().copy_text(text.clone());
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
    fn changed_on_disk(&mut self, now: f64) -> bool {
        if now - self.polled < POLL {
            return false;
        }
        self.polled = now;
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

    /// Show the tree; `active` is the file of the editor in front.
    pub fn show(&mut self, ui: &mut Ui, active: Option<&Path>) -> Option<Action> {
        let palette = Palette::of(ui);
        let mut action = None;
        let now = ui.input(|input| input.time);
        if self.changed_on_disk(now) {
            action = Some(Action::Changed);
        }
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(POLL));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(10.0);
            let name = self.root.file_name().map_or_else(
                || self.root.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            let title = RichText::new(name.to_uppercase()).size(12.0).strong();
            ui.add(egui::Label::new(title).truncate().selectable(false))
                .on_hover_text(self.root.display().to_string());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                if widgets::small_icon_button(ui, icon::ARROWS_IN_SIMPLE, "Collapse all").clicked()
                {
                    self.expanded.clear();
                    self.rows = None;
                }
                if widgets::small_icon_button(ui, icon::ARROWS_CLOCKWISE, "Refresh").clicked() {
                    self.refresh();
                }
                let target = self.target(active);
                let place = if target == self.root {
                    String::new()
                } else {
                    format!(
                        " in {}",
                        target.file_name().unwrap_or_default().to_string_lossy()
                    )
                };
                let hint = format!("New folder{place}");
                if widgets::small_icon_button(ui, icon::FOLDER_PLUS, &hint).clicked() {
                    action = Some(Action::NewFolder(target.clone()));
                }
                let hint = format!("New file{place}");
                if widgets::small_icon_button(ui, icon::FILE_PLUS, &hint).clicked() {
                    action = Some(Action::NewFile(target));
                }
            });
        });
        ui.add_space(4.0);

        let rows = match self.rows.take() {
            Some(rows) => rows,
            None => {
                let mut rows = Vec::new();
                let root = self.root.clone();
                self.collect(&root, 0, &mut rows);
                rows
            }
        };
        let mut toggled = None;
        let mut rebuild = false;
        let mut clicked = None;
        let mut hovered_folder = None;
        let mut targets = Vec::new();
        let dragging = egui::DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx());
        // Files held over the window by another program: the system knows where.
        let cursor = if ui.input(|input| !input.raw.hovered_files.is_empty()) {
            ui.ctx().request_repaint();
            platform::cursor(ui.ctx())
        } else {
            None
        };
        let cut = match &self.clipboard {
            Some(clipboard) if clipboard.cut => clipboard.paths.clone(),
            _ => Vec::new(),
        };
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut scroll = ScrollArea::vertical().auto_shrink(false);
        let revealed = self
            .reveal
            .take()
            .and_then(|file| rows.iter().position(|row| row.entry.path == file));
        if let Some(row) = revealed {
            // A few lines above stay in view, to see where the file sits.
            scroll = scroll.vertical_scroll_offset((row as f32 - 4.0).max(0.0) * ROW_HEIGHT);
        }
        let output = scroll.show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
            for row in &rows[range] {
                let entry = &row.entry;
                let size = vec2(ui.available_width(), ROW_HEIGHT);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                if response.drag_started() {
                    egui::DragAndDrop::set_payload(ui.ctx(), Dragged(self.picked(&entry.path)));
                }
                let painter = ui.painter();
                // A drop on a file goes into the folder holding it.
                let drop_folder = if entry.is_dir {
                    entry.path.clone()
                } else {
                    entry.path.parent().unwrap_or(&self.root).to_path_buf()
                };
                let mut target = cursor.is_some_and(|cursor| rect.contains(cursor));
                if let Some(dragged) = response.dnd_hover_payload::<Dragged>() {
                    target = !movable(&dragged.0, &drop_folder).is_empty();
                    if entry.is_dir && !row.open {
                        hovered_folder = Some(entry.path.clone());
                    }
                }
                if let Some(dragged) = response.dnd_release_payload::<Dragged>() {
                    let paths = movable(&dragged.0, &drop_folder);
                    if !paths.is_empty() {
                        action = Some(Action::Move(paths, drop_folder.clone()));
                    }
                }
                let selected = self.selected.contains(&entry.path)
                    || (self.selected.is_empty() && active == Some(entry.path.as_path()));
                if target {
                    painter.rect_filled(rect, 0.0, palette.hover);
                    painter.rect_stroke(
                        rect.shrink(1.0),
                        2.0,
                        egui::Stroke::new(1.0, palette.accent),
                        egui::StrokeKind::Inside,
                    );
                } else if selected {
                    painter.rect_filled(rect, 0.0, palette.selected);
                } else if !dragging && (response.hovered() || response.context_menu_opened()) {
                    painter.rect_filled(rect, 0.0, palette.hover);
                }
                targets.push((rect, drop_folder.clone()));
                let state = self.git.get(&entry.path).copied();
                let ignored = self.ignored.iter().any(|path| entry.path.starts_with(path));
                let mid = rect.center().y;
                let mut x = rect.min.x + 8.0 + row.depth as f32 * INDENT;
                let glyph = |x: f32, glyph: &str, size: f32| {
                    painter.text(
                        pos2(x, mid),
                        Align2::LEFT_CENTER,
                        glyph,
                        FontId::proportional(size),
                        palette.text_dim,
                    );
                };
                if entry.is_dir {
                    let caret = if row.open {
                        icon::CARET_DOWN
                    } else {
                        icon::CARET_RIGHT
                    };
                    glyph(x, caret, 11.0);
                }
                x += 15.0;
                let center = pos2(x + 9.0, mid);
                if entry.is_dir {
                    let (kind, tint) = tools::folder_icon(&entry.name, row.open);
                    let font = widgets::filled(16.0);
                    painter.text(center, Align2::CENTER_CENTER, kind, font, tint);
                } else {
                    widgets::paint_file_icon(painter, center, &tools::file_icon(&entry.name));
                }
                x += 24.0;
                let color = match state {
                    Some(state) => git_color(state, &palette),
                    None if ignored || cut.contains(&entry.path) => palette.text_dim,
                    None => palette.text,
                };
                // The Git letter of a file sits at the right end of its line.
                let mut right = rect.max.x - 6.0;
                if let (Some(state), false) = (state, entry.is_dir) {
                    let letter = painter.text(
                        pos2(right, mid),
                        Align2::RIGHT_CENTER,
                        state.letter(),
                        FontId::proportional(12.0),
                        color,
                    );
                    right = letter.min.x - 6.0;
                }
                let mut job = egui::text::LayoutJob::simple_singleline(
                    entry.name.clone(),
                    FontId::proportional(14.0),
                    color,
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(0.0));
                let galley = painter.layout_job(job);
                painter.galley(pos2(x, mid - galley.size().y / 2.0), galley, color);

                if response.clicked() || response.secondary_clicked() {
                    clicked = Some((entry.path.clone(), response.secondary_clicked()));
                    response.request_focus();
                    self.keys = Some(response.id);
                }
                let modifiers = ui.input(|input| input.modifiers);
                if response.clicked() && !modifiers.command && !modifiers.shift {
                    if entry.is_dir {
                        toggled = Some(entry.path.clone());
                    } else {
                        action = Some(Action::Open(entry.path.clone()));
                    }
                }
                let picked = self.picked(&entry.path);
                let many = picked.len() > 1;
                let can_paste = self.clipboard.is_some();
                let mut keep = None;
                let mut paste = false;
                response.context_menu(|ui| {
                    if ui.button(with_icon(icon::FILE_PLUS, "New file…")).clicked() {
                        action = Some(Action::NewFile(drop_folder.clone()));
                    }
                    if ui
                        .button(with_icon(icon::FOLDER_PLUS, "New folder…"))
                        .clicked()
                    {
                        action = Some(Action::NewFolder(drop_folder.clone()));
                    }
                    ui.separator();
                    if ui.button(with_icon(icon::SCISSORS, "Cut")).clicked() {
                        keep = Some(true);
                    }
                    if ui.button(with_icon(icon::COPY, "Copy")).clicked() {
                        keep = Some(false);
                    }
                    let button = egui::Button::new(with_icon(icon::CLIPBOARD, "Paste"));
                    paste = ui.add_enabled(can_paste, button).clicked();
                    if ui
                        .button(with_icon(icon::COPY_SIMPLE, "Duplicate"))
                        .clicked()
                    {
                        action = Some(Action::Duplicate(picked.clone()));
                    }
                    ui.separator();
                    let button = egui::Button::new(with_icon(icon::PENCIL_SIMPLE, "Rename…"));
                    if ui.add_enabled(!many, button).clicked() {
                        action = Some(Action::Rename(entry.path.clone()));
                    }
                    if ui.button(with_icon(icon::COPY, "Copy path")).clicked() {
                        ui.ctx().copy_text(entry.path.display().to_string());
                    }
                    if ui
                        .button(with_icon(icon::COPY, "Copy relative path"))
                        .clicked()
                    {
                        let relative = entry.path.strip_prefix(&self.root).unwrap_or(&entry.path);
                        ui.ctx()
                            .copy_text(relative.to_string_lossy().replace('\\', "/"));
                    }
                    if ui
                        .button(with_icon(icon::FOLDER_OPEN, "Reveal in file manager"))
                        .clicked()
                    {
                        action = Some(Action::Reveal(entry.path.clone()));
                    }
                    ui.separator();
                    let delete = if many {
                        format!("Delete {} items", picked.len())
                    } else {
                        "Delete".to_owned()
                    };
                    if ui.button(with_icon(icon::TRASH, &delete)).clicked() {
                        action = Some(Action::Delete(picked.clone()));
                    }
                });
                if paste {
                    action = self.paste(drop_folder.clone());
                }
                if let Some(cut) = keep {
                    self.keep(ui, picked, cut);
                }
            }
        });
        let tree = output.inner_rect;
        // The free space under the last line: a click there selects nothing, a drop
        // there moves to the root.
        let below = tree.min.y + rows.len() as f32 * ROW_HEIGHT - output.state.offset.y;
        let empty = Rect::from_min_max(pos2(tree.min.x, below.max(tree.min.y)), tree.max);
        if empty.height() > 0.0 {
            let response = ui.interact(empty, ui.id().with("explorer-empty"), Sense::click());
            if response.clicked() {
                self.selected.clear();
                self.anchor = None;
                response.request_focus();
                self.keys = Some(response.id);
            }
            let held = response.dnd_hover_payload::<Dragged>().is_some()
                || cursor.is_some_and(|cursor| empty.contains(cursor));
            if held {
                ui.painter().rect_filled(empty, 0.0, palette.hover);
            }
            if let Some(dragged) = response.dnd_release_payload::<Dragged>() {
                let paths = movable(&dragged.0, &self.root);
                if !paths.is_empty() {
                    action = Some(Action::Move(paths, self.root.clone()));
                }
            }
        }
        if let Some(dragged) = egui::DragAndDrop::payload::<Dragged>(ui.ctx()) {
            let name = match dragged.0.as_slice() {
                [one] => one
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                many => format!("{} items", many.len()),
            };
            if let Some(pointer) = ui.ctx().pointer_interact_pos() {
                let layer = egui::LayerId::new(egui::Order::Tooltip, ui.id().with("dragged"));
                ui.ctx().layer_painter(layer).text(
                    pointer + vec2(14.0, 4.0),
                    Align2::LEFT_TOP,
                    name,
                    FontId::proportional(13.0),
                    palette.text,
                );
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        // Held over a closed folder for a moment, it opens to drop deeper.
        match (hovered_folder, &self.waiting) {
            (Some(folder), Some((waited, since))) if folder == *waited => {
                if now - since > OPEN_DELAY {
                    self.expanded.insert(folder);
                    self.waiting = None;
                    rebuild = true;
                } else {
                    ui.ctx().request_repaint();
                }
            }
            (Some(folder), _) => {
                self.waiting = Some((folder, now));
                ui.ctx().request_repaint();
            }
            (None, _) => self.waiting = None,
        }
        if let Some((path, secondary)) = clicked {
            let modifiers = ui.input(|input| input.modifiers);
            self.select(&rows, path, secondary, modifiers);
        }
        if action.is_none() {
            action = self.keyboard(ui, active);
        }
        self.tree = tree;
        self.targets = targets;
        self.drawn = ui.ctx().cumulative_pass_nr();
        if let Some(path) = toggled {
            if !self.expanded.remove(&path) {
                self.expanded.insert(path);
            }
            rebuild = true;
        }
        if !rebuild {
            self.rows = Some(rows);
        }
        action
    }

    /// A click on `path`: alone it selects the line; Ctrl adds or removes it;
    /// Shift selects up to the last line clicked. A right click keeps a selection holding it.
    fn select(&mut self, rows: &[Row], path: PathBuf, secondary: bool, modifiers: egui::Modifiers) {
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
                _ => self.selected = vec![path],
            }
        } else {
            self.selected = vec![path.clone()];
            self.anchor = Some(path);
        }
    }

    /// F2, Delete, Ctrl+C, Ctrl+X, Ctrl+V and Ctrl+D while the tree holds the keyboard.
    fn keyboard(&mut self, ui: &Ui, active: Option<&Path>) -> Option<Action> {
        let id = self.keys?;
        if !ui.memory(|memory| memory.has_focus(id)) {
            return None;
        }
        let events = ui.input(|input| input.events.clone());
        let selected = self.selected.clone();
        for event in events {
            match event {
                Event::Copy | Event::Cut if !selected.is_empty() => {
                    self.keep(ui, selected.clone(), matches!(event, Event::Cut));
                }
                Event::Paste(text) => {
                    let ours = self
                        .clipboard
                        .as_ref()
                        .is_some_and(|clipboard| clipboard.text == text);
                    if ours {
                        return self.paste(self.target(active));
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !selected.is_empty() => match key {
                    Key::F2 if selected.len() == 1 => {
                        return Some(Action::Rename(selected[0].clone()));
                    }
                    Key::Delete if !modifiers.shift => return Some(Action::Delete(selected)),
                    Key::D if modifiers.command => return Some(Action::Duplicate(selected)),
                    _ => {}
                },
                _ => {}
            }
        }
        None
    }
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
        let base = std::env::temp_dir().join(format!("godcode-copy-{}", std::process::id()));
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
