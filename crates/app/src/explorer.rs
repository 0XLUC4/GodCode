//! The file tree of the open folder.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::lite::{Color32, Context, Id, Modifiers, Rect};
use godcode_core::git::{Change, State};

use crate::tools::{ADDED_COLOR, MODIFIED_COLOR};
use crate::platform;
use crate::theme::Palette;
use crate::tools;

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
            tree: Rect::ZERO,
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
    fn keep(&mut self, ctx: &Context, paths: Vec<PathBuf>, cut: bool) {
        let text = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        ctx.copy_text(text.clone());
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

    /// A click on `path`: alone it selects the line; Ctrl adds or removes it;
    /// Shift selects up to the last line clicked. A right click keeps a selection holding it.
    fn select(&mut self, rows: &[Row], path: PathBuf, secondary: bool, modifiers: Modifiers) {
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
