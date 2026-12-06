//! The views of the side bar: files, search, Git, structure.

use std::ops::Range;
use std::path::PathBuf;

use codeeditor_core::git::State;
use codeeditor_core::search::Hit;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::view::Cx;
use super::{Cmd, GodApp, LIST_ROW, MAX_HITS, Prompt, PromptKind, file_name, symbol_icon};
use crate::explorer::{self, Action, Explorer, Host};
use crate::lite::{Id, Key, Modifiers};
use crate::ui::{self, pal};
use crate::{icon, tools};

/// Where the lists of the side bar are scrolled.
#[derive(Default)]
pub(super) struct Lists {
    hits: UniformListScrollHandle,
    changes: UniformListScrollHandle,
    outline: UniformListScrollHandle,
}

/// The title of a view of the side bar; its buttons go after it.
fn title(text: &'static str) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(24.0))
        .pl(px(10.0))
        .pr_1()
        .gap_0p5()
        .child(
            div()
                .flex_1()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .child(text),
        )
}

/// A line of text that explains, under a title.
fn note(text: impl Into<SharedString>) -> Div {
    div()
        .px(px(10.0))
        .text_xs()
        .text_color(pal().text_dim)
        .child(text.into())
}

/// A framed button with an icon before its label.
fn labelled_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let p = pal();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
        .h(px(26.0))
        .px_2p5()
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .text_color(p.text)
        .text_sm()
        .cursor_pointer()
        .hover(move |style| style.bg(p.hover))
        .child(ui::icon(glyph))
        .child(label.into())
}

/// A list of rows of the same height, with its scroll bar, filling what is left.
fn scrolled_list(list: UniformList, scroll: &UniformListScrollHandle) -> Div {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(list.track_scroll(scroll).size_full())
        .child(Scrollbar::vertical(scroll))
}

/// A line per file with results, then a line per result in it: whether it is the line of a
/// file, and the result it stands for.
fn hit_lines(hits: &[Hit]) -> Vec<(bool, usize)> {
    let mut lines = Vec::with_capacity(hits.len() * 2);
    for (index, hit) in hits.iter().enumerate() {
        if index == 0 || hits[index - 1].path != hit.path {
            lines.push((true, index));
        }
        lines.push((false, index));
    }
    lines
}

impl Host for GodApp {
    fn explorer(&mut self) -> Option<&mut Explorer> {
        self.explorer.as_mut()
    }

    fn act(&mut self, action: Action) {
        let ctx = self.ctx.clone();
        let prompt = |kind, name: String| Prompt {
            kind,
            name,
            focus: true,
        };
        match action {
            Action::Open(path) => {
                self.record_jump();
                self.open_file(&ctx, &path);
            }
            Action::NewFile(dir) => {
                self.prompt = Some(prompt(PromptKind::NewFile(dir), String::new()));
            }
            Action::NewFolder(dir) => {
                self.prompt = Some(prompt(PromptKind::NewFolder(dir), String::new()));
            }
            Action::Rename(path) => {
                let name = file_name(&path);
                self.prompt = Some(prompt(PromptKind::Rename(path), name));
            }
            Action::Delete(paths) => {
                let name = match paths.as_slice() {
                    [one] => file_name(one),
                    many => format!("{} items", many.len()),
                };
                self.prompt = Some(prompt(PromptKind::Delete(paths), name));
            }
            Action::Move(paths, into) => {
                let results = paths
                    .iter()
                    .map(|from| self.move_into(from, &into))
                    .collect();
                self.after_files(&ctx, results);
            }
            Action::Copy(paths, into) => self.copy_all(&ctx, &paths, &into),
            Action::Duplicate(paths) => {
                let results = paths
                    .iter()
                    .map(|from| {
                        let folder = from.parent().unwrap_or(from);
                        explorer::copy_into(from, folder).map(|_| ())
                    })
                    .collect();
                self.after_files(&ctx, results);
            }
            Action::Changed => {
                self.files_changed(&ctx);
                self.refresh_git(&ctx);
            }
            Action::Reveal(path) => {
                let folder = if path.is_dir() {
                    &path
                } else {
                    path.parent().unwrap_or(&path)
                };
                if let Err(err) = tools::open_in_browser(&folder.display().to_string()) {
                    self.toasts.error(err);
                }
            }
        }
    }
}

impl GodApp {
    /// The file of the editor in front.
    fn active_path(&self) -> Option<PathBuf> {
        self.tabs.get(self.active).and_then(|tab| tab.path.clone())
    }

    /// A key pressed while the file tree holds the keyboard: whether the tree took it.
    pub(super) fn explorer_key(
        &mut self,
        keystroke: &Keystroke,
        window: &Window,
        cx: &mut Cx,
    ) -> bool {
        let Some(key) = Key::from_gpui(&keystroke.key) else {
            return false;
        };
        let modifiers = Modifiers::from_gpui(&keystroke.modifiers);
        let active = self.active_path();
        let Some(tree) = self
            .explorer
            .as_mut()
            .filter(|tree| tree.has_focus(window) && explorer::takes(key, modifiers))
        else {
            return false;
        };
        if let Some(action) = tree.key(key, modifiers, active.as_deref(), cx) {
            self.act(action);
        }
        cx.notify();
        true
    }

    /// The files of the folder.
    pub(super) fn explorer_panel(&mut self, _window: &mut Window, cx: &mut Cx) -> AnyElement {
        if self
            .explorer
            .as_mut()
            .is_some_and(Explorer::changed_on_disk)
        {
            self.act(Action::Changed);
        }
        let active = self.active_path();
        let Some(tree) = &mut self.explorer else {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .gap_1p5()
                .pt_3()
                .child(ui::dim("No folder opened"))
                .child(
                    labelled_button("open-folder", icon::FOLDER_OPEN, "Open Folder…")
                        .on_click(Self::on_cmd(Cmd::OpenFolder, cx)),
                )
                .into_any_element();
        };
        tree.view(active.as_deref(), cx)
    }

    /// Search in the files of the folder.
    pub(super) fn search_panel(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let id = Id::new("search-in-files");
        let field = self.fields.bind(
            id,
            &mut self.search.query,
            window,
            cx,
            |state| state.placeholder("Search in files"),
            |app| &mut app.fields,
        );
        if std::mem::take(&mut self.search.focus) {
            self.fields.focus(id, window, cx);
        }
        if self.fields.news(id).entered {
            let ctx = self.ctx.clone();
            self.start_search(&ctx);
        }
        let search = &self.search;
        let files = search
            .hits
            .iter()
            .zip(search.hits.iter().skip(1))
            .filter(|(hit, next)| hit.path != next.path)
            .count()
            + usize::from(!search.hits.is_empty());
        let status = if self.explorer.is_none() {
            "Open a folder to search in its files.".to_owned()
        } else if search.incoming.is_some() {
            format!("Searching… {} results", search.hits.len())
        } else if !search.done {
            "Press Enter to search.".to_owned()
        } else if search.hits.is_empty() {
            "No results.".to_owned()
        } else if search.hits.len() >= MAX_HITS {
            format!("First {MAX_HITS} results, in {files} files")
        } else {
            format!("{} results in {files} files", search.hits.len())
        };
        let case = ui::toggle_button(
            "search-case",
            icon::TEXT_AA,
            "Match case",
            search.match_case,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.search.match_case = !this.search.match_case;
            let ctx = this.ctx.clone();
            this.start_search(&ctx);
            cx.notify();
        }));
        let lines = search.hits.len() + files;
        let list = uniform_list(
            "search-hits",
            lines,
            cx.processor(|this: &mut Self, range: Range<usize>, _, cx| this.hit_rows(range, cx)),
        );
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .child(title("SEARCH"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .child(div().flex_1().min_w_0().child(ui::input(&field)))
                    .child(case),
            )
            .child(note(status))
            .child(scrolled_list(list, &self.side_lists.hits))
            .into_any_element()
    }

    /// The lines `range` of the search results.
    fn hit_rows(&mut self, range: Range<usize>, cx: &mut Cx) -> Vec<AnyElement> {
        let p = pal();
        let root = self.folder();
        let lines = hit_lines(&self.search.hits);
        let Some(lines) = lines.get(range.clone()) else {
            return Vec::new();
        };
        let mut rows = Vec::with_capacity(lines.len());
        for (at, &(is_file, index)) in range.zip(lines) {
            let hit = self.search.hits[index].clone();
            let row = ui::list_row(("search-line", at), false).text_ellipsis();
            let row = if is_file {
                let shown = root
                    .as_deref()
                    .and_then(|root| hit.path.strip_prefix(root).ok())
                    .unwrap_or(&hit.path)
                    .display()
                    .to_string();
                let whole: SharedString = hit.path.display().to_string().into();
                row.child(ui::with_icon(icon::FILE, shown))
                    .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
            } else {
                row.pl(px(30.0))
                    .text_color(p.text_dim)
                    .child(format!("{}:  {}", hit.at.line + 1, hit.preview))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let ctx = this.ctx.clone();
                        this.open_hit(&ctx, &hit);
                        cx.notify();
                    }))
            };
            rows.push(row.into_any_element());
        }
        rows
    }

    /// The changes, the commit and the branches.
    pub(super) fn git_panel(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let refresh = ui::small_icon_button("git-refresh", icon::ARROWS_CLOCKWISE, "Refresh")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let ctx = this.ctx.clone();
                this.refresh_git(&ctx);
                cx.notify();
            }));
        // What is done with the repository, a click away as the changes are.
        let tools = [
            (
                icon::ARROW_LINE_DOWN,
                "Update project: pull (Ctrl+T)",
                Cmd::GitPull,
            ),
            (icon::ARROW_LINE_UP, "Push", Cmd::GitPush),
            (icon::CLOUD_ARROW_DOWN, "Fetch", Cmd::GitFetch),
            (icon::TRAY_ARROW_DOWN, "Stash the changes", Cmd::Stash),
            (icon::TRAY_ARROW_UP, "Stash pop", Cmd::StashPop),
            (icon::CLOCK_COUNTER_CLOCKWISE, "Git log", Cmd::GitLog),
            (icon::GRAPH, "Git graph", Cmd::GitGraph),
        ];
        let tools = tools.map(|(glyph, tip, cmd)| {
            ui::small_icon_button(tip, glyph, tip).on_click(Self::on_cmd(cmd, cx))
        });
        let panel = div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .child(title("COMMIT").child(refresh))
            .child(div().flex().gap_0p5().px_2().children(tools));
        if self.explorer.is_none() {
            return panel
                .child(note("Open a folder to see its changes."))
                .into_any_element();
        }
        let Some(repo) = &self.repo else {
            let init = ui::button("git-init", "Initialize repository").on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    this.init_repo();
                    cx.notify();
                },
            ));
            return panel
                .child(note(
                    "This folder is not a Git repository, or Git is not installed.",
                ))
                .child(div().px(px(10.0)).pt_1().child(init))
                .into_any_element();
        };
        let branch = repo
            .branch
            .clone()
            .unwrap_or_else(|| "no branch".to_owned());
        let count = repo.changes.len();
        let chosen = count - self.left_out.len().min(count);
        let message = self.fields.bind(
            Id::new("commit-message"),
            &mut self.commit_message,
            window,
            cx,
            |state| state.placeholder("Commit message"),
            |app| &mut app.fields,
        );
        let buttons = div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                labelled_button("git-commit", icon::CHECK_CIRCLE, "Commit")
                    .on_click(Self::on_commit(false, cx)),
            )
            .child(
                ui::button("git-commit-push", "Commit and Push")
                    .on_click(Self::on_commit(true, cx)),
            )
            .when(self.git_job.is_some(), |row| row.child(Spinner::new()));
        // Ticked when every file is: a click ticks or unticks them all.
        let every = Checkbox::new("git-every")
            .checked(self.left_out.is_empty())
            .on_click(cx.listener(|this, every: &bool, _, cx| {
                if *every {
                    this.left_out.clear();
                } else {
                    let changes = this.repo.iter().flat_map(|repo| &repo.changes);
                    this.left_out = changes.map(|change| change.path.clone()).collect();
                }
                cx.notify();
            }));
        let list = uniform_list(
            "git-changes",
            count,
            cx.processor(|this: &mut Self, range: Range<usize>, _, cx| this.change_rows(range, cx)),
        );
        panel
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_1()
                    .px(px(10.0))
                    .child(
                        labelled_button("git-branch", icon::GIT_BRANCH, branch)
                            .tooltip(|window, cx| {
                                Tooltip::new("Switch or create a branch").build(window, cx)
                            })
                            .on_click(Self::on_cmd(Cmd::Branches, cx)),
                    )
                    .child(div().w_full().child(ui::input(&message)))
                    .child(buttons)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .pt_1()
                            .child(every)
                            .child(ui::heading(format!("CHANGES  {chosen} of {count}"))),
                    ),
            )
            .child(scrolled_list(list, &self.side_lists.changes))
            .into_any_element()
    }

    /// A listener that commits the files ticked, and pushes them with `push`.
    fn on_commit(push: bool, cx: &mut Cx) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &ClickEvent, _, cx| {
            let ctx = this.ctx.clone();
            this.commit(&ctx, push);
            cx.notify();
        })
    }

    /// The lines `range` of the changes, each ticked when it goes in the next commit.
    fn change_rows(&mut self, range: Range<usize>, cx: &mut Cx) -> Vec<AnyElement> {
        let Some(changes) = self
            .repo
            .as_ref()
            .and_then(|repo| repo.changes.get(range.clone()))
        else {
            return Vec::new();
        };
        let mut rows = Vec::with_capacity(changes.len());
        for (index, change) in range.zip(changes) {
            let path = change.path.clone();
            let tick = Checkbox::new(("git-tick", index))
                .checked(!self.left_out.contains(&path))
                .on_click(cx.listener({
                    let path = path.clone();
                    move |this, goes: &bool, _, cx| {
                        if *goes {
                            this.left_out.remove(&path);
                        } else {
                            this.left_out.insert(path.clone());
                        }
                        cx.notify();
                    }
                }));
            let deleted = change.state == State::Deleted;
            let line = ui::list_row(("git-change", index), false)
                .flex_1()
                .min_w_0()
                .text_ellipsis()
                .child(format!("{}    {}", change.state.letter(), change.path))
                .when(!deleted, |line| {
                    line.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.open_change(&path);
                        cx.notify();
                    }))
                });
            let row = div()
                .flex()
                .items_center()
                .h(px(LIST_ROW))
                .pl(px(10.0))
                .child(tick)
                .child(line);
            rows.push(row.into_any_element());
        }
        rows
    }

    /// Open the changed file `path`, relative to the top of the repository.
    fn open_change(&mut self, path: &str) {
        let top = self.repo.as_ref().map(|repo| repo.top.clone());
        let Some(top) = top.or_else(|| self.folder()) else {
            return;
        };
        let ctx = self.ctx.clone();
        self.open_file(&ctx, &top.join(path));
    }

    /// Make the open folder a Git repository.
    fn init_repo(&mut self) {
        let Some(root) = self.folder() else {
            return;
        };
        if let Err(err) = tools::git(&root, &["init"]) {
            self.toasts.error(err);
        }
        let ctx = self.ctx.clone();
        self.refresh_git(&ctx);
    }

    /// The outline of the file in front: its definitions, one click away.
    pub(super) fn structure_panel(&mut self, _window: &mut Window, cx: &mut Cx) -> AnyElement {
        let panel = div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .child(title("STRUCTURE"));
        let count = self.symbols.1.len();
        if count == 0 {
            let none = match self.tabs.get(self.active) {
                Some(tab) => format!("Nothing to outline in this {} file.", tab.language.name),
                None => "No file is open.".to_owned(),
            };
            return panel.child(note(none)).into_any_element();
        }
        let list = uniform_list(
            "outline",
            count,
            cx.processor(|this: &mut Self, range: Range<usize>, _, cx| {
                this.outline_rows(range, cx)
            }),
        );
        panel
            .child(scrolled_list(list, &self.side_lists.outline))
            .into_any_element()
    }

    /// The lines `range` of the outline.
    fn outline_rows(&mut self, range: Range<usize>, cx: &mut Cx) -> Vec<AnyElement> {
        let p = pal();
        let symbols = &self.symbols.1;
        // The definition the caret is in, or just after.
        let current = symbols
            .iter()
            .rposition(|symbol| symbol.line <= self.caret_line);
        let Some(shown) = symbols.get(range.clone()) else {
            return Vec::new();
        };
        let mut rows = Vec::with_capacity(shown.len());
        for (index, symbol) in range.zip(shown) {
            let (glyph, color) = symbol_icon(symbol.kind);
            let tip: SharedString = format!("{}, line {}", symbol.kind, symbol.line + 1).into();
            let line = symbol.line;
            let row = ui::list_row(("outline-line", index), false)
                .relative()
                .pl(px(12.0))
                .when(current == Some(index), |row| {
                    row.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .h_full()
                            .w(px(2.0))
                            .bg(p.accent),
                    )
                })
                .child(
                    ui::icon_filled(glyph)
                        .flex()
                        .justify_center()
                        .w(px(16.0))
                        .text_size(px(14.0))
                        .text_color(ui::hsla(color)),
                )
                .child(div().min_w_0().text_ellipsis().child(symbol.name.clone()))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.go_to_line(line);
                    cx.notify();
                }));
            rows.push(row.into_any_element());
        }
        rows
    }

    /// Put the caret at the start of `line` of the file in front.
    fn go_to_line(&mut self, line: usize) {
        self.record_jump();
        let ctx = self.ctx.clone();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let start = codeeditor_core::line_start(&tab.text, line + 1);
            tab.select(&ctx, start..start);
        }
    }
}
