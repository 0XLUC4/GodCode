//! The window of CodeEditor in GPUI: each frame runs the logic as it always ran (polls,
//! shortcuts, the commands chosen), then lays out the bars, panels and dialogs.
//!
//! The logic talks to the window through [`Context`] (see `lite`): the keys and clicks are
//! put in it before the logic runs, and what the logic asked (a title, the clipboard, a
//! repaint) is carried out after.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::*;

use super::{Bottom, Closing, GodApp, Side};
use crate::lite::{self, Event, Key, Modifiers, ViewportCommand};
use crate::ui::{self, pal};

/// The context of the GPUI view of the app.
pub(super) type Cx<'a> = gpui_kit::Context<'a, GodApp>;

/// How often the app looks at what its threads found, while nothing else wakes it.
const POLL: Duration = Duration::from_millis(120);
pub(super) const ACTIVITY_WIDTH: f32 = 48.0;
pub(super) const SIDE_WIDTH: f32 = 260.0;
pub(super) const BOTTOM_HEIGHT: f32 = 240.0;
pub(super) const CHAT_WIDTH: f32 = 400.0;

impl GodApp {
    /// The app in `window`, with `paths` (files or one folder) opened.
    pub fn open(paths: Vec<PathBuf>, window: &mut Window, cx: &mut Cx) -> Self {
        let ctx = lite::Context::default();
        let storage = crate::storage::Storage::load();
        let mut app = Self::new(&storage, &ctx, paths);
        app.storage = storage;
        app.apply_commands(window, cx);
        ui::sync_theme(window, cx);

        // Shortcuts are seen before the field with the keyboard sees them.
        let this = cx.entity().downgrade();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let Some(this) = this.upgrade() else {
                return;
            };
            if this.update(cx, |app, cx| app.key(&event.keystroke, window, cx)) {
                cx.stop_propagation();
            }
        });
        app.subscriptions.push(keys);

        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |app, cx| app.may_close(window, cx))
                .unwrap_or(true)
        });

        app.clock_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
        app
    }

    /// A key pressed anywhere in the window: whether a shortcut took it.
    fn key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Cx) -> bool {
        if self.dialog_key(keystroke, window, cx) || self.popup_key(keystroke, cx) {
            return true;
        }
        // The file tree, holding the keyboard, takes F2, Delete or Ctrl+D before the editor.
        if self.explorer_key(keystroke, window, cx) {
            return true;
        }
        let Some(key) = Key::from_gpui(&keystroke.key) else {
            return self.terminal_key(keystroke, window, cx);
        };
        let modifiers = Modifiers::from_gpui(&keystroke.modifiers);
        let event = Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let ctx = self.ctx.clone();
        ctx.begin(modifiers, true, window.scale_factor());
        // What an editor heard since the last frame waits for it, out of the way.
        let waiting = ctx.input_mut(|input| std::mem::take(&mut input.events));
        ctx.push_event(event.clone());
        let mut clicked = Vec::new();
        self.shortcuts(&ctx, &mut clicked);
        let taken = !ctx.has_event(&event);
        ctx.input_mut(|input| input.events = waiting);
        if taken {
            self.pending.extend(clicked);
            cx.notify();
            return true;
        }
        // Not a shortcut: the terminal takes every key while it has the keyboard.
        self.terminal_key(keystroke, window, cx)
    }

    /// The window is asked to close: it does once nothing unsaved is left, or the user
    /// said to close anyway.
    fn may_close(&mut self, window: &mut Window, cx: &mut Cx) -> bool {
        let ctx = self.ctx.clone();
        ctx.ask_close();
        self.guard_close(&ctx);
        let kept = ctx
            .take_commands()
            .into_iter()
            .any(|command| command == ViewportCommand::CancelClose);
        ctx.end();
        if kept {
            cx.notify();
            return false;
        }
        self.write_settings(window);
        true
    }

    fn write_settings(&mut self, window: &Window) {
        let bounds = window.window_bounds();
        let size = bounds.get_bounds().size;
        crate::window::track(
            lite::vec2(f32::from(size.width), f32::from(size.height)),
            matches!(bounds, WindowBounds::Maximized(_)),
            false,
        );
        let mut storage = std::mem::take(&mut self.storage);
        self.save_settings(&mut storage);
        if let Err(err) = storage.flush() {
            eprintln!("{}: {err}", crate::APP_NAME);
        }
        self.storage = storage;
    }

    /// Carry out what the logic asked of the window.
    fn apply_commands(&mut self, window: &mut Window, cx: &mut Cx) {
        let ctx = self.ctx.clone();
        for command in ctx.take_commands() {
            match command {
                ViewportCommand::Title(title) => window.set_window_title(&title),
                ViewportCommand::Close => {
                    self.write_settings(window);
                    window.remove_window();
                }
                ViewportCommand::CancelClose => {}
                ViewportCommand::Focus => window.activate_window(),
                ViewportCommand::RequestCut
                | ViewportCommand::RequestCopy
                | ViewportCommand::RequestPaste => self.clipboard_request(command, window, cx),
                ViewportCommand::CodeFont(bytes) => {
                    let family = bytes.and_then(|bytes| ui::load_code_font(bytes, cx));
                    let family = family.unwrap_or_else(|| ui::CODE_FONT.into());
                    cx.set_global(ui::CodeFont(family));
                    window.refresh();
                }
            }
        }
        if let Some(text) = ctx.take_copied() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        if let Some(at) = ctx.take_repaint() {
            let wait = at.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                // Not `request_animation_frame`: this also runs outside of a frame.
                cx.notify();
            } else {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
        }
    }

    /// The logic of a frame, before anything is laid out: as `ui` ran it under egui.
    fn frame(&mut self, ctx: &lite::Context) {
        let mut clicked = std::mem::take(&mut self.pending);
        self.track_activity(ctx);
        self.poll();
        self.shortcuts(ctx, &mut clicked);
        self.plugin_keys(ctx);
        self.update_title(ctx);
        self.refresh_find();
        self.refresh_problems();
        self.settle_panes();
        self.refresh_symbols();
        self.refresh_blame();
        // Left for another line, the call is no longer the one being written.
        if self
            .signature
            .as_ref()
            .is_some_and(|(line, ..)| *line != self.caret_line)
        {
            self.signature = None;
        }
        // Back from another program: it may have changed the files.
        let focused = ctx.input(|input| input.focused);
        if focused && !std::mem::replace(&mut self.was_focused, focused) {
            self.reload_from_disk(ctx);
        }
        self.was_focused = focused;
        self.refresh_occurrences();
        self.save_idle(ctx);
        self.sync_server(ctx);
        self.poll_servers(ctx);
        // After the servers were heard: one that just said what it can do is asked at once.
        self.ask_hints();
        self.ask_folds();
        self.suggest_at_a_pause(ctx);
        self.poll_git(ctx);
        self.poll_debug(ctx);
        self.poll_tests();
        // The tab in front is the most recent of the recent files.
        if let Some(tab) = self.tabs.get_mut(self.active)
            && tab.used != self.clock
        {
            self.clock += 1;
            tab.used = self.clock;
        }
        self.follow_preview();
        for cmd in clicked {
            self.run(ctx, cmd);
        }
    }

    /// Ask the logic to run `cmd` at the next frame.
    pub(super) fn click(&mut self, cmd: super::Cmd, cx: &mut Cx) {
        self.pending.push(cmd);
        cx.notify();
    }

    /// A listener that runs `cmd`: for the `on_click` of a button.
    pub(super) fn on_cmd(
        cmd: super::Cmd,
        cx: &mut Cx,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &ClickEvent, _, cx| this.click(cmd, cx))
    }
}

impl Render for GodApp {
    fn render(&mut self, window: &mut Window, cx: &mut Cx) -> impl IntoElement {
        let ctx = self.ctx.clone();
        let modifiers = Modifiers::from_gpui(&window.modifiers());
        ctx.begin(modifiers, window.is_window_active(), window.scale_factor());
        if !matches!(window.window_bounds(), WindowBounds::Fullscreen(_)) {
            let bounds = window.window_bounds();
            let size = bounds.get_bounds().size;
            crate::window::track(
                lite::vec2(f32::from(size.width), f32::from(size.height)),
                matches!(bounds, WindowBounds::Maximized(_)),
                false,
            );
        }
        self.frame(&ctx);
        ui::sync_theme_if_changed(window, cx);
        let root = self.layout(window, cx);
        ctx.end();
        self.fields.end_frame();
        self.apply_commands(window, cx);
        if let Some(ask) = self.file_ask.take() {
            self.ask_file(ask, window, cx);
        }
        root
    }
}

impl GodApp {
    /// Show the system dialog for `ask`; its answer comes back in a later frame.
    fn ask_file(&mut self, ask: super::FileAsk, window: &mut Window, cx: &mut Cx) {
        use super::FileAsk;
        let pick = |files: bool, multiple: bool| PathPromptOptions {
            files,
            directories: !files,
            multiple,
            prompt: None,
        };
        let paths = match &ask {
            FileAsk::SaveTab(id, start) => {
                let name = self.tabs.iter().find(|tab| tab.id == *id).map(|tab| tab.name.clone());
                let answer = cx.prompt_for_new_path(start, name.as_deref());
                cx.spawn_in(window, async move |this, cx| {
                    let chosen = answer.await.ok().and_then(Result::ok).flatten();
                    let _ = this.update(cx, |app, cx| {
                        app.file_answer(ask, chosen.into_iter().collect());
                        cx.notify();
                    });
                })
                .detach();
                return;
            }
            FileAsk::OpenFiles => cx.prompt_for_paths(pick(true, true)),
            FileAsk::Font => cx.prompt_for_paths(pick(true, false)),
            FileAsk::OpenFolder | FileAsk::ProjectLocation => cx.prompt_for_paths(pick(false, false)),
        };
        cx.spawn_in(window, async move |this, cx| {
            let chosen = paths.await.ok().and_then(Result::ok).flatten();
            let _ = this.update(cx, |app, cx| {
                app.file_answer(ask, chosen.unwrap_or_default());
                cx.notify();
            });
        })
        .detach();
    }
}

impl GodApp {
    fn layout(&mut self, window: &mut Window, cx: &mut Cx) -> Div {
        let p = pal();
        let zen = self.zen;
        let menu = self.menu_bar(window, cx);
        let body = if self.at_home() {
            div()
                .flex_1()
                .min_h_0()
                .bg(p.bg)
                .child(self.welcome(window, cx))
        } else {
            self.workbench(zen, window, cx)
        };
        let mut overlays = Vec::new();
        self.chrome_overlays(window, cx, &mut overlays);
        self.code_overlays(window, cx, &mut overlays);
        self.window_overlays(window, cx, &mut overlays);
        self.assist_overlays(window, cx, &mut overlays);
        // The keyboard context of the window would tell an open menu, but reading it
        // during render panics before the first frame: overlays alone hide the player.
        self.place_player(!overlays.is_empty(), window);
        let dropped = cx.listener(|this, paths: &ExternalPaths, _, cx| {
            this.ctx.drop_files(paths.paths().to_vec());
            cx.notify();
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.bg)
            .text_color(p.text)
            // Zoom is for the code only: the panels, tree and bars keep their size, as in Zed.
            .text_size(px(13.0))
            .font_family(".SystemUIFont")
            .on_modifiers_changed(cx.listener(|_, _: &ModifiersChangedEvent, _, cx| cx.notify()))
            .on_drop(dropped)
            .child(menu)
            .child(body)
            .children(overlays)
    }

    /// Everything under the menu bar when a folder or a file is open.
    fn workbench(&mut self, zen: bool, window: &mut Window, cx: &mut Cx) -> Div {
        let p = pal();
        // The middle: tabs, the bars over the code, the code and what stands beside it.
        let mut middle = div().flex().flex_col().flex_1().min_w_0().min_h_0();
        if !self.tabs.is_empty() && !zen {
            middle = middle
                .child(self.editor_tabs(window, cx))
                .child(self.breadcrumbs(window, cx));
        }
        if !zen && self.has_server_offer() {
            middle = middle.child(self.server_offer(window, cx));
        }
        if self.find.open && !self.tabs.is_empty() {
            middle = middle.child(self.find_bar(window, cx));
        }
        let mut code_row = div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(self.editor_area(window, cx));
        if self.right.is_some() && !self.split_down {
            code_row = code_row.child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .border_l_1()
                    .border_color(p.border)
                    .child(self.split_area(window, cx)),
            );
        }
        if self.preview && self.is_markdown() {
            code_row = code_row.child(self.preview_panel(window, cx));
        }
        if self.web_open && !zen {
            code_row = code_row.child(self.web_panel(window, cx));
        }
        middle = middle.child(code_row);
        if self.right.is_some() && self.split_down {
            middle = middle.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(p.border)
                    .child(self.split_area(window, cx)),
            );
        }
        if self.bottom.is_some() && !zen {
            middle = middle.child(self.bottom_panel(window, cx));
        }

        let mut row = div().flex().flex_1().min_h_0();
        if !zen {
            row = row.child(self.activity_bar(window, cx));
        }
        if self.sidebar && !zen {
            let side = match self.side {
                Side::Explorer => self.explorer_panel(window, cx),
                Side::Search => self.search_panel(window, cx),
                Side::Git => self.git_panel(window, cx),
                Side::Structure => self.structure_panel(window, cx),
            };
            row = row.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(SIDE_WIDTH))
                    .py_2()
                    .bg(p.bg)
                    .border_r_1()
                    .border_color(p.border)
                    .child(side),
            );
        }
        row = row.child(middle);
        if self.chat.open && !zen {
            row = row.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(CHAT_WIDTH))
                    .py_2()
                    .bg(p.surface)
                    .border_l_1()
                    .border_color(p.border)
                    .child(self.assistant_panel(window, cx)),
            );
        }
        let mut body = div().flex().flex_col().flex_1().min_h_0().child(row);
        if !zen {
            body = body.child(self.status_bar(window, cx));
        }
        body
    }

    /// Whether the bottom panel shows `what`.
    pub(super) fn bottom_is(&self, what: Bottom) -> bool {
        self.bottom == Some(what)
    }

    /// Whether a dialog asks for the whole window.
    pub(super) fn closing_window(&self) -> bool {
        matches!(self.closing, Some(Closing::Window))
    }

    /// Cut, copy or paste asked from a menu: they go to what has the keyboard.
    fn clipboard_request(&mut self, command: ViewportCommand, window: &mut Window, cx: &mut Cx) {
        let action: Box<dyn Action> = match command {
            ViewportCommand::RequestCut => Box::new(gpui_kit::component::input::Cut),
            ViewportCommand::RequestCopy => Box::new(gpui_kit::component::input::Copy),
            _ => Box::new(gpui_kit::component::input::Paste),
        };
        window.dispatch_action(action, cx);
    }
}
