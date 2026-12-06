//! The assistant at the right of the window, the changes of the agents, and the page
//! shown inside the window.

use std::sync::mpsc::{Receiver, TryRecvError};

use codeeditor_core::markdown::{self, Block, Placed};
use codeeditor_core::syntax::{self, Language};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::view::Cx;
use super::{GodApp, file_name, rows_between, whole_address};
use crate::agents::{Agent, Before};
use crate::assistant::{Message, Provider, ToolResult, Turn};
use crate::icon;
use crate::lite::Id;
use crate::ui::{self, Pal, pal};

const LINK: Hsla = Hsla {
    h: 0.583,
    s: 0.76,
    l: 0.61,
    a: 1.0,
};
/// Sizes of the six heading levels, at 100 % zoom.
const HEADINGS: [f32; 6] = [28.0, 23.0, 19.0, 16.5, 15.0, 14.0];
const BODY: f32 = 14.5;
/// Width of one level of list nesting, and of the column of bullets.
const NEST: f32 = 20.0;
/// The page panel: its width at first, and the narrowest and widest it is dragged to.
const WEB_WIDTH: f32 = 560.0;
const WEB_WIDTHS: std::ops::RangeInclusive<f32> = 240.0..=1600.0;
const PROMPT: &str = "assistant-field";
const ADDRESS: &str = "web-address";

/// What the chat and the page keep from one frame to the next.
pub(super) struct Assist {
    /// The talk, scrolled to its end each time it grows.
    said: ScrollHandle,
    said_shape: [usize; 6],
    /// A menu of the chat is open: the page, a window of its own, would hide it.
    menu_open: bool,
    web_width: f32,
    /// The left edge of the page panel is being dragged.
    resizing: bool,
    /// The page panel was laid out this frame.
    web_drawn: bool,
    /// A dialog or a menu is drawn where the page may be.
    covered: bool,
}

impl Default for Assist {
    fn default() -> Self {
        Self {
            said: ScrollHandle::new(),
            said_shape: [0; 6],
            menu_open: false,
            web_width: WEB_WIDTH,
            resizing: false,
            web_drawn: false,
            covered: false,
        }
    }
}

/// What is done with the change the model proposes.
#[derive(Clone, Copy)]
enum Verdict {
    Review,
    Apply,
    Discard,
}

/// What is done with a file an agent changed; `None` for all of them.
#[derive(Clone, Copy)]
enum Settle {
    Diff(usize),
    Keep(Option<usize>),
    Undo(Option<usize>),
}

impl GodApp {
    /// The talk with the assistant: who answers, what was said, the question to write.
    pub(super) fn assistant_panel(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        let ctx = self.ctx.clone();
        if !self.mcp_started {
            self.start_mcp(&ctx);
        }
        self.poll_mcp(&ctx);
        self.take_answer();
        self.take_agent_changes(&ctx);
        self.take_models();
        if !self.chat.listed && self.chat.agent.is_none() {
            self.list_models(&ctx);
        }
        let p = pal();
        let z = self.zoom;
        // Nothing more is asked while an answer, a say of the user or a tool is awaited.
        let busy = !self.chat.wanted.is_empty() || !self.chat.running.is_empty();
        let asking = self.chat.asking.is_some() || busy;

        let prompt = Id::new(PROMPT);
        let field = self.fields.bind_area(
            prompt,
            &mut self.chat.typed,
            window,
            cx,
            |state| state.auto_grow(2, 8).placeholder("Ask about this file…"),
            |app| &mut app.fields,
        );
        if std::mem::take(&mut self.chat.focus) {
            self.fields.focus(prompt, window, cx);
        }
        if self.fields.news(prompt).entered && !asking {
            self.ask_assistant(&ctx, false);
        }

        let shape = [
            self.chat.messages.len(),
            usize::from(self.chat.asking.is_some()),
            self.chat.wanted.len(),
            self.chat.running.len(),
            usize::from(self.chat.error.is_some()),
            usize::from(self.chat.proposal.is_some()),
        ];
        if shape != std::mem::replace(&mut self.assist.said_shape, shape) {
            self.assist.said.scroll_to_bottom();
        }

        let talk = div()
            .id("assistant-said")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px_3()
            .gap(px(10.0))
            .overflow_y_scroll()
            .track_scroll(&self.assist.said)
            .children(self.talk(asking, z, cx));

        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap_1p5()
            .text_size(px(13.0 * z))
            .child(self.chat_header(cx))
            .child(self.chat_source(cx))
            .when(!self.mcp_tools.is_empty(), |panel| {
                panel.child(self.tools_on_offer(z))
            })
            .child(talk)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .px_3()
                    .gap_1()
                    .children(self.changes_view(z, cx))
                    .child(self.file_chip(z, cx))
                    .child(ui::textarea(&field).w_full())
                    .child(self.chat_footer(asking, z, cx)),
            )
            .text_color(p.text)
            .into_any_element()
    }

    /// The answer awaited, once it came.
    fn take_answer(&mut self) {
        match self.chat.asking.as_ref().map(Receiver::try_recv) {
            // Tools are asked for: nothing runs before the user says so.
            Some(Ok(Ok(Turn::Asked { said, calls }))) => {
                self.chat.asking = None;
                if !said.trim().is_empty() {
                    self.chat.laid.push(markdown::blocks(&said));
                    let (from_user, text) = (false, said.clone());
                    self.chat.messages.push(Message { from_user, text });
                }
                self.chat.wanted.clone_from(&calls);
                self.chat.turns.push(Turn::Asked { said, calls });
            }
            Some(Ok(Ok(Turn::User(_) | Turn::Results(_)))) => self.chat.asking = None,
            Some(Ok(Ok(Turn::Said(text)))) => {
                self.chat.asking = None;
                // A change that was asked for is kept apart, to be looked at first: what
                // shows in the talk is what the model said of it.
                let target = self.chat.editing.take();
                let tab = target.and_then(|id| self.tabs.iter().find(|tab| tab.id == id));
                let change = tab.zip(crate::assistant::proposed(&text));
                let text = match change {
                    Some((tab, (said, new))) => {
                        self.chat.proposal = Some((tab.id, tab.name.clone(), new));
                        match said.is_empty() {
                            true => "A change is proposed.".to_owned(),
                            false => said,
                        }
                    }
                    None => text,
                };
                self.chat.laid.push(markdown::blocks(&text));
                self.chat.turns.push(Turn::Said(text.clone()));
                let from_user = false;
                self.chat.messages.push(Message { from_user, text });
            }
            Some(Ok(Err(err))) => (self.chat.asking, self.chat.error) = (None, Some(err)),
            Some(Err(TryRecvError::Disconnected)) => self.chat.asking = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    /// The models of the provider, once it said which it has.
    fn take_models(&mut self) {
        match self.chat.listing.as_ref().map(Receiver::try_recv) {
            Some(Ok(Ok(models))) => {
                self.chat.listing = None;
                // The model of the last time when it is still there, else the first.
                if !models.contains(&self.chat.model) {
                    self.chat.model = models.first().cloned().unwrap_or_default();
                }
                self.chat.models = models;
            }
            // The models of a provider not in use are no news.
            Some(Ok(Err(_))) if self.chat.agent.is_some() => self.chat.listing = None,
            Some(Ok(Err(err))) => (self.chat.listing, self.chat.error) = (None, Some(err)),
            Some(Err(TryRecvError::Disconnected)) => self.chat.listing = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    /// Who answers: the name of the agent or of the provider.
    fn chat_source(&self, cx: &mut Cx) -> Div {
        let source = self
            .chat
            .agent
            .map_or(self.chat.provider.name(), Agent::name);
        let this = cx.entity().downgrade();
        let menu_open = move |this: WeakEntity<GodApp>| {
            move |open: &bool, _: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |app, cx| {
                    app.assist.menu_open = *open;
                    cx.notify();
                });
            }
        };
        let (provider, agent) = (self.chat.provider, self.chat.agent);
        let chosen = this.clone();
        let sources = Button::new("assistant-provider")
            .label(source)
            .outline()
            .small()
            .w(px(130.0))
            .dropdown_menu(move |menu, _, _| sources_menu(menu, provider, agent, &chosen))
            .on_open_change(menu_open(this.clone()));
        let row = div().flex().items_center().gap_2().px_3().child(sources);
        if agent.is_some() {
            let tip = "It changes the files of the open project itself; each change can then \
                       be looked at, kept or undone";
            let edits = Checkbox::new("agent-edits")
                .label("Can edit the project")
                .checked(self.chat.agent_edits)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    this.chat.agent_edits = *checked;
                    cx.notify();
                }));
            return row.child(
                div()
                    .id("agent-edits-tip")
                    .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
                    .child(edits),
            );
        }
        let chosen = match self.chat.model.is_empty() {
            true => "No model".to_owned(),
            false => self.chat.model.clone(),
        };
        let (models, current) = (self.chat.models.clone(), self.chat.model.clone());
        let pick = this.clone();
        let model = Button::new("assistant-model")
            .label(chosen)
            .outline()
            .small()
            .w_full()
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.max_h(px(320.0)).scrollable(true);
                for model in &models {
                    let pick = pick.clone();
                    let named = model.clone();
                    let item = PopupMenuItem::new(model.clone())
                        .checked(*model == current)
                        .on_click(move |_, _, cx| {
                            let named = named.clone();
                            let _ = pick.update(cx, |app, cx| {
                                app.chat.model = named;
                                cx.notify();
                            });
                        });
                    menu = menu.item(item);
                }
                menu
            })
            .on_open_change(menu_open(this));
        row.child(div().flex_1().min_w_0().child(model))
    }

    /// The title of the chat, with a new talk and closing.
    fn chat_header(&self, cx: &mut Cx) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .pl_3()
            .pr_1p5()
            .child(ui::with_icon(icon::SPARKLE, "Assistant").font_weight(FontWeight::SEMIBOLD))
            .when(self.chat.listing.is_some(), |row| {
                row.child(Spinner::new().xsmall())
            })
            .child(div().flex_1())
            .child(
                ui::icon_button("new-chat", icon::PLUS, "New chat").on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.new_chat();
                        cx.notify();
                    },
                )),
            )
            .child(
                ui::icon_button("close-chat", icon::X, "Close (Ctrl+Shift+I)").on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.chat.open = false;
                        cx.notify();
                    }),
                ),
            )
    }

    /// The number of tools the servers lend, with their names under the pointer.
    fn tools_on_offer(&self, z: f32) -> Stateful<Div> {
        let names: Vec<&str> = self.mcp_tools.iter().map(|tool| &*tool.0).collect();
        let count = format!("{} tools on offer", names.len());
        let names = SharedString::from(names.join("\n"));
        div()
            .id("mcp-tools")
            .px_3()
            .text_size(px(11.0 * z))
            .text_color(pal().text_dim)
            .tooltip(move |window, cx| Tooltip::new(names.clone()).build(window, cx))
            .child(count)
    }

    /// A talk begun again: the agent forgets its session too.
    fn new_chat(&mut self) {
        let chat = &mut self.chat;
        chat.messages.clear();
        chat.turns.clear();
        chat.wanted.clear();
        chat.running.clear();
        chat.results.clear();
        chat.laid.clear();
        chat.error = None;
        *chat
            .agent_session
            .lock()
            .unwrap_or_else(|err| err.into_inner()) = None;
    }

    /// Answer with `provider`, or with the coding `agent` of the computer.
    fn choose_source(&mut self, provider: Provider, agent: Option<Agent>) {
        if agent != self.chat.agent {
            // Another agent does not know the talk of the first.
            self.chat.agent = agent;
            // Back to a provider, its models are asked for again.
            self.chat.listed = false;
            *self
                .chat
                .agent_session
                .lock()
                .unwrap_or_else(|err| err.into_inner()) = None;
            self.chat.error = None;
        }
        if provider != self.chat.provider {
            // Its models are others: they are asked for again.
            self.chat.provider = provider;
            (self.chat.models, self.chat.listed) = (Vec::new(), false);
            self.chat.model.clear();
            self.chat.error = None;
        }
    }

    /// What was said, and what is awaited.
    fn talk(&self, asking: bool, z: f32, cx: &mut Cx) -> Vec<AnyElement> {
        let p = pal();
        let mut said = Vec::new();
        if self.chat.messages.is_empty() {
            let hint = "Ask about the file in front: its text, and what is selected in it, go \
                        with each question.";
            said.push(ui::dim(hint).into_any_element());
            let ideas = [
                "Explain this code",
                "Find bugs in it",
                "Write tests for it",
                "How can it be simpler?",
            ];
            for (index, idea) in ideas.into_iter().enumerate() {
                let button = ui::button(("idea", index), "")
                    .w_full()
                    .h(px(28.0))
                    .justify_start()
                    .child(ui::with_icon(icon::SPARKLE, idea));
                let button = enabled(button, !asking).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        this.chat.typed = idea.to_owned();
                        let ctx = this.ctx.clone();
                        this.ask_assistant(&ctx, false);
                        cx.notify();
                    },
                ));
                said.push(button.into_any_element());
            }
        }
        let source = self
            .chat
            .agent
            .map_or(self.chat.provider.name(), Agent::name);
        let messages = self.chat.messages.iter().zip(&self.chat.laid);
        for (index, (message, laid)) in messages.enumerate() {
            if message.from_user {
                // Questions at the right, in a bubble; answers across the panel.
                let bubble = div()
                    .max_w(relative(0.85))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(10.0))
                    .bg(p.selected)
                    .child(message.text.clone());
                said.push(div().flex().justify_end().child(bubble).into_any_element());
                continue;
            }
            let text = message.text.clone();
            let copy = copy_button(("copy-answer", index), text, z, cx);
            let who = div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(11.0 * z))
                .child(
                    ui::with_icon(icon::SPARKLE, source)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.accent_text),
                )
                .child(copy);
            // Laid out as the page of a Markdown file is: its code in blocks.
            let answer = div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(who)
                .child(page(laid, index, z, cx));
            said.push(answer.into_any_element());
        }
        // The answer awaited, where it will show.
        if self.chat.asking.is_some() {
            let thinking = format!("{source} is thinking…");
            let row = div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(10.5 * z))
                .text_color(p.text_dim)
                .child(Spinner::new().xsmall())
                .child(thinking);
            said.push(row.into_any_element());
        }
        if let Some(error) = &self.chat.error {
            let error = div().text_color(p.error).child(error.clone());
            said.push(error.into_any_element());
        }
        if !self.chat.wanted.is_empty() {
            let mut asked = div().flex().flex_col().gap_1().child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("The model asks to run:"),
            );
            for call in &self.chat.wanted {
                let line = format!("{}  {}", call.tool, call.arguments);
                asked = asked.child(
                    div()
                        .font_family(ui::code_font(cx))
                        .text_size(px(12.0 * z))
                        .child(line),
                );
            }
            let answers = [("Allow", true), ("Refuse", false)].map(|(label, allowed)| {
                ui::button(label, label).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        this.answer_tools(allowed);
                        cx.notify();
                    },
                ))
            });
            asked = asked.child(div().flex().gap_2().children(answers));
            said.push(asked.into_any_element());
        }
        if !self.chat.running.is_empty() {
            // Each with the server that runs it.
            let running: Vec<String> = self
                .chat
                .running
                .iter()
                .map(|(index, _, call)| {
                    let server = self.mcp.get(*index).map_or("", |server| server.name());
                    format!("{} ({server})", call.tool)
                })
                .collect();
            let row = div()
                .flex()
                .items_center()
                .gap_2()
                .child(Spinner::new().xsmall())
                .child(format!("Running {}", running.join(", ")));
            said.push(row.into_any_element());
        }
        // Nothing of a change proposed is in the file until it is applied.
        if let Some((_, name, _)) = &self.chat.proposal {
            let verdicts = [
                ("Review", Verdict::Review),
                ("Apply", Verdict::Apply),
                ("Discard", Verdict::Discard),
            ]
            .map(|(label, verdict)| {
                ui::button(label, label).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        this.settle_proposal(verdict);
                        cx.notify();
                    },
                ))
            });
            let row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("Change proposed for {name}")),
                )
                .children(verdicts);
            said.push(row.into_any_element());
        }
        said
    }

    /// Run the tools the model asked for (`allowed`), or tell it they were refused.
    fn answer_tools(&mut self, allowed: bool) {
        let calls = std::mem::take(&mut self.chat.wanted);
        self.chat.order = calls.iter().map(|call| call.id.clone()).collect();
        for call in calls {
            let known = self.mcp_tools.iter().find(|(name, ..)| *name == call.tool);
            let known = known.map(|(_, index, tool)| (*index, tool.name.clone()));
            let refused = match (allowed, known) {
                (true, Some((index, tool))) => {
                    let id = self.mcp[index].call(&tool, call.arguments.clone());
                    self.chat.running.push((index, id, call));
                    continue;
                }
                (true, None) => "There is no such tool",
                (false, _) => "The user refused to have this tool run",
            };
            self.chat.results.push(ToolResult {
                id: call.id,
                tool: call.tool,
                text: refused.to_owned(),
                failed: true,
            });
        }
    }

    /// Look at the change the model proposes, make it, or leave it.
    fn settle_proposal(&mut self, verdict: Verdict) {
        let Some((id, name, new)) = self.chat.proposal.clone() else {
            return;
        };
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id);
        match (verdict, tab) {
            (Verdict::Review, Some(tab)) => {
                let title = format!("{name}: now  |  proposed");
                self.diff = Some((title, rows_between(&tab.text, &new)));
            }
            (Verdict::Apply, Some(tab)) => {
                tab.text = new;
                tab.touched();
                self.chat.proposal = None;
                self.toasts
                    .success(format!("{name} changed: Ctrl+Z takes it back"));
            }
            (Verdict::Discard, _) => self.chat.proposal = None,
            _ => {
                self.chat.proposal = None;
                self.toasts
                    .error(format!("{name} was closed: nothing was changed"));
            }
        }
    }

    /// The file sent with the question: a click leaves it out, or takes it back.
    fn file_chip(&self, z: f32, cx: &mut Cx) -> AnyElement {
        let p = pal();
        let small = |text: String| {
            div()
                .text_size(px(12.0 * z))
                .text_color(p.text_dim)
                .child(text)
                .into_any_element()
        };
        let Some(tab) = self.tabs.get(self.active) else {
            return small("No file open".to_owned());
        };
        if tab.media.is_some() {
            return small(format!("{} is not text: nothing of it is sent", tab.name));
        }
        let (start, end) = (tab.selection.start, tab.selection.end);
        let label = if start == end {
            tab.name.clone()
        } else {
            let first = codeeditor_core::line_col(&tab.text, start.min(end)).0;
            let last = codeeditor_core::line_col(&tab.text, start.max(end)).0;
            format!("{}  ·  lines {first}-{last}", tab.name)
        };
        let on = !self.chat.without_file;
        let tip = match on {
            true => "Sent with each question. Click to leave it out.",
            false => "Left out. Click to send it with the questions.",
        };
        div()
            .flex()
            .child(
                div()
                    .id("file-chip")
                    .flex()
                    .items_center()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .px_2()
                    .py_0p5()
                    .rounded(px(6.0))
                    .text_size(px(12.0 * z))
                    .cursor_pointer()
                    .text_color(if on { p.text } else { p.text_dim })
                    .when(on, |chip| chip.bg(p.selected))
                    .hover(move |style| style.bg(if on { p.selected } else { p.hover }))
                    .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.chat.without_file = on;
                        cx.notify();
                    }))
                    .child(ui::with_icon(icon::FILE_CODE, label)),
            )
            .into_any_element()
    }

    /// Under the field: how to send, the change to a file, and sending.
    fn chat_footer(&self, asking: bool, z: f32, cx: &mut Cx) -> Div {
        let p = pal();
        let send =
            ui::primary_button("send", "").child(ui::with_icon(icon::PAPER_PLANE_RIGHT, "Send"));
        let send = enabled(send, !asking).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            let ctx = this.ctx.clone();
            this.ask_assistant(&ctx, false);
            cx.notify();
        }));
        // An agent that edits the project needs no such button: it is asked.
        let edits_itself = self.chat.agent.is_some() && self.chat.agent_edits;
        let tip = "Ask for a change to the file in front: it is shown for you to accept";
        let edit = (!edits_itself).then(|| {
            let edit = ui::button("edit-file", "Edit file")
                .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx));
            enabled(edit, !asking).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let ctx = this.ctx.clone();
                this.ask_assistant(&ctx, true);
                cx.notify();
            }))
        });
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.0 * z))
                    .text_color(p.text_dim)
                    .child("Enter sends · Shift+Enter new line"),
            )
            .children(edit)
            .child(send)
    }

    /// The files the agent changed, each to look at, keep or undo.
    fn changes_view(&self, z: f32, cx: &mut Cx) -> Option<Div> {
        if self.chat.changes.is_empty() {
            return None;
        }
        let p = pal();
        let root = self.folder();
        let settle = |id: ElementId, label: &'static str, settle: Settle, cx: &mut Cx| {
            ui::button(id, label)
                .h(px(20.0))
                .px_1p5()
                .text_size(px(11.0 * z))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.settle_change(settle);
                    cx.notify();
                }))
        };
        let count = self.chat.changes.len();
        let plural = if count == 1 { "" } else { "s" };
        let title = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.0 * z))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{count} file{plural} changed by the agent")),
            )
            .child(settle(
                "keep-all".into(),
                "Keep all",
                Settle::Keep(None),
                cx,
            ))
            .child(settle(
                "undo-all".into(),
                "Undo all",
                Settle::Undo(None),
                cx,
            ));
        let mut rows = div()
            .id("agent-changes")
            .flex()
            .flex_col()
            .gap_0p5()
            .max_h(px(150.0))
            .overflow_y_scroll();
        for (index, change) in self.chat.changes.iter().enumerate() {
            let inside = root
                .as_deref()
                .and_then(|root| change.path.strip_prefix(root).ok());
            let shown = inside.unwrap_or(&change.path).display().to_string();
            let (mark, color, what) = match (&change.before, change.deleted()) {
                (Before::Missing, _) => ("A", p.success, "Made"),
                (_, true) => ("D", p.error, "Deleted"),
                _ => ("M", p.accent_text, "Changed"),
            };
            let full = SharedString::from(change.path.display().to_string());
            let undo = settle(
                ("undo-change", index).into(),
                "Undo",
                Settle::Undo(Some(index)),
                cx,
            )
            .tooltip(|window, cx| Tooltip::new("Put the file back as it was").build(window, cx));
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .id(("change-mark", index))
                            .font_family(ui::code_font(cx))
                            .font_weight(FontWeight::BOLD)
                            .text_color(color)
                            .tooltip(move |window, cx| Tooltip::new(what).build(window, cx))
                            .child(mark),
                    )
                    .child(
                        div()
                            .id(("change-name", index))
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(12.0 * z))
                            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                            .child(shown.replace('\\', "/")),
                    )
                    .child(settle(
                        ("diff-change", index).into(),
                        "Diff",
                        Settle::Diff(index),
                        cx,
                    ))
                    .child(settle(
                        ("keep-change", index).into(),
                        "Keep",
                        Settle::Keep(Some(index)),
                        cx,
                    ))
                    .child(undo),
            );
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .mb_1()
                .rounded(px(8.0))
                .bg(p.bg)
                .child(title)
                .child(rows),
        )
    }

    /// Look at, keep or undo what the agent changed in a file, or in all of them.
    fn settle_change(&mut self, settle: Settle) {
        let undone: Vec<crate::agents::Change> = match settle {
            Settle::Diff(index) => {
                let Some(change) = self.chat.changes.get(index) else {
                    return;
                };
                let before = match &change.before {
                    Before::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                    _ => String::new(),
                };
                let now = std::fs::read(&change.path)
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                    .unwrap_or_default();
                let title = format!("{}: before  |  now", file_name(&change.path));
                self.diff = Some((title, rows_between(&before, &now)));
                return;
            }
            Settle::Keep(Some(index)) if index < self.chat.changes.len() => {
                self.chat.changes.remove(index);
                return;
            }
            Settle::Keep(_) => {
                self.chat.changes.clear();
                return;
            }
            Settle::Undo(None) => std::mem::take(&mut self.chat.changes),
            Settle::Undo(Some(index)) if index < self.chat.changes.len() => {
                vec![self.chat.changes.remove(index)]
            }
            Settle::Undo(Some(_)) => return,
        };
        for change in &undone {
            if let Err(err) = crate::agents::undo(change) {
                self.toasts.error(err);
            }
        }
        let ctx = self.ctx.clone();
        self.reload_from_disk(&ctx);
        self.files_changed(&ctx);
    }

    /// The panel of the page shown inside the window: its address and what can be done
    /// with it. The page itself, a window of its own, is put over the room left below.
    pub(super) fn web_panel(&mut self, window: &mut Window, cx: &mut Cx) -> AnyElement {
        if self.web.is_none() {
            return div().into_any_element();
        }
        self.assist.web_drawn = true;
        let p = pal();
        // The address takes what is left: any page can be typed there, a development
        // server of this computer to begin with.
        let address = Id::new(ADDRESS);
        let field = self.fields.bind(
            address,
            &mut self.web_address,
            window,
            cx,
            |state| state.placeholder("localhost:5173"),
            |app| &mut app.fields,
        );
        if self.fields.news(address).entered {
            self.web_wanted = whole_address(&self.web_address);
        }
        let step = |back: bool| {
            cx.listener(move |this: &mut GodApp, _: &ClickEvent, _, _| {
                if let Some(web) = &this.web {
                    web.step(back);
                }
            })
        };
        let back = step(true);
        let forward = step(false);
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_0p5()
            .px_1p5()
            .py_1()
            .child(div().flex_1().min_w_0().child(ui::input(&field).small()))
            .child(ui::icon_button("web-back", icon::ARROW_LEFT, "Back").on_click(back))
            .child(ui::icon_button("web-forward", icon::ARROW_RIGHT, "Forward").on_click(forward))
            .child(
                ui::icon_button("web-reload", icon::ARROW_CLOCKWISE, "Reload").on_click(
                    cx.listener(|this, _: &ClickEvent, _, _| {
                        if let Some(web) = &this.web {
                            web.reload();
                        }
                    }),
                ),
            )
            .child(
                ui::icon_button("web-browser", icon::ARROW_SQUARE_OUT, "Open in the browser")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        let url = this.web.as_ref().map(|web| web.url()).unwrap_or_default();
                        if let Err(err) = crate::tools::open_in_browser(&url) {
                            this.toasts.error(err);
                            cx.notify();
                        }
                    })),
            )
            .child(
                ui::icon_button(
                    "web-inspect",
                    icon::BUG,
                    "Inspect the page: elements, console, network",
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, _| {
                    if let Some(web) = &this.web {
                        web.inspect();
                    }
                })),
            )
            .child(
                ui::icon_button("web-close", icon::X, "Close the preview").on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.web_open = false;
                        cx.notify();
                    },
                )),
            );
        // The edge of the panel stays ours, to drag it wider or narrower.
        let edge = div()
            .id("web-edge")
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .w(px(4.0))
            .cursor_col_resize()
            .hover(move |style| style.bg(p.accent))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.assist.resizing = true;
                    cx.stop_propagation();
                }),
            );
        let this = cx.entity().downgrade();
        let place = canvas(
            {
                let this = this.clone();
                move |bounds, window, cx| {
                    let scale = window.scale_factor();
                    let _ = this.update(cx, |app, _| app.place_web(Some(bounds), scale));
                    bounds
                }
            },
            move |_, bounds, window, _| page_listeners(this, bounds, window),
        )
        .size_full();
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(self.assist.web_width))
            .h_full()
            .bg(p.bg)
            .border_l_1()
            .border_color(p.border)
            .child(bar)
            .child(div().flex_1().min_h_0().mx_1().child(place))
            .child(edge)
            .into_any_element()
    }

    /// Put the page over `bounds`, or hide it while something is drawn over it.
    fn place_web(&mut self, bounds: Option<Bounds<Pixels>>, scale: f32) {
        let covered = self.assist.covered;
        if let Some(web) = &mut self.web {
            let rect = bounds.filter(|_| !covered).map(crate::lite::Rect::from);
            web.place(rect, scale);
        }
    }

    /// The dialogs and windows of this part that are open, over everything else. Called
    /// after the other parts gave theirs: the page hides under any of them.
    pub(super) fn assist_overlays(
        &mut self,
        window: &mut Window,
        _cx: &mut Cx,
        out: &mut Vec<AnyElement>,
    ) {
        self.open_wanted_page(window);
        self.assist.covered = !out.is_empty() || self.assist.menu_open;
        if !std::mem::take(&mut self.assist.web_drawn) {
            self.assist.resizing = false;
            self.place_web(None, window.scale_factor());
        }
        // A link followed in the page: the address says where it led.
        if let Some(web) = &self.web {
            let now = web.url();
            if now != self.web_shown {
                self.web_address.clone_from(&now);
                self.web_shown = now;
            }
        }
    }

    /// Show the page asked for, in the web view made the first time.
    fn open_wanted_page(&mut self, window: &Window) {
        let Some(url) = self.web_wanted.take() else {
            return;
        };
        self.web_address.clone_from(&url);
        match &mut self.web {
            Some(web) => web.go(&url),
            None => {
                let waking = self.ctx.clone();
                let wake = move || waking.request_repaint();
                match crate::webview::Web::open(window, &url, wake) {
                    Ok(web) => self.web = Some(web),
                    // No web view to show it in: the browser has one.
                    Err(err) => {
                        self.toasts.error(err);
                        let _ = crate::tools::open_in_browser(&url);
                    }
                }
            }
        }
        self.web_open = self.web.is_some();
        self.ctx.request_repaint();
    }
}

/// Listen to the pointer anywhere in the window while the page shows: a press there was
/// not in the page, so the keyboard comes back to the window; and the edge of the panel
/// follows the pointer while it is dragged.
fn page_listeners(this: WeakEntity<GodApp>, page: Bounds<Pixels>, window: &mut Window) {
    let pressed = this.clone();
    window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
            let _ = pressed.update(cx, |app, _| {
                if let Some(web) = &app.web {
                    web.release_keyboard();
                }
            });
        }
    });
    let moved = this.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let _ = moved.update(cx, |app, cx| {
            // A release over the page is not seen here: the button up ends the drag too.
            if event.pressed_button != Some(MouseButton::Left) {
                app.assist.resizing = false;
            }
            if !app.assist.resizing {
                return;
            }
            // The page is inset by 4 points in its panel.
            let width = f32::from(page.right() - event.position.x) + 4.0;
            app.assist.web_width = width.clamp(*WEB_WIDTHS.start(), *WEB_WIDTHS.end());
            cx.notify();
        });
    });
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            let _ = this.update(cx, |app, _| app.assist.resizing = false);
        }
    });
}

/// The menu of who answers: the providers, then the agents of the computer.
fn sources_menu(
    mut menu: PopupMenu,
    provider: Provider,
    agent: Option<Agent>,
    this: &WeakEntity<GodApp>,
) -> PopupMenu {
    let item = |label: String, on: bool, chosen: (Provider, Option<Agent>)| {
        let this = this.clone();
        PopupMenuItem::new(label)
            .checked(on)
            .on_click(move |_, _, cx| {
                let _ = this.update(cx, |app, cx| {
                    app.choose_source(chosen.0, chosen.1);
                    cx.notify();
                });
            })
    };
    for offered in [Provider::Ollama, Provider::Anthropic] {
        let label = match offered.available() {
            true => offered.name().to_owned(),
            false => format!("{} (set ANTHROPIC_API_KEY)", offered.name()),
        };
        let on = agent.is_none() && provider == offered;
        menu = menu.item(item(label, on, (offered, None)));
    }
    menu = menu.separator();
    for offered in Agent::ALL {
        let label = match offered.found() {
            Some(_) => offered.name().to_owned(),
            None => format!("{} (not installed)", offered.name()),
        };
        let on = agent == Some(offered);
        menu = menu.item(item(label, on, (provider, Some(offered))));
    }
    menu
}

/// `button` as it shows when it can be pressed, or dimmed when it cannot.
fn enabled(button: Stateful<Div>, on: bool) -> Stateful<Div> {
    button.when(!on, |button| button.opacity(0.5).cursor_default())
}

/// A small button that copies `text`.
fn copy_button(id: impl Into<ElementId>, text: String, z: f32, cx: &mut Cx) -> Stateful<Div> {
    let p = pal();
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_1()
        .px_1()
        .rounded(px(4.0))
        .text_size(px(11.0 * z))
        .text_color(p.text_dim)
        .cursor_pointer()
        .hover(move |style| style.bg(p.hover).text_color(p.text))
        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        }))
        .child(ui::icon(icon::COPY))
        .child("Copy")
}

/// The blocks of an answer, laid out as a Markdown page made for a narrow place: its code
/// small, in a box of limited height. `answer` tells its boxes from those of the others.
fn page(blocks: &[Placed], answer: usize, z: f32, cx: &mut Cx) -> Div {
    let p = pal();
    let body = BODY * z;
    let mut page = div().flex().flex_col().min_w_0().text_size(px(body));
    for (index, (_, block)) in blocks.iter().enumerate() {
        let gap = body * 0.7;
        let laid = match block {
            Block::Heading { level, text } => {
                let size = HEADINGS[(*level).clamp(1, 6) - 1] * z;
                div()
                    .pt(px(if index > 0 { size * 0.6 } else { 0.0 }))
                    .pb(px(size * 0.35))
                    .text_size(px(size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(*level <= 2, |heading| {
                        heading.border_b_1().border_color(p.border)
                    })
                    .child(spans(text, &p))
            }
            Block::Paragraph(text) => div().pb(px(gap)).child(spans(text, &p)),
            Block::Item {
                depth,
                number,
                done,
                text,
            } => {
                let mark = match (done, number) {
                    (Some(true), _) => ui::icon(icon::CHECK_SQUARE),
                    (Some(false), _) => ui::icon(icon::SQUARE),
                    (None, Some(number)) => div().child(format!("{number}.")),
                    (None, None) => div().child("•"),
                };
                div()
                    .flex()
                    .pb(px(body * 0.3))
                    .pl(px(*depth as f32 * NEST))
                    .child(mark.flex_none().w(px(NEST + 4.0)).text_color(p.text_dim))
                    .child(div().flex_1().min_w_0().child(spans(text, &p)))
            }
            Block::Code { language, text } => {
                let named = if language.is_empty() {
                    "code"
                } else {
                    language
                };
                let id = ("code", answer * 10_000 + index);
                let head = div()
                    .flex()
                    .items_center()
                    .text_size(px(11.0 * z))
                    .text_color(p.text_dim)
                    .child(div().flex_1().child(named.to_owned()))
                    .child(copy_button(
                        ("copy-code", answer * 10_000 + index),
                        text.clone(),
                        z,
                        cx,
                    ));
                // Long code scrolls in its box instead of filling the chat.
                let code = div()
                    .id(id)
                    .max_h(px(220.0))
                    .overflow_scroll()
                    .font_family(ui::code_font(cx))
                    .text_size(px(body * 0.8))
                    .whitespace_nowrap()
                    .child(highlighted(text, Language::fenced(language)));
                div().pb(px(gap)).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p(px(6.0))
                        .rounded(px(6.0))
                        .bg(p.surface)
                        .child(head)
                        .child(code),
                )
            }
            Block::Quote(text) => div().pb(px(gap)).child(
                div()
                    .pl(px(11.0))
                    .border_l_3()
                    .border_color(p.border)
                    .text_color(p.text_dim)
                    .child(spans(text, &p)),
            ),
            Block::Rule => div()
                .pt(px(body * 0.3))
                .pb(px(body * 0.8))
                .child(ui::separator()),
            Block::Table(rows) => {
                let mut table = div().flex().flex_col().pb(px(gap));
                for (row_index, row) in rows.iter().enumerate() {
                    let cells = row.iter().map(|cell| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_1p5()
                            .py_1()
                            .when(row_index == 0, |cell| {
                                cell.font_weight(FontWeight::SEMIBOLD)
                            })
                            .child(spans(cell, &p))
                    });
                    table = table.child(
                        div()
                            .flex()
                            .when(row_index % 2 == 1, |row| row.bg(p.surface))
                            .children(cells),
                    );
                }
                table
            }
        };
        page = page.child(laid);
    }
    page
}

/// A line of Markdown with its styles: bold, italic, code, struck out, links.
fn spans(text: &str, p: &Pal) -> StyledText {
    let mut whole = String::new();
    let mut styles = Vec::new();
    for span in markdown::inline(text) {
        let start = whole.len();
        whole.push_str(&span.text);
        let mut style = HighlightStyle::default();
        if span.bold {
            style.font_weight = Some(FontWeight::BOLD);
        }
        if span.italic {
            style.font_style = Some(FontStyle::Italic);
        }
        if span.code {
            style.background_color = Some(p.surface);
        }
        if span.strike {
            style.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.0),
                color: None,
            });
        }
        if span.link {
            style.color = Some(LINK);
            style.underline = Some(UnderlineStyle {
                thickness: px(1.0),
                color: Some(LINK),
                wavy: false,
            });
        }
        styles.push((start..whole.len(), style));
    }
    StyledText::new(whole).with_highlights(styles)
}

/// `text` coloured as the editor colours `language`.
fn highlighted(text: &str, language: &Language) -> StyledText {
    let mut start = 0;
    let mut styles = Vec::new();
    for span in syntax::highlight(text, language) {
        let color = ui::hsla(crate::theme::token_color(span.token, pal().dark));
        let style = HighlightStyle {
            color: Some(color),
            ..Default::default()
        };
        styles.push((start..span.end, style));
        start = span.end;
    }
    StyledText::new(text.to_owned()).with_highlights(styles)
}
