//! The panel under the code: terminal, problems, notes, answer, debugger, tests.

use std::collections::HashMap;
use std::ops::Range;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::view::{BOTTOM_HEIGHT, Cx};
use super::{Bottom, Cmd, GodApp, Prompt, PromptKind, Severity, file_name};
use crate::icon;
use crate::lite::{Color32, Id};
use crate::terminal::Terminal;
use crate::ui::{self, pal};

const ERROR: Color32 = Color32::from_rgb(0xF1, 0x4C, 0x4C);
const WARNING: Color32 = Color32::from_rgb(0xCC, 0xA7, 0x00);
const PASSED: Color32 = Color32::from_rgb(0x3F, 0xB9, 0x50);
const FAILED: Color32 = Color32::from_rgb(0xE5, 0x53, 0x4B);
/// The panel is never made smaller than this, nor so tall that the code has no room.
const MIN_HEIGHT: f32 = 80.0;
const CODE_ROOM: f32 = 160.0;

/// What the panel keeps between frames: its height, and where its outputs are scrolled.
pub(super) struct Panel {
    height: f32,
    /// The outputs that keep their last line in view, with how long each was last seen.
    outputs: HashMap<&'static str, (ScrollHandle, usize)>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            height: BOTTOM_HEIGHT,
            outputs: HashMap::new(),
        }
    }
}

impl Panel {
    /// Text printed by something, in the code font, with a button to copy it. With
    /// `follow`, it scrolls to its last line each time it grows.
    fn output(&mut self, id: &'static str, text: &str, follow: bool, cx: &App) -> Stateful<Div> {
        let (scroll, seen) = self.outputs.entry(id).or_insert_with(|| (ScrollHandle::new(), 0));
        if follow && text.len() != *seen {
            scroll.scroll_to_bottom();
        }
        *seen = text.len();
        let copied = text.to_owned();
        let copy = ui::small_icon_button((id, 0_usize), icon::COPY, "Copy all").on_click(
            move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone())),
        );
        div()
            .id(id)
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .id((id, 1_usize))
                    .size_full()
                    .overflow_scroll()
                    .track_scroll(scroll)
                    .px_3()
                    .font_family(ui::code_font(cx))
                    .whitespace_nowrap()
                    .child(text.to_owned()),
            )
            .when(!text.is_empty(), |output| {
                output.child(div().absolute().top_0().right(px(14.0)).child(copy))
            })
    }
}

/// What is dragged to make the panel taller or shorter: its top edge.
struct ResizeBottom;

impl Render for ResizeBottom {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

fn terminal_of(app: &mut GodApp) -> Option<&mut Terminal> {
    app.terminal.as_mut()
}

/// A line that says there is nothing to show, or why.
fn note(text: impl Into<SharedString>) -> Div {
    div().px_2p5().py_1().child(ui::dim(text))
}

/// A row of a list with a glyph before its label.
fn marked_row(
    id: impl Into<ElementId>,
    glyph: &'static str,
    ink: Hsla,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    ui::list_row(id, false)
        .pl(px(10.0))
        .child(ui::icon(glyph).w(px(16.0)).text_color(ink))
        .child(label.into())
}

/// A column of the debugger or of the tests: a title over what scrolls.
fn column(title: &'static str, id: &'static str) -> (Div, Stateful<Div>) {
    let titled = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .child(ui::heading(title).px_2p5().py_1());
    let list = div().id(id).flex().flex_col().flex_1().min_h_0().overflow_y_scroll();
    (titled, list)
}

impl GodApp {
    /// The panel and its tabs.
    pub(super) fn bottom_panel(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let Some(shown) = self.bottom else {
            return Empty.into_any_element();
        };
        let p = pal();
        let header = self.bottom_header(shown, cx);
        let body = match shown {
            Bottom::Terminal => self.terminal_view(window, cx),
            Bottom::Problems => self.problem_list(cx),
            Bottom::Todo => self.todo_list(cx),
            Bottom::Debug => self.debug_panel(window, cx),
            Bottom::Tests => self.tests_list(cx),
            Bottom::Response if self.socket.is_some() => self.socket_view(window, cx),
            Bottom::Response => self.response_view(cx),
        };
        let edge = div()
            .id("bottom-edge")
            .absolute()
            .top(px(-3.0))
            .left_0()
            .right_0()
            .h(px(6.0))
            .cursor_row_resize()
            .on_drag(ResizeBottom, |_, _, _, cx| cx.new(|_| ResizeBottom));
        let resize = cx.listener(|this, event: &DragMoveEvent<ResizeBottom>, window, cx| {
            let tallest = f32::from(window.viewport_size().height) - CODE_ROOM;
            let height = f32::from(event.bounds.bottom() - event.event.position.y);
            this.bottom_view.height = height.min(tallest).max(MIN_HEIGHT);
            cx.notify();
        });
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .h(px(self.bottom_view.height))
            .bg(p.bg)
            .border_t_1()
            .border_color(p.border)
            .on_drag_move(resize)
            .child(header)
            .child(div().flex().flex_col().flex_1().min_h_0().child(body))
            .child(edge)
            .into_any_element()
    }

    /// A key pressed anywhere: whether the terminal took it, having the keyboard.
    pub(super) fn terminal_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Cx,
    ) -> bool {
        let shown = self.bottom_is(Bottom::Terminal) && !self.zen;
        let Some(terminal) = self.terminal.as_mut().filter(|_| shown) else {
            return false;
        };
        let taken = terminal.is_focused(window) && terminal.key(keystroke, cx);
        if taken {
            cx.notify();
        }
        taken
    }

    /// The tabs of the panel, then the buttons of the one shown.
    fn bottom_header(&self, shown: Bottom, cx: &mut Cx) -> Div {
        let p = pal();
        let views = [
            (Bottom::Problems, format!("PROBLEMS  {}", self.problems().len()), Cmd::Problems),
            (Bottom::Todo, format!("TODO  {}", self.todos.len()), Cmd::Todo),
            (Bottom::Response, "RESPONSE".to_owned(), Cmd::Response),
            (Bottom::Debug, "DEBUG".to_owned(), Cmd::DebugPanel),
            (Bottom::Tests, format!("TESTS  {}", self.tests.1.len()), Cmd::TestsPanel),
            (Bottom::Terminal, "TERMINAL".to_owned(), Cmd::ToggleTerminal),
        ];
        let tabs = views.into_iter().enumerate().map(|(index, (view, title, cmd))| {
            let active = view == shown;
            div()
                .id(("bottom-tab", index))
                .flex()
                .items_center()
                .h(px(24.0))
                .px_2()
                .rounded(px(4.0))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if active { p.text } else { p.text_dim })
                .when(active, |tab| tab.bg(p.selected))
                .when(!active, |tab| {
                    tab.cursor_pointer()
                        .hover(move |style| style.bg(p.hover).text_color(p.text))
                        .on_click(GodApp::on_cmd(cmd, cx))
                })
                .child(title)
        });
        let tabs: Vec<_> = tabs.collect();
        // Left to right, then the button closing the panel.
        let (close, tools): (Cmd, &[(&'static str, &'static str, Cmd)]) = match shown {
            Bottom::Problems => (
                Cmd::Problems,
                &[(icon::BUG, "Check for problems (Ctrl+Shift+B)", Cmd::Check)],
            ),
            Bottom::Todo => (Cmd::Todo, &[]),
            Bottom::Tests => (
                Cmd::TestsPanel,
                &[(
                    icon::PLAY,
                    "Run all the tests and show what passed (Ctrl+Alt+T)",
                    Cmd::TestResults,
                )],
            ),
            Bottom::Debug => (
                Cmd::DebugPanel,
                &[
                    (icon::BUG, "Debug this file (Ctrl+F5)", Cmd::Debug),
                    (icon::PLAY, "Continue (F5)", Cmd::Run),
                    (icon::ARROW_ELBOW_DOWN_RIGHT, "Step over (F10)", Cmd::StepOver),
                    (icon::ARROW_LINE_DOWN, "Step into (F11)", Cmd::StepInto),
                    (icon::ARROW_LINE_UP, "Step out (Shift+F11)", Cmd::StepOut),
                    (icon::STOP, "Stop (Shift+F5)", Cmd::StopDebug),
                ],
            ),
            Bottom::Response => (
                Cmd::Response,
                &[(icon::PLAY, "Send the request at the caret (F5)", Cmd::Run)],
            ),
            Bottom::Terminal => (
                Cmd::ToggleTerminal,
                &[
                    (icon::PLAY, "Run file (F5)", Cmd::Run),
                    (icon::BROOM, "Clear terminal", Cmd::ClearTerminal),
                    (icon::ARROW_CLOCKWISE, "Restart terminal", Cmd::RestartTerminal),
                ],
            ),
        };
        let buttons = tools.iter().enumerate().map(|(index, (glyph, tip, cmd))| {
            ui::small_icon_button(("bottom-tool", index), glyph, tip)
                .on_click(GodApp::on_cmd(*cmd, cx))
        });
        let buttons: Vec<_> = buttons.collect();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .h(px(32.0))
            .px_1p5()
            .children(tabs)
            .child(div().flex_1())
            .children(buttons)
            .child(
                ui::small_icon_button("bottom-close", icon::X, "Close panel")
                    .on_click(GodApp::on_cmd(close, cx)),
            )
    }

    fn terminal_view(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let font_size = px(13.0 * self.zoom);
        match &mut self.terminal {
            Some(terminal) => div()
                .flex_1()
                .min_h_0()
                .px(px(10.0))
                .child(terminal.view(font_size, window, cx, terminal_of))
                .into_any_element(),
            None => note("The terminal is not running.").into_any_element(),
        }
    }

    fn problem_list(&mut self, cx: &mut Cx) -> AnyElement {
        let count = self.problems().len();
        if count == 0 {
            let none = "No problems. Brackets are checked as you type; saving a Rust, Python, \
                        JavaScript or Go file runs its compiler.";
            return note(none).into_any_element();
        }
        let rows = cx.processor(|this, range: Range<usize>, _, cx| {
            let root = this.folder();
            let problems = this.problems();
            let mut rows = Vec::with_capacity(range.len());
            for index in range {
                let Some((path, problem)) = problems.get(index).cloned() else {
                    break;
                };
                let (glyph, ink) = if problem.severity == Severity::Error {
                    (icon::X_CIRCLE, ERROR)
                } else {
                    (icon::WARNING, WARNING)
                };
                let file = path.as_deref().map_or_else(String::new, |path| {
                    let shown = root
                        .as_deref()
                        .and_then(|root| path.strip_prefix(root).ok())
                        .unwrap_or(path);
                    shown.display().to_string()
                });
                let label = format!(
                    "{}    {file}:{}:{}",
                    problem.message,
                    problem.line + 1,
                    problem.column + 1
                );
                let open = cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let ctx = this.ctx.clone();
                    this.open_problem(&ctx, path.as_deref(), &problem);
                    cx.notify();
                });
                let row = marked_row(("problem", index), glyph, ui::hsla(ink), label);
                rows.push(row.on_click(open).into_any_element());
            }
            rows
        });
        uniform_list("problems", count, rows)
            .flex_1()
            .into_any_element()
    }

    /// The TODO and FIXME notes of the folder, each leading to its line.
    fn todo_list(&mut self, cx: &mut Cx) -> AnyElement {
        if self.todos.is_empty() {
            let none = if self.folder().is_none() {
                "Open a folder to list the TODO and FIXME notes of its files."
            } else if self.todos_incoming.is_some() {
                "Looking for TODO and FIXME notes…"
            } else {
                "No TODO nor FIXME note in this folder."
            };
            return note(none).into_any_element();
        }
        let rows = cx.processor(|this, range: Range<usize>, _, cx| {
            let root = this.folder();
            let dim = pal().text_dim;
            let hits = this.todos.get(range.clone()).unwrap_or_default().to_vec();
            hits.into_iter()
                .zip(range)
                .map(|(hit, index)| {
                    let shown = root
                        .as_deref()
                        .and_then(|root| hit.path.strip_prefix(root).ok())
                        .unwrap_or(&hit.path);
                    let label = format!("{}    {}:{}", hit.preview, shown.display(), hit.at.line + 1);
                    let open = cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let ctx = this.ctx.clone();
                        this.open_hit(&ctx, &hit);
                        cx.notify();
                    });
                    marked_row(("todo", index), icon::CHECK_SQUARE, dim, label)
                        .on_click(open)
                        .into_any_element()
                })
                .collect()
        });
        uniform_list("todos", self.todos.len(), rows)
            .flex_1()
            .into_any_element()
    }

    /// The answer to the last request of a `.http` file, beside the ones sent before.
    fn response_view(&mut self, cx: &mut Cx) -> AnyElement {
        let shown = if self.requesting.is_some() {
            "Waiting for the answer…"
        } else if self.response.is_empty() {
            "In a .http file, write a request (GET https://…) and press F5 on it."
        } else {
            &self.response
        };
        let answer = self.bottom_view.output("response", shown, false, cx);
        let mut row = div().flex().flex_1().min_h_0();
        // The requests sent before: a click shows again what one answered.
        if self.responses.len() > 1 {
            let sent = self.responses.iter().enumerate().map(|(index, (sent, _))| {
                let mut title: String = sent.chars().take(44).collect();
                if title.len() < sent.len() {
                    title.push('…');
                }
                let tip = SharedString::from(sent.clone());
                ui::list_row(("sent", index), index == self.response_at)
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some((_, answered)) = this.responses.get(index) {
                            this.response.clone_from(answered);
                            this.response_at = index;
                        }
                        cx.notify();
                    }))
                    .child(title)
            });
            row = row.child(
                div()
                    .id("responses")
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(300.0))
                    .overflow_y_scroll()
                    .border_r_1()
                    .border_color(pal().border)
                    .children(sent),
            );
        }
        row.child(answer).into_any_element()
    }

    /// A WebSocket held open: a message to send, and what was said both ways.
    fn socket_view(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let id = Id::new("socket-typed");
        let field = self.fields.bind(
            id,
            &mut self.socket_typed,
            window,
            cx,
            |state| state.placeholder("A message to send"),
            |app| &mut app.fields,
        );
        // Nothing is sent before the server has answered the call.
        let open = self.socket.as_ref().is_some_and(|socket| socket.is_open());
        if self.fields.news(id).entered && open {
            self.send_on_socket();
        }
        let send = ui::primary_button("socket-send", "Send")
            .when(!open, |button| button.opacity(0.5).cursor_default())
            .when(open, |button| {
                button.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.send_on_socket();
                    cx.notify();
                }))
            });
        let close = ui::button("socket-close", "Close").on_click(cx.listener(
            |this, _: &ClickEvent, _, cx| {
                // What it answers to that is heard at the next turn, and ends it.
                if let Some(socket) = &mut this.socket {
                    socket.close();
                }
                cx.notify();
            },
        ));
        let said = self.bottom_view.output("socket-said", &self.socket_said, true, cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2p5()
                    .child(div().flex_1().child(ui::input(&field)))
                    .child(send)
                    .child(close),
            )
            .child(said)
            .into_any_element()
    }

    fn send_on_socket(&mut self) {
        let Some(socket) = &mut self.socket else {
            return;
        };
        let message = std::mem::take(&mut self.socket_typed);
        let line = match socket.send(&message) {
            Ok(()) => format!("→ {message}\n"),
            Err(why) => format!("not sent: {why}\n"),
        };
        self.socket_said.push_str(&line);
    }

    /// The debugger: the calls, the variables of the one chosen, what the program printed.
    fn debug_panel(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let state = match (&self.debug, self.debug_stopped) {
            (None, _) => {
                "No program is being debugged. Ctrl+F5 debugs the file in front; click a \
                 line number to stop there."
            }
            (Some(_), true) => "Stopped.",
            (Some(_), false) => "Running…",
        };

        let (stack, calls) = column("CALL STACK", "debug-stack");
        let calls = calls.children(self.frames.iter().enumerate().map(|(index, frame)| {
            let file = frame.path.as_deref().map(file_name).unwrap_or_default();
            let label = format!("{}    {file}:{}", frame.name, frame.line + 1);
            let frame = frame.clone();
            ui::list_row(("frame", index), false)
                .pl(px(10.0))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.inspect_frame(frame.clone());
                    cx.notify();
                }))
                .child(label)
        }));

        let id = Id::new("watch-typed");
        let field = self.fields.bind(
            id,
            &mut self.watch_typed,
            window,
            cx,
            |state| state.placeholder("An expression, then Enter"),
            |app| &mut app.fields,
        );
        let expression = self.watch_typed.trim().to_owned();
        if self.fields.news(id).entered && !expression.is_empty() {
            self.watch_typed.clear();
            self.add_watch(expression);
        }
        let watches = self.watches.iter().enumerate().map(|(index, (expression, worth))| {
            let worth = if worth.is_empty() { "…" } else { worth };
            ui::list_row(("watch", index), false)
                .pl(px(10.0))
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("Click to stop watching it")
                        .build(window, cx)
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if index < this.watches.len() {
                        this.watches.remove(index);
                    }
                    cx.notify();
                }))
                .child(format!("{expression} = {worth}"))
        });
        let (middle, variables) = column("WATCH", "debug-variables");
        let variables = variables
            .child(div().px_2p5().pb_1().child(ui::input(&field)))
            .children(watches)
            .child(ui::heading("VARIABLES").px_2p5().pt_2().pb_1())
            .children(self.variable_rows(cx));

        // The output scrolls by itself: no list around it.
        let (right, _) = column("OUTPUT", "debug-output-column");
        let printed = self.bottom_view.output("debug-output", &self.debug_output, true, cx);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(div().px_2p5().pb_1().text_xs().text_color(p.text_dim).child(state))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(stack.child(calls))
                    .child(middle.child(variables))
                    .child(right.child(printed)),
            )
            .into_any_element()
    }

    /// The variables of the call looked at, each with its parts under it once opened,
    /// a level further in. A click opens or closes one; a right click gives it a value.
    fn variable_rows(&self, cx: &mut Cx) -> Vec<Stateful<Div>> {
        let mut rows = Vec::new();
        let mut stack: Vec<(usize, Option<u64>, &codeeditor_lsp::dap::Variable)> =
            self.variables.iter().rev().map(|found| (0, None, found)).collect();
        while let Some((depth, inside, found)) = stack.pop() {
            let opened = self
                .parts
                .get(&found.reference)
                .filter(|_| found.reference != 0);
            let arrow = match (found.reference, opened) {
                (0, _) => "   ",
                (_, Some(_)) => "▾ ",
                (_, None) => "▸ ",
            };
            let reference = found.reference;
            let (name, value) = (found.name.clone(), found.value.clone());
            let tip = SharedString::from(format!("{value}\nRight click to give it another value"));
            let row = ui::list_row(("variable", rows.len()), false)
                .pl(px(10.0 + depth as f32 * 14.0))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if reference != 0 {
                        this.toggle_part(reference);
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        this.prompt = Some(Prompt {
                            kind: PromptKind::Value(inside, name.clone()),
                            name: value.clone(),
                            focus: true,
                        });
                        cx.notify();
                    }),
                )
                .child(format!("{arrow}{} = {}", found.name, found.value));
            rows.push(row);
            let parts = opened.into_iter().flatten().rev();
            stack.extend(parts.map(|part| (depth + 1, Some(reference), part)));
        }
        rows
    }

    /// Open a variable to show its parts, or close it: its parts are then forgotten.
    fn toggle_part(&mut self, reference: u64) {
        if self.parts.remove(&reference).is_none()
            && let Some(session) = &mut self.debug
        {
            session.expand(reference);
        }
    }

    /// Watch `expression` from now on: stopped, it is worked out at once; running, at the
    /// next stop.
    fn add_watch(&mut self, expression: String) {
        if let (Some(session), true) = (&mut self.debug, self.debug_stopped) {
            session.watch(std::slice::from_ref(&expression));
        }
        self.watches.push((expression, String::new()));
    }

    /// A call of the stack is looked at: its line shows, its variables are asked for.
    fn inspect_frame(&mut self, frame: codeeditor_lsp::dap::Frame) {
        if let Some(session) = &mut self.debug {
            session.inspect(frame.id);
        }
        if let Some(path) = frame.path {
            self.open_at_line(&path, frame.line);
            self.debug_at = Some((path, frame.line));
        }
    }

    /// Open `path` with the caret at the start of `line` (from 0).
    fn open_at_line(&mut self, path: &std::path::Path, line: usize) {
        let ctx = self.ctx.clone();
        if self.open_file(&ctx, path)
            && let Some(tab) = self.tabs.get_mut(self.active)
        {
            let start = codeeditor_core::line_start(&tab.text, line + 1);
            tab.select(&ctx, start..start);
        }
    }

    /// The tests: those of the project that failed in the last run made here, those of the
    /// file in front (a click runs one), every test of the project, and what the run printed.
    fn tests_list(&mut self, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let running = self.test_run.is_some();
        let failed = self.test_results.iter().filter(|(_, passed)| !passed).count();
        let passed = self.test_results.len() - failed;
        let run_all = ui::button("tests-run-all", SharedString::default())
            .child(ui::with_icon(icon::PLAY, "Run all"))
            .tooltip(|window, cx| {
                let tip = "Run the tests of the project here and show what passed (Ctrl+Alt+T)";
                gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
            })
            .when(running, |button| button.opacity(0.5).cursor_default())
            .when(!running, |button| {
                button.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    let ctx = this.ctx.clone();
                    this.start_tests(&ctx, false);
                    cx.notify();
                }))
            });
        let summary = if running {
            Some(ui::dim("Running…"))
        } else if self.test_results.is_empty() {
            None
        } else {
            let ink = ui::hsla(if failed > 0 { FAILED } else { PASSED });
            Some(div().text_color(ink).child(format!("{passed} passed, {failed} failed")))
        };

        // What the last run said of a test: the last word, when it ran more than once.
        let verdict = |name: &str| {
            let said = self.test_results.iter().rev().find(|(ran, _)| ran == name);
            said.map(|(_, passed)| *passed)
        };
        let mut list = div()
            .id("tests-list")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll();
        // Wherever they are in the project, the failed ones come first.
        let failures = self.test_results.iter().filter(|(_, passed)| !passed);
        for (index, (name, _)) in failures.enumerate() {
            let ink = ui::hsla(FAILED);
            list = list.child(marked_row(("failed", index), icon::X_CIRCLE, ink, name.clone()).text_color(ink));
        }
        for (index, (line, name)) in self.tests.1.iter().enumerate() {
            let (glyph, ink) = match verdict(name) {
                Some(true) => (icon::CHECK_CIRCLE, ui::hsla(PASSED)),
                Some(false) => (icon::X_CIRCLE, ui::hsla(FAILED)),
                None => (icon::PLAY, p.text_dim),
            };
            let name = name.clone();
            let label = format!("{name}    line {}", line + 1);
            let row = marked_row(("test", index), glyph, ink, label)
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("Run this test and show whether it passes")
                        .build(window, cx)
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let ctx = this.ctx.clone();
                    this.start_test(&ctx, &name);
                    cx.notify();
                }));
            list = list.child(row);
        }
        if self.tests.1.is_empty() && self.test_results.is_empty() {
            list = list.child(note("No test found in this file (Rust, Python, Go, JavaScript, TypeScript)."));
        }
        // Every test of the project, file by file: a click goes to it.
        let count: usize = self.project_tests.iter().map(|file| file.1.len()).sum();
        let title = match (self.test_scan.is_some(), count) {
            (true, _) => "PROJECT: looking…".to_owned(),
            (false, 0) => "PROJECT".to_owned(),
            (false, count) => format!("PROJECT: {count} tests"),
        };
        let find_all = div()
            .id("tests-find-all")
            .px_1p5()
            .rounded(px(4.0))
            .text_xs()
            .cursor_pointer()
            .hover(move |style| style.bg(p.hover))
            .tooltip(|window, cx| {
                gpui_kit::component::tooltip::Tooltip::new("Look for the tests of every file of the folder")
                    .build(window, cx)
            })
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let ctx = this.ctx.clone();
                this.scan_tests(&ctx);
                cx.notify();
            }))
            .child("Find all");
        list = list.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2p5()
                .pt_2()
                .child(ui::heading(title))
                .child(find_all),
        );
        let mut index = 0_usize;
        for (file, tests) in &self.project_tests {
            list = list.child(
                ui::list_row(("test-file", index), false)
                    .pl(px(10.0))
                    .text_color(p.text_dim)
                    .child(file.clone()),
            );
            for (line, name) in tests {
                index += 1;
                // Told by the last run made here, when it ran this one.
                let said = verdict(name).map(|passed| match passed {
                    true => (icon::CHECK_CIRCLE, ui::hsla(PASSED)),
                    false => (icon::X_CIRCLE, ui::hsla(FAILED)),
                });
                let (file, line) = (file.clone(), *line);
                let row = ui::list_row(("project-test", index), false)
                    .pl(px(24.0))
                    .child(match said {
                        Some((glyph, ink)) => ui::icon(glyph).w(px(16.0)).text_color(ink),
                        None => div().w(px(16.0)),
                    })
                    .child(name.clone())
                    .tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("Go to this test").build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(root) = this.folder() {
                            this.open_at_line(&root.join(&file), line);
                        }
                        cx.notify();
                    }));
                list = list.child(row);
            }
            index += 1;
        }
        let printed = self.bottom_view.output("tests-output", &self.test_output, true, cx);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2p5()
                    .child(run_all)
                    .children(summary),
            )
            .child(div().flex().flex_1().min_h_0().child(list).child(printed))
            .into_any_element()
    }
}

