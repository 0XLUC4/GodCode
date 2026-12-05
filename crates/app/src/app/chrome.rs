//! The frame of the window: menus, tabs, status bar, activity bar, welcome screen, and the
//! dialogs that pick (quick open, prompts, lists).

use std::path::Path;

use godcode_core::git;
use godcode_core::modal;
use godcode_core::outline::Symbol;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::view::{ACTIVITY_WIDTH, Cx};
use super::{
    Bottom, COMMANDS, Closing, Cmd, EDITOR_KEYS, GodApp, Keys, MENUS, Pick, PromptKind, SUBMENUS,
    Side, Spec, TAB_HEIGHT, TAB_TEXT_MAX, TabAction, file_name, kind_matches, spec_of,
    symbol_icon,
};
use crate::lite::{self, Id, ViewportCommand};
use crate::ui::{self, pal};
use crate::{APP_NAME, icon, servers, theme, tools};

/// What the frame keeps from one frame to the next, for GPUI alone.
#[derive(Default)]
pub(super) struct Chrome {
    /// The rows of the dialog on show: the one chosen with the keys is brought into view.
    rows: ScrollHandle,
    /// The kind of file lit in the list under the name being typed.
    kind: usize,
    /// Takes the keyboard while a dialog without a text field shows, so that what is typed
    /// does not reach the editor behind it.
    keys: Option<FocusHandle>,
}

/// The dialog of the frame in front, the one the keys go to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Closing,
    Prompt,
    Quick,
    Shortcuts,
    List(List),
    Updates,
}

/// The lists to pick from.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum List {
    Branches,
    Versions,
    Themes,
    Tasks,
    Env,
    Environments,
    Layouts,
    Log,
    Plugins,
}

impl List {
    /// In the order they are drawn: the last is on top.
    const ALL: [List; 9] = [
        List::Branches,
        List::Versions,
        List::Themes,
        List::Tasks,
        List::Environments,
        List::Layouts,
        List::Env,
        List::Plugins,
        List::Log,
    ];
}

/// A list as it shows: its title, its rows, whether it is narrowed by what is typed, and
/// whether its rows are a drawing in letters (shown wide, in letters of one width).
struct Listed {
    title: &'static str,
    rows: Vec<String>,
    typed: bool,
    drawn: bool,
}

/// A tab being dragged to another place among the tabs.
#[derive(Clone)]
struct DraggedTab {
    from: usize,
    name: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = pal();
        div()
            .px_3()
            .py_1()
            .rounded(px(8.0))
            .border_1()
            .border_color(p.accent)
            .bg(p.panel)
            .text_color(p.text)
            .child(self.name.clone())
    }
}

const QUICK_HINT: &str = "Search everywhere    >command    :line    @symbol    #project symbol";
const QUICK_FIELD: &str = "quick-open";
const PROMPT_FIELD: &str = "file-prompt";

impl GodApp {
    /// The menus, across the top.
    pub(super) fn menu_bar(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let app = cx.entity().downgrade();
        let menus = MENUS.iter().enumerate().map(|(index, (title, items))| {
            let app = app.clone();
            Button::new(("menu", index))
                .label(*title)
                .ghost()
                .compact()
                .small()
                .dropdown_menu(move |menu, window, cx| {
                    command_menu(menu.min_w(px(260.0)), title, items, &app, window, cx)
                })
        });
        let mut tools = div().flex().items_center().gap_0p5().ml_auto();
        if let Some(repo) = &self.repo {
            let branch = repo.branch.clone().unwrap_or_else(|| "no branch".to_owned());
            tools = tools.child(
                div()
                    .id("branch")
                    .flex()
                    .items_center()
                    .gap_1()
                    .h(px(22.0))
                    .px_2()
                    .rounded(px(4.0))
                    .text_size(px(13.0))
                    .cursor_pointer()
                    .hover(move |style| style.bg(p.hover))
                    .tooltip(tooltip("Branches: switch, create, merge"))
                    .child(ui::icon(icon::GIT_BRANCH))
                    .child(branch)
                    .child(ui::icon(icon::CARET_DOWN))
                    .on_click(GodApp::on_cmd(Cmd::Branches, cx)),
            );
            if self.git_job.is_some() {
                tools = tools.child(Spinner::new().small());
            }
            let git = [
                (icon::ARROW_LINE_DOWN, "Update project: pull (Ctrl+T)", Cmd::GitPull),
                (icon::GIT_COMMIT, "Commit… (Ctrl+K)", Cmd::GitCommit),
                (icon::ARROW_LINE_UP, "Push", Cmd::GitPush),
            ];
            tools = tools.children(self.small_buttons(&git, cx)).child(rule());
        }
        let mut run = vec![
            (icon::PLAY, "Run (F5)", Cmd::Run),
            (icon::BUG, "Debug this file (Ctrl+F5)", Cmd::Debug),
        ];
        if self.debug.is_some() {
            run.push((icon::STOP, "Stop (Shift+F5)", Cmd::StopDebug));
        }
        let find = [
            (icon::SPARKLE, "Assistant", Cmd::Assistant),
            (
                icon::MAGNIFYING_GLASS,
                "Search everywhere (Ctrl+Shift+P)",
                Cmd::Commands,
            ),
        ];
        let (glyph, tip) = if self.dark {
            (icon::SUN, "Light mode")
        } else {
            (icon::MOON, "Dark mode")
        };
        let ctx = self.ctx.clone();
        tools = tools
            .children(self.small_buttons(&run, cx))
            .child(rule())
            .children(self.small_buttons(&find, cx))
            .child(rule())
            .child(self.updates.button(&ctx))
            .child(
                ui::icon_button("theme", glyph, tip)
                    .on_click(GodApp::on_cmd(Cmd::ToggleTheme, cx)),
            );
        // The bar is the title bar of the window: the logo, the menus, a part to drag the
        // window by that shows its title, the tools, and the buttons of the window.
        let logo = self.logo.clone().map(|logo| {
            img(logo)
                .size(px(18.0))
                .rounded(px(4.0))
                .flex_none()
                .mx_2()
        });
        let title = div()
            .flex_1()
            .min_w(px(24.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_center()
            .text_size(px(12.0))
            .text_color(p.text_dim)
            .child(self.title.clone());
        div()
            .id("title-bar")
            .flex()
            .flex_none()
            .items_center()
            .h(px(TITLE_BAR_HEIGHT))
            .pl_1()
            .bg(p.surface)
            .border_b_1()
            .border_color(p.border)
            .when(cfg!(target_os = "macos"), |bar| bar.pl(px(78.0)))
            .children(logo)
            .children(menus)
            .child(drag_area(title))
            .child(tools.ml_0().mr_1())
            .child(window_controls(window))
            .into_any_element()
    }

    /// Small icon buttons that each run a command.
    fn small_buttons(
        &self,
        buttons: &[(&'static str, &'static str, Cmd)],
        cx: &mut Cx,
    ) -> Vec<Stateful<Div>> {
        let buttons = buttons.iter().map(|(glyph, tip, cmd)| {
            ui::icon_button(*tip, glyph, tip).on_click(GodApp::on_cmd(*cmd, cx))
        });
        buttons.collect()
    }

    // ------------------------------------------------------------------------ tabs

    /// The tabs of the open files.
    pub(super) fn editor_tabs(&mut self, _window: &mut Window, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let app = cx.entity().downgrade();
        let tabs: Vec<AnyElement> = (0..self.tabs.len())
            .map(|index| self.doc_tab(index, &app, cx))
            .collect();
        let count = self.tabs.len();
        // Let go past the last tab, a tab goes to the end.
        let rest = div()
            .flex_1()
            .h_full()
            .drag_over::<DraggedTab>(move |style, _, _, _| style.border_l_2().border_color(p.accent))
            .on_drop(cx.listener(move |this, dragged: &DraggedTab, _, cx| {
                this.move_tab(dragged.from, count);
                cx.notify();
            }));
        let mut tools = vec![
            (icon::ARROW_BEND_UP_LEFT, "Back (Ctrl+Alt+Left)", Cmd::Back),
            (
                icon::ARROW_BEND_UP_RIGHT,
                "Forward (Ctrl+Alt+Right)",
                Cmd::Forward,
            ),
            (icon::MAGIC_WAND, "Reformat code (Ctrl+Alt+L)", Cmd::Reformat),
            (icon::PLAY, "Run file (F5)", Cmd::Run),
        ]
        .into_iter()
        .map(|(glyph, tip, cmd)| ui::icon_button(tip, glyph, tip).on_click(GodApp::on_cmd(cmd, cx)))
        .collect::<Vec<_>>();
        if self.is_markdown() {
            let tip = "Markdown preview (Ctrl+Shift+V)";
            let preview = ui::toggle_button("preview", icon::EYE, tip, self.preview)
                .on_click(GodApp::on_cmd(Cmd::Preview, cx));
            tools.insert(0, preview);
        }
        div()
            .flex()
            .flex_none()
            .items_end()
            .h(px(TAB_HEIGHT))
            .bg(p.surface)
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .items_end()
                    .h_full()
                    .min_w_0()
                    .overflow_hidden()
                    .children(tabs),
            )
            .child(
                div().flex().items_center().h_full().px_1().child(
                    ui::icon_button("new-file", icon::PLUS, "New file (Ctrl+N)")
                        .on_click(GodApp::on_cmd(Cmd::NewFile, cx)),
                ),
            )
            .child(rest)
            .child(div().flex().items_center().h_full().pr_1().children(tools))
            .into_any_element()
    }

    /// The tab of the file at `index`: a click shows it, the wheel closes it, a drag puts it
    /// elsewhere, and a right click opens its menu.
    fn doc_tab(&self, index: usize, app: &WeakEntity<GodApp>, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let tab = &self.tabs[index];
        let active = index == self.active;
        let color = if active { p.text } else { p.text_dim };
        let name: SharedString = tab.name.clone().into();
        let (glyph, tip) = if tab.pinned {
            (icon::PUSH_PIN, "Pinned: click to unpin")
        } else {
            (icon::X, "Close")
        };
        let close = ui::small_icon_button(("tab-close", tab.id), glyph, tip).on_click(cx.listener(
            move |this, _, _, cx| {
                cx.stop_propagation();
                this.close_or_unpin(index);
                cx.notify();
            },
        ));
        let dragged = DraggedTab {
            from: index,
            name: name.clone(),
        };
        // Coming from the left a tab goes after the one it is let go on; from the right,
        // before it.
        let gap = move |from: usize| if from < index { index + 1 } else { index };
        let app = app.clone();
        div()
            .id(("tab", tab.id))
            .flex()
            .flex_shrink(1.0)
            .items_center()
            .gap_2()
            .h_full()
            .min_w(px(112.0))
            .pl_3()
            .pr_1p5()
            .text_size(px(13.0))
            .text_color(color)
            .cursor_pointer()
            .map(|tab| match active {
                // The tab in front is underlined with the accent, as IntelliJ does.
                true => tab.bg(p.bg).border_b_2().border_color(p.accent),
                false => tab
                    .border_b_2()
                    .border_color(gpui_kit::transparent_black())
                    .hover(move |style| style.bg(p.hover).text_color(p.text)),
            })
            .tooltip(tooltip(name.clone()))
            .child(file_icon(&tab.name))
            .child(
                div()
                    .min_w_0()
                    .max_w(px(TAB_TEXT_MAX))
                    .truncate()
                    .child(name),
            )
            .when(tab.dirty, |tab| tab.child("*"))
            .child(close)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.record_jump();
                this.active = index;
                this.tabs[index].view.focus = true;
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    this.close_or_unpin(index);
                    cx.notify();
                }),
            )
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .drag_over::<DraggedTab>(move |style, dragged, _, _| match dragged.from {
                from if from == index => style,
                from if from < index => style.border_r_2().border_color(p.accent),
                _ => style.border_l_2().border_color(p.accent),
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedTab, _, cx| {
                this.move_tab(dragged.from, gap(dragged.from));
                cx.notify();
            }))
            .context_menu(move |menu, _, _| tab_menu(menu.min_w(px(220.0)), index, &app))
            .into_any_element()
    }

    /// The close button of the tab at `index` was clicked: a pinned tab is unpinned first.
    fn close_or_unpin(&mut self, index: usize) {
        match self.tabs.get(index) {
            Some(tab) if tab.pinned => self.tab_action(index, TabAction::Pin),
            Some(_) => {
                let ctx = self.ctx.clone();
                self.request_close(&ctx, index);
            }
            None => {}
        }
    }

    /// Do what the menu of the tab at `index` asked.
    fn tab_action(&mut self, index: usize, action: TabAction) {
        let ctx = self.ctx.clone();
        let path = self.tabs.get(index).and_then(|tab| tab.path.clone());
        match (action, path) {
            (TabAction::CloseOthers, _) => {
                self.active = index;
                self.close_many(&ctx, |other| other != index);
            }
            (TabAction::CloseRight, _) => self.close_many(&ctx, |other| other > index),
            (TabAction::CloseAll, _) => self.close_many(&ctx, |_| true),
            (TabAction::Pin, _) => {
                // Pinned tabs come first, in the order they were pinned.
                let front = self.tabs.get(self.active).map(|tab| tab.id);
                let mut tab = self.tabs.remove(index);
                tab.pinned = !tab.pinned;
                let pinned = self.tabs.iter().filter(|tab| tab.pinned).count();
                self.tabs.insert(pinned, tab);
                let front = front.and_then(|id| self.tabs.iter().position(|tab| tab.id == id));
                self.active = front.unwrap_or(self.active);
            }
            (TabAction::CopyPath, Some(path)) => ctx.copy_text(path.display().to_string()),
            (TabAction::Reveal, Some(path)) => self.reveal(&path),
            (TabAction::CopyPath | TabAction::Reveal, None) => {
                self.toasts.error("This file is not saved yet");
            }
        }
    }

    // ----------------------------------------------------------------- breadcrumbs

    /// The path of the file in front and the symbol of the caret.
    pub(super) fn breadcrumbs(&mut self, _window: &mut Window, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let Some(tab) = self.tabs.get(self.active) else {
            return div().into_any_element();
        };
        let root = self.folder();
        let inside = tab
            .path
            .as_deref()
            .zip(root.as_deref())
            .and_then(|(path, root)| path.strip_prefix(root).ok());
        let parts: Vec<String> = match inside {
            Some(relative) => relative
                .iter()
                .map(|part| part.to_string_lossy().into_owned())
                .collect(),
            None => vec![tab.name.clone()],
        };
        let symbol = self
            .symbols
            .1
            .iter()
            .rfind(|symbol| symbol.line <= self.caret_line);
        let arrow = || {
            ui::icon(icon::CARET_RIGHT)
                .text_size(px(9.0))
                .text_color(p.text_dim)
        };
        let mut row = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(22.0))
            .px_2()
            .bg(p.bg)
            .text_size(px(12.0));
        let file = parts.len().saturating_sub(1);
        for (index, part) in parts.into_iter().enumerate() {
            if index > 0 {
                row = row.child(arrow());
            }
            let is_file = index == file;
            let cmd = if is_file { Cmd::GoToSymbol } else { Cmd::Reveal };
            let strong = is_file && symbol.is_none();
            row = row.child(crumb(("crumb", index), part, strong).on_click(GodApp::on_cmd(cmd, cx)));
        }
        if let Some(symbol) = symbol {
            let glyph = symbol_icon(symbol.kind).0;
            let label = ui::with_icon(glyph, symbol.name.clone());
            row = row
                .child(arrow())
                .child(crumb("crumb-symbol", label, true).on_click(GodApp::on_cmd(Cmd::GoToSymbol, cx)));
        }
        row.into_any_element()
    }

    // ------------------------------------------------------------------ status bar

    /// The bar at the bottom.
    pub(super) fn status_bar(&mut self, _window: &mut Window, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let tab = self.tabs.get(self.active);
        let problems = self.problems();
        let errors = problems
            .iter()
            .filter(|(_, problem)| problem.severity == godcode_core::check::Severity::Error)
            .count();
        let counts = format!(
            "{} {errors}   {} {}",
            icon::X_CIRCLE,
            icon::WARNING,
            problems.len() - errors
        );
        let mut left = div().flex().items_center().gap_1().child(
            status_button("problems", counts, "Problems")
                .font_family(ui::ICONS)
                .on_click(GodApp::on_cmd(Cmd::Problems, cx)),
        );
        if let Some(branch) = self.repo.as_ref().and_then(|repo| repo.branch.clone()) {
            left = left.child(
                status_button(
                    "status-branch",
                    ui::with_icon(icon::GIT_BRANCH, branch),
                    "Source control",
                )
                .on_click(GodApp::on_cmd(Cmd::SourceControl, cx)),
            );
        }
        if self.checking.is_some() {
            left = left.child(div().px_1().child("Checking…"));
        }
        if let Some(tab) = tab {
            let (line, column) = self.caret_place.2;
            let mut place = format!("Ln {line}, Col {column}");
            if !tab.selection.is_empty() {
                place.push_str(&format!("  ({} selected)", tab.selection.len()));
            }
            left = left.child(div().px_1().child(place));
        }

        let mut right = div().flex().items_center().gap(px(18.0)).ml_auto();
        if let Some(tab) = tab {
            let wrap = if tab.wrap { "Wrap: on" } else { "Wrap: off" };
            right = right
                .child(
                    status_button("wrap", wrap, "Soft wrap (Alt+Z)")
                        .on_click(GodApp::on_cmd(Cmd::ToggleWrap, cx)),
                )
                .child(tab.indent.name())
                .child("UTF-8")
                .child(tab.ending.name());
            let vim = self.keys == Keys::Vim;
            // The keys typed are being kept as a macro.
            if let Some(register) = self.vim.recording().filter(|_| vim) {
                right = right.child(format!("recording @{register}"));
            }
            // What a substitution asks before each change comes first; then the command
            // being typed after `:`; then the mode.
            let mode = match (self.keys, self.vim.mode) {
                (Keys::Default, _) => "",
                (Keys::Emacs, _) => "Emacs",
                (Keys::Vim, modal::Mode::Normal) => "-- NORMAL --",
                (Keys::Vim, modal::Mode::Insert) => "-- INSERT --",
                (Keys::Vim, modal::Mode::Visual) => "-- VISUAL --",
                (Keys::Vim, modal::Mode::VisualLine) => "-- VISUAL LINE --",
            };
            let asked = self.vim.asking().filter(|_| vim);
            let typed = self.vim.typing().filter(|_| vim).map(|typed| format!(":{typed}"));
            if let Some(keys) = asked.or(typed).or((!mode.is_empty()).then(|| mode.to_owned())) {
                right = right.child(keys);
            }
            if let Some(state) = self.servers.state(tab.language.name) {
                let (label, tip): (String, SharedString) = match state {
                    servers::State::On(program) => (
                        ui_text(icon::PLUGS_CONNECTED, program),
                        "Language server".into(),
                    ),
                    servers::State::Off(known, _) => (
                        ui_text(icon::PLUGS, "LSP off"),
                        format!("{} is not running: click to see why", known.program).into(),
                    ),
                };
                right = right.child(
                    status_button("server", label, tip)
                        .font_family(ui::ICONS)
                        .on_click(GodApp::on_cmd(Cmd::LanguageServer, cx)),
                );
            }
            right = right.child(tab.language.name);
        }
        let mut zoom = div().flex().items_center().gap_0p5();
        if let Some(bytes) = self.power.memory {
            let memory = format!("{} MB", bytes / (1024 * 1024));
            zoom = zoom.child(
                div()
                    .id("memory")
                    .mr_2()
                    .tooltip(tooltip("Memory GodCode uses right now"))
                    .child(ui::with_icon(icon::MEMORY, memory)),
            );
        }
        zoom = zoom
            .child(
                ui::small_icon_button("zoom-out", icon::MINUS, "Zoom out")
                    .on_click(GodApp::on_cmd(Cmd::ZoomOut, cx)),
            )
            .child(
                div()
                    .w(px(44.0))
                    .flex()
                    .justify_center()
                    .text_color(p.text)
                    .child(format!("{:.0}%", self.zoom * 100.0)),
            )
            .child(
                ui::small_icon_button("zoom-in", icon::PLUS, "Zoom in")
                    .on_click(GodApp::on_cmd(Cmd::ZoomIn, cx)),
            );
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(px(26.0))
            .px_3()
            .bg(p.bg)
            .text_size(px(13.0))
            .text_color(p.text_dim)
            .child(left)
            .child(right.child(zoom))
            .into_any_element()
    }

    // ---------------------------------------------------------------- activity bar

    /// The column of views at the left.
    pub(super) fn activity_bar(&mut self, _window: &mut Window, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let views = [
            (Side::Explorer, icon::FILES, "Explorer (Ctrl+Shift+E)"),
            (
                Side::Search,
                icon::MAGNIFYING_GLASS,
                "Search (Ctrl+Shift+F)",
            ),
            (Side::Git, icon::GIT_BRANCH, "Source control (Ctrl+Shift+G)"),
            (Side::Structure, icon::TREE_STRUCTURE, "Structure"),
        ];
        let views = views.into_iter().map(|(side, glyph, tip)| {
            let shown = self.sidebar && self.side == side;
            activity_button(tip, glyph, tip, shown).on_click(cx.listener(move |this, _, _, cx| {
                // The icon of the view in front folds the side bar away.
                this.sidebar = !shown;
                this.side = side;
                this.search.focus = side == Side::Search && !shown;
                cx.notify();
            }))
        });
        let views: Vec<_> = views.collect();
        let windows = [
            (icon::CLOCK_COUNTER_CLOCKWISE, "Git log", Cmd::GitLog),
            (icon::DATABASE, "Connect to PostgreSQL", Cmd::Postgres),
            (icon::TIMER, "Coding time", Cmd::CodingTime),
            (icon::TOOLBOX, "Developer toolbox", Cmd::Toolbox),
            (icon::PLUGS, "Ports in use", Cmd::Ports),
            (icon::CHART_PIE_SLICE, "Project X-ray", Cmd::Xray),
            (icon::CUBE, "Docker", Cmd::Docker),
        ];
        let windows = windows.into_iter().map(|(glyph, tip, cmd)| {
            activity_button(tip, glyph, tip, false).on_click(GodApp::on_cmd(cmd, cx))
        });
        let windows: Vec<_> = windows.collect();
        // At the foot of the bar, the panels that open under the code.
        let panels = [
            (Bottom::Response, icon::GLOBE, "HTTP response", Cmd::Response),
            (Bottom::Debug, icon::BUG, "Debug", Cmd::DebugPanel),
            (Bottom::Tests, icon::CHECK_SQUARE, "Tests", Cmd::TestsPanel),
            (Bottom::Problems, icon::WARNING_CIRCLE, "Problems", Cmd::Problems),
            (
                Bottom::Terminal,
                icon::TERMINAL_WINDOW,
                "Terminal",
                Cmd::ToggleTerminal,
            ),
        ];
        let panels = panels.into_iter().map(|(panel, glyph, tip, cmd)| {
            activity_button(tip, glyph, tip, self.bottom == Some(panel))
                .on_click(GodApp::on_cmd(cmd, cx))
        });
        let panels: Vec<_> = panels.collect();
        let tip = "Assistant (Ctrl+Shift+I)";
        let assistant = activity_button(tip, icon::SPARKLE, tip, self.chat.open)
            .on_click(GodApp::on_cmd(Cmd::Assistant, cx));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap_0p5()
            .w(px(ACTIVITY_WIDTH))
            .py(px(6.0))
            .bg(p.surface)
            .children(views)
            .child(div().flex_1())
            .children(windows)
            .child(div().w(px(24.0)).h(px(1.0)).my_1().bg(p.border))
            .child(assistant)
            .children(panels)
            .into_any_element()
    }

    // --------------------------------------------------------------------- welcome

    /// The home screen.
    pub(super) fn welcome(&mut self, _window: &mut Window, cx: &mut Cx) -> AnyElement {
        let p = pal();
        // As VS Code shows it: a title, what to start with, the recent folders and files,
        // and the keys worth knowing.
        let section = |title: &'static str| {
            div()
                .mb_2()
                .text_size(px(15.0))
                .text_color(p.text)
                .child(title)
        };
        let mut link = |id: &'static str, glyph: &'static str, label: &'static str, cmd: Cmd| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .h(px(26.0))
                .px_1()
                .rounded(px(4.0))
                .text_size(px(13.0))
                .text_color(p.accent_text)
                .cursor_pointer()
                .hover(move |style| style.bg(p.hover))
                .child(ui::icon(glyph).text_size(px(16.0)))
                .child(label)
                .on_click(GodApp::on_cmd(cmd, cx))
        };
        let start = div()
            .flex()
            .flex_col()
            .child(section("Start"))
            .child(link("welcome-new", icon::FILE_PLUS, "New File…", Cmd::NewFile))
            .child(link("welcome-file", icon::FILE_CODE, "Open File…", Cmd::OpenFile))
            .child(link("welcome-folder", icon::FOLDER_OPEN, "Open Folder…", Cmd::OpenFolder))
            .child(link("welcome-project", icon::FOLDER_PLUS, "New Project…", Cmd::NewProject));
        let recent = self.recent.iter().take(10).enumerate().map(|(index, path)| {
            let parent = path
                .parent()
                .map(|folder| folder.display().to_string())
                .unwrap_or_default();
            let opened = path.clone();
            div()
                .id(("recent", index))
                .flex()
                .items_center()
                .gap_3()
                .h(px(24.0))
                .px_1()
                .rounded(px(4.0))
                .text_size(px(13.0))
                .cursor_pointer()
                .hover(move |style| style.bg(p.hover))
                .tooltip(tooltip(path.display().to_string()))
                .child(div().flex_none().text_color(p.accent_text).child(file_name(path)))
                .child(div().min_w_0().truncate().text_color(p.text_dim).child(parent))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_recent(&opened);
                    cx.notify();
                }))
        });
        let recent = div()
            .flex()
            .flex_col()
            .mt_8()
            .child(section("Recent"))
            .when(self.recent.is_empty(), |list| {
                list.child(
                    div()
                        .text_size(px(13.0))
                        .text_color(p.text_dim)
                        .child("Folders and files you open will be listed here."),
                )
            })
            .children(recent);
        let key = |label: &'static str, keys: &'static str| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .h(px(26.0))
                .text_size(px(13.0))
                .text_color(p.text_dim)
                .child(label)
                .child(
                    div()
                        .px_1p5()
                        .rounded(px(3.0))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.surface)
                        .text_size(px(12.0))
                        .text_color(p.text)
                        .child(keys),
                )
        };
        let keys = div()
            .flex()
            .flex_col()
            .child(section("Shortcuts"))
            .child(key("Show all commands", "Ctrl+Shift+P"))
            .child(key("Go to file", "Ctrl+P"))
            .child(key("Find in files", "Ctrl+Shift+F"))
            .child(key("Open folder", "Ctrl+Alt+O"))
            .child(key("Toggle terminal", "Ctrl+J"))
            .child(key("Toggle side bar", "Ctrl+B"))
            .child(
                div()
                    .mt_4()
                    .text_size(px(12.0))
                    .text_color(p.text_dim)
                    .child("Drop a folder or files on this window to open them."),
            );
        let title = div()
            .flex()
            .items_center()
            .gap_4()
            .when_some(self.logo.clone(), |title, logo| {
                title.child(img(logo).size(px(56.0)).rounded(px(12.0)))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(30.0))
                            .text_color(p.text)
                            .child(APP_NAME),
                    )
                    .child(
                        div()
                            .text_size(px(15.0))
                            .text_color(p.text_dim)
                            .child("Edit, run and check code. Local. Pure Rust."),
                    ),
            );
        let page = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(860.0))
            .child(title)
            .child(
                div()
                    .flex()
                    .gap(px(64.0))
                    .mt(px(40.0))
                    .child(div().flex().flex_col().flex_1().min_w_0().child(start).child(recent))
                    .child(div().flex_none().w(px(300.0)).child(keys)),
            );
        div()
            .id("welcome")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .justify_center()
            .px(px(48.0))
            .pt(px(72.0))
            .pb(px(32.0))
            .bg(p.bg)
            .child(page)
            .into_any_element()
    }

    fn open_recent(&mut self, path: &Path) {
        if path.exists() {
            let ctx = self.ctx.clone();
            self.open_path(&ctx, path);
        } else {
            self.recent.retain(|known| known != path);
            self.toasts
                .error(format!("{} no longer exists", path.display()));
        }
    }

    // --------------------------------------------------------------------- dialogs

    /// The dialogs and windows of this part that are open, over everything else.
    pub(super) fn chrome_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Cx,
        out: &mut Vec<AnyElement>,
    ) {
        self.close_for_update();
        let mut dialogs = vec![
            self.closing_dialog(window, cx),
            self.prompt_dialog(window, cx),
            self.quick_dialog(window, cx),
            self.shortcuts_dialog(window, cx),
        ];
        for list in List::ALL {
            if self.list_selected(list).is_some() {
                dialogs.push(Some(self.list_dialog(list, window, cx)));
            }
        }
        let ctx = self.ctx.clone();
        dialogs.push(self.updates.render(&ctx));
        let app = cx.entity().downgrade();
        let toasts = self.toasts.render(&ctx, |index| {
            let app = app.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = app.update(cx, |app, cx| {
                    app.toasts.dismiss(index);
                    cx.notify();
                });
            }
        });
        dialogs.push(toasts);
        out.extend(dialogs.into_iter().flatten());
    }

    /// The dialog in front: the one the keys go to.
    fn dialog(&self) -> Option<Dialog> {
        let list = List::ALL.into_iter().rev().find(|list| match list {
            List::Branches => self.branches.is_some(),
            List::Versions => self.versions.is_some(),
            List::Themes => self.themes.is_some(),
            List::Tasks => self.tasks.is_some(),
            List::Env => self.env_pick.is_some(),
            List::Environments => self.environments.is_some(),
            List::Layouts => self.layout_pick.is_some(),
            List::Log => self.log.is_some(),
            List::Plugins => self.plugin_pick.is_some(),
        });
        if self.updates.is_open() {
            Some(Dialog::Updates)
        } else if let Some(list) = list {
            Some(Dialog::List(list))
        } else if self.shortcuts {
            Some(Dialog::Shortcuts)
        } else if self.quick.is_some() {
            Some(Dialog::Quick)
        } else if self.prompt.is_some() {
            Some(Dialog::Prompt)
        } else if self.closing.is_some() {
            Some(Dialog::Closing)
        } else {
            None
        }
    }

    /// A key pressed while a dialog of the frame shows: whether the dialog took it. The
    /// arrows move in its list, Enter picks, Escape closes it.
    pub(super) fn dialog_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Cx) -> bool {
        let Some(dialog) = self.dialog().filter(|_| !keystroke.modifiers.modified()) else {
            return false;
        };
        let key = keystroke.key.as_str();
        let taken = match (dialog, key) {
            (_, "escape") => {
                self.dismiss(dialog);
                true
            }
            (Dialog::Quick, "up" | "down") => {
                self.step_quick(key == "down");
                true
            }
            (Dialog::Quick, "enter") => {
                if let Some(quick) = &self.quick {
                    self.choose_pick(quick.selected);
                }
                true
            }
            (Dialog::List(list), "up" | "down") => {
                self.step_list(list, key == "down");
                true
            }
            (Dialog::List(list), "enter") => {
                let selected = self.list_selected(list).map_or(0, |selected| *selected);
                if !self.listed(list).rows.is_empty() {
                    self.answer_list(list, Some(selected));
                }
                true
            }
            (Dialog::Prompt, _) => self.prompt_key(key, window, cx),
            _ => false,
        };
        if taken {
            cx.notify();
        }
        taken
    }

    /// Close `dialog` without picking.
    fn dismiss(&mut self, dialog: Dialog) {
        match dialog {
            Dialog::Closing => self.answer_closing(None),
            Dialog::Prompt => self.prompt = None,
            Dialog::Quick => self.quick = None,
            Dialog::Shortcuts => self.shortcuts = false,
            Dialog::List(list) => self.answer_list(list, None),
            Dialog::Updates => self.updates.close(),
        }
    }

    /// What a click on the backdrop of a dialog does: `close`, then a new frame.
    fn dismisser(
        cx: &mut Cx,
        close: impl Fn(&mut GodApp) + Clone + 'static,
    ) -> impl Fn(&mut Window, &mut App) + Clone + 'static {
        let app = cx.entity().downgrade();
        move |_, cx| {
            let _ = app.update(cx, |app, cx| {
                close(app);
                cx.notify();
            });
        }
    }

    /// `dialog`, holding the keyboard while it is in front: it has no text field to take it.
    fn hold_keys(&mut self, dialog: Stateful<Div>, which: Dialog, window: &mut Window, cx: &mut Cx) -> Stateful<Div> {
        if self.dialog() != Some(which) {
            return dialog;
        }
        let keys = self.chrome.keys.get_or_insert_with(|| cx.focus_handle()).clone();
        if !keys.is_focused(window) {
            keys.focus(window, cx);
        }
        dialog.track_focus(&keys)
    }

    /// A box for the rows of a dialog, scrolled to the one chosen with the keys.
    fn rows_box(&self) -> Stateful<Div> {
        div()
            .id("dialog-rows")
            .flex()
            .flex_col()
            .gap_0p5()
            .max_h(px(360.0))
            .overflow_y_scroll()
            .track_scroll(&self.chrome.rows)
    }

    // ---------------------------------------------------------- unsaved changes

    fn closing_dialog(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let question = match self.closing? {
            Closing::Tab(index) => match self.tabs.get(index) {
                Some(tab) => format!("Save changes to {}?", tab.name),
                None => {
                    self.closing = None;
                    return None;
                }
            },
            Closing::Window => "Save changes before closing?".to_owned(),
        };
        fn answer(
            choice: Option<bool>,
            cx: &mut Cx,
        ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.answer_closing(choice);
                cx.notify();
            })
        }
        let buttons = div()
            .flex()
            .gap_2()
            .mt_2()
            .child(ui::primary_button("closing-save", "Save").on_click(answer(Some(true), cx)))
            .child(ui::button("closing-discard", "Don't save").on_click(answer(Some(false), cx)))
            .child(ui::button("closing-cancel", "Cancel").on_click(answer(None, cx)));
        // Escape or a click outside cancels.
        let dismiss = Self::dismisser(cx, |app| app.answer_closing(None));
        let dialog = ui::dialog("unsaved-changes", "Unsaved changes", 360.0, dismiss.clone())
            .child(question)
            .child(buttons);
        let dialog = self.hold_keys(dialog, Dialog::Closing, window, cx);
        Some(ui::backdrop(dialog, dismiss).into_any_element())
    }

    /// The answer to "save changes?": save, don't save, or cancel (`None`).
    fn answer_closing(&mut self, save: Option<bool>) {
        let Some(closing) = self.closing.take() else {
            return;
        };
        let Some(save) = save else {
            return;
        };
        let ctx = self.ctx.clone();
        match closing {
            Closing::Tab(index) => {
                if !save || self.save_tab(&ctx, index, false) {
                    self.close_tab(&ctx, index);
                }
            }
            Closing::Window => {
                let dirty: Vec<usize> = (0..self.tabs.len())
                    .filter(|index| self.tabs[*index].dirty)
                    .collect();
                if !save || dirty.into_iter().all(|index| self.save_tab(&ctx, index, false)) {
                    self.quit = true;
                    // An update waiting for the app to close starts now.
                    self.updates.relaunch();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }

    /// The new version is in place: the app closes to restart in it, once nothing unsaved
    /// is left.
    fn close_for_update(&mut self) {
        if !self.updates.take_close_now() {
            return;
        }
        if !self.quit && self.tabs.iter().any(|tab| tab.dirty) {
            self.closing = Some(Closing::Window);
        } else {
            self.updates.relaunch();
            self.ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    // ------------------------------------------------------------------ shortcuts

    fn shortcuts_dialog(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        if !self.shortcuts {
            return None;
        }
        let p = pal();
        let font = ui::code_font(cx);
        let commands = COMMANDS
            .iter()
            .filter(|spec| !spec.shortcut.is_empty())
            .map(|spec| (spec.glyph, spec.label, spec.shortcut));
        let keys = EDITOR_KEYS
            .iter()
            .map(|(label, keys)| (icon::KEYBOARD, *label, *keys));
        let rows = commands.chain(keys).map(|(glyph, label, keys)| {
            div()
                .flex()
                .items_center()
                .gap(px(40.0))
                .py_1()
                .child(ui::with_icon(glyph, label).flex_1())
                .child(
                    div()
                        .font_family(font.clone())
                        .text_color(p.text_dim)
                        .child(keys),
                )
        });
        let dismiss = Self::dismisser(cx, |app| app.shortcuts = false);
        let close = ui::button("shortcuts-close", "Close").on_click(cx.listener(|this, _, _, cx| {
            this.shortcuts = false;
            cx.notify();
        }));
        let list = div()
            .id("shortcut-list")
            .flex()
            .flex_col()
            .max_h(px(440.0))
            .overflow_y_scroll()
            .children(rows);
        let dialog = ui::dialog("shortcuts", "Keyboard shortcuts", 460.0, dismiss.clone())
            .child(list)
            .child(div().flex().child(close));
        let dialog = self.hold_keys(dialog, Dialog::Shortcuts, window, cx);
        Some(ui::backdrop(dialog, dismiss).into_any_element())
    }

    // ---------------------------------------------------------------- quick open

    fn quick_dialog(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let id = Id::new(QUICK_FIELD);
        let quick = self.quick.as_mut()?;
        let before = quick.query.clone();
        let field = self.fields.bind(
            id,
            &mut quick.query,
            window,
            cx,
            |state| state.placeholder(QUICK_HINT),
            |app| &mut app.fields,
        );
        if quick.query != before {
            quick.selected = 0;
        }
        if std::mem::take(&mut quick.focus) {
            self.fields.focus(id, window, cx);
        }
        let query = quick.query.clone();
        self.ask_project_symbols(&query);
        let picks = self.picks(&query);
        let selected = self.quick.as_mut().map_or(0, |quick| {
            quick.selected = quick.selected.min(picks.len().saturating_sub(1));
            quick.selected
        });
        let p = pal();
        let root = self.folder();
        let rows: Vec<Stateful<Div>> = picks
            .iter()
            .enumerate()
            .map(|(index, pick)| {
                let (lead, label, detail) = self.pick_row(pick, root.as_deref());
                ui::list_row(("pick", index), index == selected)
                    .h(px(28.0))
                    .gap_2()
                    .rounded(px(6.0))
                    .child(lead)
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(260.0))
                            .truncate()
                            .text_xs()
                            .text_color(p.text_dim)
                            .child(detail),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_pick(index);
                        cx.notify();
                    }))
            })
            .collect();
        let none = picks.is_empty().then(|| {
            let files = !query.starts_with(['>', ':', '@', '#']);
            ui::dim(if files && self.explorer.is_none() {
                "Open a folder to go to its files."
            } else {
                "No match."
            })
        });
        let dismiss = Self::dismisser(cx, |app| app.quick = None);
        let dialog = ui::dialog("quick-open", "", 560.0, dismiss.clone())
            .child(ui::input(&field))
            .child(self.rows_box().children(rows).children(none));
        Some(ui::backdrop(dialog, dismiss).into_any_element())
    }

    /// The definitions of the whole project are the language server's to find: it is
    /// asked for those named like what follows `#`.
    fn ask_project_symbols(&mut self, query: &str) {
        let Some(wanted) = query.strip_prefix('#') else {
            return;
        };
        if wanted == self.symbols_asked {
            return;
        }
        self.symbols_asked = wanted.to_owned();
        let ctx = self.ctx.clone();
        self.sync_server(&ctx);
        let front = self.tabs.get(self.active);
        let path = front.and_then(|tab| tab.path.clone());
        match path.and_then(|path| self.servers.symbols(&path, wanted)) {
            Some(id) => {
                self.asked.insert(id, super::Asked::Symbols(wanted.to_owned()));
            }
            None => self.project_symbols.clear(),
        }
    }

    /// How `pick` shows: what leads it, its label, and what is written on its right.
    fn pick_row(&self, pick: &Pick, root: Option<&Path>) -> (Div, String, String) {
        match pick {
            Pick::File(path) => {
                let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                (file_icon(name), name.to_owned(), folder.to_owned())
            }
            Pick::Tab(index) => {
                let tab = &self.tabs[*index];
                // Its folder, from the open folder when it is inside.
                let folder = tab.path.as_deref().and_then(Path::parent).map(|folder| {
                    let inside = root.and_then(|root| folder.strip_prefix(root).ok());
                    let name = folder.file_name().map(Path::new);
                    let shown = inside.or(name).unwrap_or(folder);
                    shown.display().to_string().replace('\\', "/")
                });
                (file_icon(&tab.name), tab.name.clone(), folder.unwrap_or_default())
            }
            Pick::Command(spec) => (
                ui::icon(spec.glyph),
                spec.label.to_owned(),
                spec.shortcut.to_owned(),
            ),
            Pick::Place(named) => {
                let file = named.place.path.file_name();
                let file = file.map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                let detail = format!("{}  {file}:{}", named.container, named.place.line + 1);
                (ui::icon(icon::CUBE), named.name.clone(), detail)
            }
            Pick::Line(line) => (
                ui::icon(icon::ARROW_RIGHT),
                format!("Go to line {line}"),
                String::new(),
            ),
            Pick::Symbol(symbol) => symbol_row(symbol),
        }
    }

    fn step_quick(&mut self, down: bool) {
        let Some(query) = self.quick.as_ref().map(|quick| quick.query.clone()) else {
            return;
        };
        let last = self.picks(&query).len().saturating_sub(1);
        if let Some(quick) = &mut self.quick {
            quick.selected = step(quick.selected, down, last);
            self.chrome.rows.scroll_to_item(quick.selected);
        }
    }

    /// Go where the pick at `index` of the palette leads.
    fn choose_pick(&mut self, index: usize) {
        let Some(quick) = self.quick.take() else {
            return;
        };
        let Some(pick) = self.picks(&quick.query).into_iter().nth(index) else {
            // Nothing to pick: the palette stays.
            self.quick = Some(quick);
            return;
        };
        let ctx = self.ctx.clone();
        let line = match pick {
            Pick::File(relative) => {
                if let Some(root) = self.folder() {
                    self.record_jump();
                    self.open_file(&ctx, &root.join(relative));
                }
                return;
            }
            Pick::Tab(index) => {
                self.record_jump();
                self.active = index;
                self.home = false;
                self.tabs[index].view.focus = true;
                return;
            }
            Pick::Command(spec) => {
                // The keyboard goes back to the code the command acts on.
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.view.focus = true;
                }
                self.pending.push(spec.cmd);
                return;
            }
            Pick::Place(named) => {
                self.record_jump();
                let place = named.place;
                if self.open_file(&ctx, &place.path)
                    && let Some(tab) = self.tabs.get_mut(self.active)
                {
                    let start = servers::index_of(&tab.text, place.line, place.column).0;
                    tab.select(&ctx, start..start);
                }
                return;
            }
            Pick::Line(line) => line,
            Pick::Symbol(symbol) => symbol.line + 1,
        };
        self.record_jump();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let start = godcode_core::line_start(&tab.text, line);
            tab.select(&ctx, start..start);
        }
    }

    // -------------------------------------------------------------------- prompts

    fn prompt_dialog(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let p = pal();
        let (title, action) = match &self.prompt.as_ref()?.kind {
            PromptKind::NewFile(_) => ("New file", "Create"),
            PromptKind::SaveAs(..) => ("Save as", "Save"),
            PromptKind::NewFolder(_) => ("New folder", "Create"),
            PromptKind::Rename(_) => ("Rename", "Rename"),
            PromptKind::Word(_) => ("Rename all occurrences", "Rename"),
            PromptKind::Condition(_) => ("Stop here when… (empty: always)", "Set"),
            PromptKind::Value(..) => ("New value", "Set"),
            PromptKind::Layout => ("Save this layout as", "Save"),
            PromptKind::Postgres => ("postgres://user:password@host:5432/database", "Connect"),
            PromptKind::Delete(_) => ("Delete", "Move to recycle bin"),
        };
        let dismiss = Self::dismisser(cx, |app| app.prompt = None);
        let mut dialog = ui::dialog("file-prompt", title, 380.0, dismiss.clone());
        let delete = match &self.prompt.as_ref()?.kind {
            PromptKind::Delete(_) => self.prompt.as_ref().map(|prompt| prompt.name.clone()),
            _ => None,
        };
        if let Some(name) = delete {
            dialog = dialog.child(format!("Move {name} to the recycle bin?"));
            dialog = self.hold_keys(dialog, Dialog::Prompt, window, cx);
        } else {
            let id = Id::new(PROMPT_FIELD);
            let prompt = self.prompt.as_mut()?;
            let field = self.fields.bind(
                id,
                &mut prompt.name,
                window,
                cx,
                |state| state.placeholder("Name"),
                |app| &mut app.fields,
            );
            if std::mem::take(&mut prompt.focus) {
                self.fields.focus(id, window, cx);
            }
            let offered = self.offered_kinds();
            self.chrome.kind = self.chrome.kind.min(offered.len().saturating_sub(1));
            dialog = dialog
                .child(ui::input(&field))
                .when(!offered.is_empty(), |dialog| {
                    dialog.child(self.kind_list(&offered, cx))
                });
            if let Some(PromptKind::NewFile(dir) | PromptKind::SaveAs(_, dir)) =
                self.prompt.as_ref().map(|prompt| &prompt.kind)
            {
                let root = self.folder();
                let shown = root
                    .as_deref()
                    .and_then(|root| dir.strip_prefix(root).ok())
                    .filter(|inside| !inside.as_os_str().is_empty())
                    .unwrap_or(dir);
                let place = format!("In {}", shown.display());
                dialog = dialog.child(div().text_xs().text_color(p.text_dim).child(place));
            }
        }
        let buttons = div()
            .flex()
            .gap_2()
            .mt_2()
            .child(ui::primary_button("prompt-confirm", action).on_click(cx.listener(
                |this, _, _, cx| {
                    this.confirm_prompt();
                    cx.notify();
                },
            )))
            .child(ui::button("prompt-cancel", "Cancel").on_click(cx.listener(|this, _, _, cx| {
                this.prompt = None;
                cx.notify();
            })));
        Some(ui::backdrop(dialog.child(buttons), dismiss).into_any_element())
    }

    /// The kinds of file the name being typed may end with, for a new file.
    fn offered_kinds(&self) -> Vec<(&'static str, &'static str)> {
        let Some(prompt) = &self.prompt else {
            return Vec::new();
        };
        if !matches!(prompt.kind, PromptKind::NewFile(_) | PromptKind::SaveAs(..)) {
            return Vec::new();
        }
        let kinds = self.file_kinds();
        kind_matches(&prompt.name, &kinds).into_iter().copied().collect()
    }

    /// The list of `offered` kinds under the name, the one chosen lit; a click takes one.
    fn kind_list(&self, offered: &[(&'static str, &'static str)], cx: &mut Cx) -> Div {
        let p = pal();
        let rows = offered.iter().enumerate().map(|(row, (extension, label))| {
            let extension: &'static str = extension;
            div()
                .id(("kind", row))
                .flex()
                .items_center()
                .gap_2()
                .h(px(26.0))
                .px_2()
                .rounded(px(4.0))
                .cursor_pointer()
                .when(row == self.chrome.kind, |row| row.bg(ui::alpha(p.accent, 0.25)))
                .hover(move |style| style.bg(ui::alpha(p.accent, 0.25)))
                .child(file_icon(&format!("file.{extension}")))
                .child(div().flex_1().child(format!(".{extension}")))
                .child(div().text_xs().text_color(p.text_dim).child(*label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.take_kind(extension, window, cx);
                    cx.notify();
                }))
        });
        div()
            .flex()
            .flex_col()
            .w(px(220.0))
            .p_1()
            .rounded(px(6.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .shadow_md()
            .children(rows)
    }

    /// A key in the prompt: the arrows move in the kinds offered, Tab (or Enter once in
    /// them, or after a `.`) takes one; else Enter confirms.
    fn prompt_key(&mut self, key: &str, window: &mut Window, cx: &mut Cx) -> bool {
        let Some(prompt) = &self.prompt else {
            return false;
        };
        let delete = matches!(prompt.kind, PromptKind::Delete(_));
        let dotted = prompt.name.contains('.');
        let offered = self.offered_kinds();
        let chosen = self.chrome.kind.min(offered.len().saturating_sub(1));
        let completing = !offered.is_empty() && (dotted || chosen > 0);
        match key {
            "up" | "down" if !offered.is_empty() => {
                self.chrome.kind = step(chosen, key == "down", offered.len() - 1);
                true
            }
            "tab" if !offered.is_empty() => {
                self.take_kind(offered[chosen].0, window, cx);
                true
            }
            "enter" if completing => {
                self.take_kind(offered[chosen].0, window, cx);
                true
            }
            "enter" if !delete => {
                self.confirm_prompt();
                true
            }
            _ => false,
        }
    }

    /// End the name being typed with `extension`, the caret after it.
    fn take_kind(&mut self, extension: &str, window: &mut Window, cx: &mut Cx) {
        let Some(prompt) = &mut self.prompt else {
            return;
        };
        prompt.name = godcode_core::project::with_extension(&prompt.name, extension);
        self.chrome.kind = 0;
        let id = Id::new(PROMPT_FIELD);
        self.fields.write(id, &prompt.name, window, cx);
        self.fields.focus(id, window, cx);
    }

    /// Do what the prompt asks, with the name typed.
    fn confirm_prompt(&mut self) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        let ctx = self.ctx.clone();
        let name = prompt.name.trim().to_owned();
        match &prompt.kind {
            PromptKind::Word(old) => {
                let old = old.clone();
                self.rename_word(&ctx, &old, &name);
            }
            PromptKind::Condition(line) => self.set_condition(*line, &name),
            PromptKind::Value(inside, variable) => {
                // What it had opened is asked for again with it: its parts may have changed.
                if let Some(session) = &mut self.debug {
                    session.set(*inside, variable, &name);
                }
            }
            PromptKind::Layout => self.save_layout(&name),
            PromptKind::Postgres => self.connect_postgres(&ctx, &name),
            PromptKind::SaveAs(id, dir) => {
                let (id, dir) = (*id, dir.clone());
                if let Err(err) = self.save_named(&ctx, id, &dir, &name) {
                    self.toasts.error(err);
                    prompt.focus = true;
                    self.prompt = Some(prompt);
                }
            }
            _ => match self.file_operation(&ctx, &prompt) {
                Ok(created) => {
                    self.files_changed(&ctx);
                    if let Some(path) = created {
                        self.open_file(&ctx, &path);
                    }
                }
                Err(err) => self.toasts.error(err),
            },
        }
    }

    // ---------------------------------------------------------------------- lists

    fn list_dialog(&mut self, list: List, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let field = self.list_field(list, window, cx);
        let listed = self.listed(list);
        let last = listed.rows.len().saturating_sub(1);
        let selected = self.list_selected(list).map_or(0, |selected| {
            *selected = (*selected).min(last);
            *selected
        });
        let font = ui::code_font(cx);
        let drawn = listed.drawn;
        let rows = listed.rows.into_iter().enumerate().map(|(index, row)| {
            ui::list_row(("list-row", index), index == selected)
                .h(px(28.0))
                .rounded(px(6.0))
                .when(drawn, |row| row.font_family(font.clone()).text_size(px(12.5)))
                .child(div().min_w_0().truncate().child(row))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.answer_list(list, Some(index));
                    cx.notify();
                }))
        });
        let rows: Vec<_> = rows.collect();
        let dismiss = Self::dismisser(cx, move |app| app.answer_list(list, None));
        let width = if drawn { 860.0 } else { 520.0 };
        let mut dialog = ui::dialog(("list", list as usize), listed.title, width, dismiss.clone())
            .when_some(field, |dialog, field| dialog.child(ui::input(&field)))
            .child(self.rows_box().children(rows));
        if !listed.typed {
            dialog = self.hold_keys(dialog, Dialog::List(list), window, cx);
        }
        ui::backdrop(dialog, dismiss).into_any_element()
    }

    /// The field that narrows `list`, when it has one: it keeps the keyboard.
    fn list_field(&mut self, list: List, window: &mut Window, cx: &mut Cx) -> Option<Entity<InputState>> {
        let id = Id::new(("list-field", list));
        let mut typed = std::mem::take(self.list_typed(list)?);
        let before = typed.clone();
        let field = self.fields.bind(
            id,
            &mut typed,
            window,
            cx,
            |state| state.placeholder("Type to narrow the list, or a new name"),
            |app| &mut app.fields,
        );
        if self.dialog() == Some(Dialog::List(list)) && !self.fields.is_focused(id, window, cx) {
            self.fields.focus(id, window, cx);
        }
        let changed = typed != before;
        if let Some(kept) = self.list_typed(list) {
            *kept = typed;
        }
        if changed && let Some(selected) = self.list_selected(list) {
            *selected = 0;
        }
        Some(field)
    }

    /// What was typed to narrow `list`, when it is narrowed by what is typed.
    fn list_typed(&mut self, list: List) -> Option<&mut String> {
        match list {
            List::Branches => self.branches.as_mut().map(|state| &mut state.1),
            List::Tasks => self.tasks.as_mut().map(|state| &mut state.1),
            List::Log => self.log.as_mut().map(|state| &mut state.1),
            List::Plugins => self.plugin_pick.as_mut().map(|state| &mut state.0),
            _ => None,
        }
    }

    /// The row chosen in `list`; `None` when it is not open.
    fn list_selected(&mut self, list: List) -> Option<&mut usize> {
        match list {
            List::Branches => self.branches.as_mut().map(|state| &mut state.2),
            List::Versions => self.versions.as_mut().map(|state| &mut state.1),
            List::Themes => self.themes.as_mut(),
            List::Tasks => self.tasks.as_mut().map(|state| &mut state.2),
            List::Env => self.env_pick.as_mut().map(|state| &mut state.1),
            List::Environments => self.environments.as_mut().map(|state| &mut state.1),
            List::Layouts => self.layout_pick.as_mut(),
            List::Log => self.log.as_mut().map(|state| &mut state.2),
            List::Plugins => self.plugin_pick.as_mut().map(|state| &mut state.1),
        }
    }

    fn listed(&self, list: List) -> Listed {
        let plain = |title, rows| Listed {
            title,
            rows,
            typed: false,
            drawn: false,
        };
        let typed = |title, rows| Listed {
            title,
            rows,
            typed: true,
            drawn: false,
        };
        match list {
            List::Branches => typed("Branches", self.branch_rows().0),
            List::Versions => plain(
                "Local history",
                self.versions.iter().flat_map(|(versions, _)| versions).map(|(label, _)| label.clone()).collect(),
            ),
            List::Themes => plain(
                "Color theme",
                theme::scheme_names().into_iter().map(str::to_owned).collect(),
            ),
            List::Tasks => typed("Run task", self.task_rows().into_iter().map(|(row, _)| row).collect()),
            List::Env => plain(
                "Environment file",
                self.env_pick.as_ref().map(|(rows, _)| rows.clone()).unwrap_or_default(),
            ),
            List::Environments => plain(
                "HTTP environment",
                self.environments.as_ref().map(|(rows, _)| rows.clone()).unwrap_or_default(),
            ),
            List::Layouts => plain("Layout", self.layouts.iter().map(|kept| kept.name.clone()).collect()),
            List::Log => Listed {
                title: if self.log_graph { "Git graph" } else { "Git log" },
                rows: self.log_rows(),
                typed: true,
                drawn: self.log_graph,
            },
            List::Plugins => typed(
                "Plugin command",
                self.plugin_rows().into_iter().map(|(_, _, row)| row).collect(),
            ),
        }
    }

    fn step_list(&mut self, list: List, down: bool) {
        let last = self.listed(list).rows.len().saturating_sub(1);
        let Some(selected) = self.list_selected(list) else {
            return;
        };
        let before = *selected;
        *selected = step(before, down, last);
        let now = *selected;
        self.chrome.rows.scroll_to_item(now);
        // Moving in the schemes tries each on.
        if list == List::Themes && now != before {
            let ctx = self.ctx.clone();
            self.set_scheme(&ctx, now);
        }
    }

    /// `list` was answered: the row at `row` picked, or closed without picking (`None`).
    fn answer_list(&mut self, list: List, row: Option<usize>) {
        let ctx = self.ctx.clone();
        match list {
            List::Branches => self.pick_branch(&ctx, row),
            List::Versions => self.pick_version(&ctx, row),
            List::Themes => {
                self.themes = None;
                if let Some(row) = row {
                    self.set_scheme(&ctx, row);
                }
            }
            List::Tasks => self.pick_task(&ctx, row),
            List::Env => {
                let Some((rows, _)) = self.env_pick.take() else {
                    return;
                };
                if let Some(row) = row {
                    // The first row is for none of them.
                    self.env_file = rows.get(row).filter(|_| row > 0).cloned();
                    let count = self.env_values().len();
                    self.toasts.success(format!(
                        "{count} values for the tests run here, the debugger and the next terminal"
                    ));
                }
            }
            List::Environments => {
                let Some((rows, _)) = self.environments.take() else {
                    return;
                };
                if let Some(row) = row {
                    // The first row is for none of them.
                    self.environment = rows.get(row).filter(|_| row > 0).cloned();
                }
            }
            List::Layouts => self.pick_layout(&ctx, row),
            List::Log => self.pick_commit(row),
            List::Plugins => {
                let offered = self.plugin_rows();
                self.plugin_pick = None;
                if let Some((plugin, command, _)) = row.and_then(|row| offered.get(row)) {
                    self.run_plugin(&ctx, *plugin, *command);
                }
            }
        }
    }

    /// The branches as listed, and whether the last row creates a branch of the name typed.
    fn branch_rows(&self) -> (Vec<String>, bool) {
        let Some((all, typed, _)) = &self.branches else {
            return (Vec::new(), false);
        };
        let wanted = typed.trim();
        let lower = wanted.to_lowercase();
        let narrowed = all
            .iter()
            .filter(|branch| branch.to_lowercase().contains(&lower));
        let mut rows: Vec<String> = narrowed.cloned().collect();
        let new = self.branch_action == Cmd::Branches
            && !wanted.is_empty()
            && !all.iter().any(|branch| branch == wanted);
        if new {
            rows.push(format!("Create branch {wanted}"));
        }
        (rows, new)
    }

    /// Switch to the branch picked, or create it; or merge it, or rebase onto it.
    fn pick_branch(&mut self, ctx: &lite::Context, row: Option<usize>) {
        let (rows, new) = self.branch_rows();
        let Some((_, typed, _)) = self.branches.take() else {
            return;
        };
        let (Some(row), Some(root)) = (row, self.folder()) else {
            return;
        };
        let create = new && row + 1 == rows.len();
        let name = match rows.get(row) {
            Some(_) if create => typed.trim().to_owned(),
            Some(name) => name.clone(),
            None => return,
        };
        let (done, said) = match self.branch_action {
            Cmd::Merge => (
                tools::git(&root, &["merge", &name]),
                format!("Merged {name}"),
            ),
            Cmd::Rebase => (
                tools::git(&root, &["rebase", &name]),
                format!("Rebased onto {name}"),
            ),
            _ if create => (
                tools::git(&root, &["switch", "-c", &name]),
                format!("On new branch {name}"),
            ),
            _ => (
                tools::git(&root, &["switch", &name]),
                format!("On branch {name}"),
            ),
        };
        match done {
            Ok(_) => self.toasts.success(said),
            // A merge that stops on conflicts leaves its markers in the files.
            Err(err) => self.toasts.error(format!(
                "{err}. Conflicts are marked in the files: settle them from the Git menu."
            )),
        }
        self.reload_from_disk(ctx);
        self.files_changed(ctx);
    }

    /// Bring back the text of the version picked of the file in front.
    fn pick_version(&mut self, ctx: &lite::Context, row: Option<usize>) {
        let Some((versions, _)) = self.versions.take() else {
            return;
        };
        let Some((label, file)) = row.and_then(|row| versions.get(row)) else {
            return;
        };
        let read = std::fs::read(file).ok();
        let decoded = read.and_then(|bytes| godcode_core::decode(&bytes));
        match (decoded, self.tabs.get_mut(self.active)) {
            (Some(decoded), Some(tab)) => {
                tab.text = decoded.text;
                tab.touched();
                tab.select(ctx, 0..0);
                // Not saved: Ctrl+Z, or closing without saving, takes it back.
                self.toasts.success(format!("Text of {label} brought back"));
            }
            _ => self.toasts.error("This version cannot be read any more"),
        }
    }

    /// The tasks as listed, each with its command.
    fn task_rows(&self) -> Vec<(String, String)> {
        let Some((all, typed, _)) = &self.tasks else {
            return Vec::new();
        };
        let wanted = typed.to_lowercase();
        let fits = |task: &&(String, String)| task.0.to_lowercase().contains(&wanted);
        let rows = all.iter().filter(fits);
        rows.map(|(name, command)| (format!("{name}      {command}"), command.clone()))
            .collect()
    }

    /// Run the task picked in the terminal.
    fn pick_task(&mut self, ctx: &lite::Context, row: Option<usize>) {
        let shown = self.task_rows();
        self.tasks = None;
        let Some((_, command)) = row.and_then(|row| shown.into_iter().nth(row)) else {
            return;
        };
        // What stands for the file in front and its project is written in now.
        let file = self.tabs.get(self.active).and_then(|tab| tab.path.clone());
        let command = tools::with_places(&command, file.as_deref(), self.folder().as_deref());
        self.run_task(ctx, command);
    }

    /// Put the layout picked on show.
    fn pick_layout(&mut self, ctx: &lite::Context, row: Option<usize>) {
        self.layout_pick = None;
        let Some(layout) = row.and_then(|row| self.layouts.get(row)).cloned() else {
            return;
        };
        (self.side, self.sidebar) = (layout.side, layout.sidebar);
        (self.minimap, self.sticky, self.zen) = (layout.minimap, layout.sticky, layout.zen);
        match layout.bottom {
            // A terminal is started when none runs.
            Some(Bottom::Terminal) => self.show_terminal(ctx),
            bottom => self.bottom = bottom,
        }
    }

    /// The commits as listed.
    fn log_rows(&self) -> Vec<String> {
        let Some((all, typed, _)) = &self.log else {
            return Vec::new();
        };
        let wanted = typed.to_lowercase();
        let fits = |commit: &&String| commit.to_lowercase().contains(&wanted);
        all.iter().filter(fits).cloned().collect()
    }

    /// Show what the commit picked changed.
    fn pick_commit(&mut self, row: Option<usize>) {
        let rows = self.log_rows();
        let picked = row.and_then(|row| rows.get(row));
        let hash = picked.and_then(|row| git::hash_in(row)).map(str::to_owned);
        // A line that only draws the branches is no commit to show: the list stays.
        if picked.is_some() && hash.is_none() {
            return;
        }
        self.log = None;
        let (Some(hash), Some(root)) = (hash, self.folder()) else {
            return;
        };
        let args = [
            "-c",
            "core.quotepath=off",
            "show",
            "--no-color",
            "--format=",
            &hash,
        ];
        match tools::git(&root, &args) {
            Ok(printed) => {
                let title = format!("Commit {hash}: before  |  after");
                self.diff = Some((title, git::side_by_side(&printed, true)));
            }
            Err(err) => self.toasts.error(err),
        }
    }

    /// The commands of the plugins as listed: the plugin, the command, the row.
    fn plugin_rows(&self) -> Vec<(usize, usize, String)> {
        let Some((typed, _)) = &self.plugin_pick else {
            return Vec::new();
        };
        let wanted = typed.to_lowercase();
        let mut offered = Vec::new();
        for (plugin, loaded) in self.plugins.iter().enumerate() {
            for (command, name) in loaded.commands().iter().enumerate() {
                let keys = loaded.keys(command).map(ToString::to_string);
                let keys = keys.map_or_else(String::new, |keys| format!("      {keys}"));
                // What it does with what it gives, when that is not to replace the text.
                let does = match loaded.kind(command) {
                    crate::plugins::Kind::Replace => "",
                    crate::plugins::Kind::Insert => "  (inserts)",
                    crate::plugins::Kind::Show => "  (shows)",
                    crate::plugins::Kind::Open => "  (new file)",
                };
                let row = format!("{}: {name}{does}{keys}", loaded.name());
                if row.to_lowercase().contains(&wanted) {
                    offered.push((plugin, command, row));
                }
            }
        }
        offered
    }
}

// --------------------------------------------------------------------------- menus

/// Fill `menu` with the entries of the menu `title`: commands with their icon and
/// shortcut, `None` being a separator. Commands put away together show as one entry that
/// opens on them, where the first of them would stand.
pub(super) fn command_menu(
    mut menu: PopupMenu,
    title: &str,
    items: &[Option<Cmd>],
    app: &WeakEntity<GodApp>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for item in items {
        let inside = |(of, _, held): &&(&str, &str, &[Cmd])| {
            *of == title && item.is_some_and(|cmd| held.contains(&cmd))
        };
        if let Some((_, name, held)) = SUBMENUS.iter().find(inside) {
            if held.first() == item.as_ref() {
                let app = app.clone();
                menu = menu.submenu(*name, window, cx, move |menu, _, _| {
                    let specs = held.iter().filter_map(|cmd| spec_of(*cmd));
                    specs.fold(menu.min_w(px(260.0)), |menu, spec| menu.item(command_item(spec, &app)))
                });
            }
            continue;
        }
        menu = match item.and_then(spec_of) {
            Some(spec) => menu.item(command_item(spec, app)),
            None => menu.separator(),
        };
    }
    menu
}

/// An entry of a menu that runs the command of `spec`.
fn command_item(spec: &'static Spec, app: &WeakEntity<GodApp>) -> PopupMenuItem {
    let app = app.clone();
    let cmd = spec.cmd;
    PopupMenuItem::element(move |_, _| {
        div()
            .flex()
            .items_center()
            .gap_4()
            .w_full()
            .child(ui::with_icon(spec.glyph, spec.label).flex_1())
            .child(
                div()
                    .text_xs()
                    .text_color(pal().text_dim)
                    .child(spec.shortcut),
            )
    })
    .on_click(move |_, _, cx| {
        let _ = app.update(cx, |app, cx| app.click(cmd, cx));
    })
}

/// The menu of the tab at `index`.
fn tab_menu(menu: PopupMenu, index: usize, app: &WeakEntity<GodApp>) -> PopupMenu {
    // `None`: close it.
    let entries = [
        (icon::X, "Close", None),
        (icon::X_SQUARE, "Close Others", Some(TabAction::CloseOthers)),
        (
            icon::ARROW_RIGHT,
            "Close to the Right",
            Some(TabAction::CloseRight),
        ),
        (icon::X_SQUARE, "Close All", Some(TabAction::CloseAll)),
        (icon::PUSH_PIN, "Pin or Unpin", Some(TabAction::Pin)),
        (icon::COPY, "Copy Path", Some(TabAction::CopyPath)),
        (icon::TARGET, "Select in Explorer", Some(TabAction::Reveal)),
    ];
    entries.into_iter().fold(menu, |menu, (glyph, label, action)| {
        let menu = match action {
            Some(TabAction::CopyPath) => menu.separator(),
            _ => menu,
        };
        let app = app.clone();
        let item = PopupMenuItem::element(move |_, _| ui::with_icon(glyph, label)).on_click(
            move |_, _, cx| {
                let _ = app.update(cx, |app, cx| {
                    match action {
                        Some(action) => app.tab_action(index, action),
                        None => {
                            let ctx = app.ctx.clone();
                            app.request_close(&ctx, index);
                        }
                    }
                    cx.notify();
                });
            },
        );
        menu.item(item)
    })
}

// ------------------------------------------------------------------------- pieces

/// `selected` one row up or down, kept within `0..=last`.
fn step(selected: usize, down: bool, last: usize) -> usize {
    match down {
        true => (selected + 1).min(last),
        false => selected.saturating_sub(1).min(last),
    }
}

/// What builds a tooltip saying `text`.
fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

/// A glyph and a word in one text, for a part drawn in the font of the icons.
fn ui_text(glyph: &str, text: &str) -> String {
    format!("{glyph} {text}")
}

/// A thin upright line between groups of buttons.
fn rule() -> Div {
    div().w(px(1.0)).h(px(16.0)).mx_1().bg(pal().border)
}

/// A part of the breadcrumbs, clickable.
fn crumb(id: impl Into<ElementId>, label: impl IntoElement, strong: bool) -> Stateful<Div> {
    let p = pal();
    div()
        .id(id)
        .px(px(5.0))
        .rounded(px(4.0))
        .cursor_pointer()
        .text_color(if strong { p.text } else { p.text_dim })
        .hover(move |style| style.bg(p.hover))
        .child(label)
}

/// A clickable text of the status bar, with a tooltip.
fn status_button(
    id: impl Into<ElementId>,
    label: impl IntoElement,
    tip: impl Into<SharedString>,
) -> Stateful<Div> {
    let p = pal();
    div()
        .id(id)
        .px_1()
        .rounded(px(4.0))
        .cursor_pointer()
        .hover(move |style| style.bg(p.hover).text_color(p.text))
        .tooltip(tooltip(tip))
        .child(label)
}

/// A button of the activity bar: its glyph turns solid while what it shows is on show.
fn activity_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    tip: &'static str,
    on: bool,
) -> Stateful<Div> {
    let p = pal();
    let glyph = if on {
        ui::icon_filled(glyph)
    } else {
        ui::icon(glyph)
    };
    // The view on show is told by a bar of the accent at the edge of the window.
    let marker = div()
        .absolute()
        .left(px(-7.0))
        .top(px(7.0))
        .w(px(3.0))
        .h(px(20.0))
        .rounded(px(2.0))
        .when(on, |marker| marker.bg(p.accent));
    div()
        .id(id)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(32.0))
        .rounded(px(6.0))
        .text_size(px(18.0))
        .text_color(if on { p.text } else { p.text_dim })
        .cursor_pointer()
        .when(on, |button| button.bg(p.hover))
        .hover(move |style| style.bg(p.hover).text_color(p.text))
        .active(move |style| style.bg(p.selected))
        .tooltip(tooltip(tip))
        .child(marker)
        .child(glyph)
}

/// The row of a definition of the file in front, in the palette.
fn symbol_row(symbol: &Symbol) -> (Div, String, String) {
    (
        ui::icon(symbol_icon(symbol.kind).0),
        symbol.name.clone(),
        format!("{}, line {}", symbol.kind, symbol.line + 1),
    )
}

/// The icon of the file `name`: the logo of its language in its colour, a letter badge for
/// a language without one, or a solid glyph.
fn file_icon(name: &str) -> Div {
    let icon = tools::file_icon(name);
    let color = ui::hsla(icon.color);
    let frame = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(18.0))
        .h(px(18.0));
    if let Some(logo) = icon.logo {
        return frame
            .font_family(ui::LOGOS)
            .text_size(px(15.0))
            .text_color(color)
            .child(logo.to_string());
    }
    let Some(label) = icon.badge else {
        return frame.child(ui::icon_filled(icon.glyph).text_size(px(16.0)).text_color(color));
    };
    let light = u32::from(icon.color.r()) * 299
        + u32::from(icon.color.g()) * 587
        + u32::from(icon.color.b()) * 114
        > 150_000;
    let ink = if light {
        rgb(0x14_16_1A)
    } else {
        rgb(0xFF_FF_FF)
    };
    let size = if label.len() > 1 { 9.0 } else { 10.5 };
    frame.child(
        div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(17.0))
            .h(px(15.0))
            .rounded(px(3.0))
            .bg(color)
            .text_color(ink)
            .text_size(px(size))
            .font_family(ui::CODE_FONT)
            .font_weight(FontWeight::BOLD)
            .child(label),
    )
}

/// Height of the title bar the app draws in place of the system's.
const TITLE_BAR_HEIGHT: f32 = 38.0;
/// Width of a window button, as Windows draws them.
const CONTROL_WIDTH: f32 = 46.0;
const CLOSE_RED: u32 = 0xC42B1C;

/// The empty part of the title bar: it moves the window, a double click maximizes it.
fn drag_area(content: Div) -> impl IntoElement {
    div()
        .id("drag")
        .flex()
        .flex_1()
        .h_full()
        .items_center()
        .min_w(px(24.0))
        .window_control_area(WindowControlArea::Drag)
        // Windows moves the window itself, from the area above.
        .when(!cfg!(windows), |area| {
            area.on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                .on_click(|event, window, _| {
                    if event.click_count() == 2 {
                        window.zoom_window();
                    }
                })
        })
        .child(content)
}

/// Minimize, maximize and close, drawn as Windows draws them. macOS keeps its own.
fn window_controls(window: &Window) -> impl IntoElement {
    if cfg!(target_os = "macos") {
        return div();
    }
    let p = pal();
    let maximize = if window.is_maximized() {
        icon::COPY
    } else {
        icon::SQUARE
    };
    let control = |id: &'static str, glyph: &'static str, area: WindowControlArea| {
        let (hover, hover_text) = if area == WindowControlArea::Close {
            (Hsla::from(rgb(CLOSE_RED)), gpui_kit::white())
        } else {
            (p.hover, p.text)
        };
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(CONTROL_WIDTH))
            .h_full()
            .text_color(p.text_dim)
            .hover(move |style| style.bg(hover).text_color(hover_text))
            .window_control_area(area)
            .child(ui::icon(glyph))
            .when(!cfg!(windows), |control| {
                control.on_click(move |_, window, _| match area {
                    WindowControlArea::Min => window.minimize_window(),
                    WindowControlArea::Max => window.zoom_window(),
                    _ => window.remove_window(),
                })
            })
    };
    div()
        .flex()
        .h_full()
        .child(control("minimize", icon::MINUS, WindowControlArea::Min))
        .child(control("maximize", maximize, WindowControlArea::Max))
        .child(control("close", icon::X, WindowControlArea::Close))
}
