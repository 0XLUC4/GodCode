//! The terminal panel: a shell on a real pseudo console (ConPTY on Windows, a pty
//! elsewhere), its screen kept by a VT100 emulator and drawn cell by cell.
//!
//! Keys go to the shell as a terminal sends them, so the prompts that are answered with
//! the arrows (installers, `npm create`, …) and full-screen programs work.

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use gpui_kit::*;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::lite::{Color32, Context as LiteContext};
#[cfg(windows)]
use crate::tools;
use crate::ui::{self, Pal, alpha};

/// Lines kept above the screen, to scroll back to.
const SCROLLBACK: usize = 5000;
/// How often the view looks whether the shell printed something, while it shows.
const WAKE: Duration = Duration::from_millis(16);

pub struct Terminal {
    pty: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    incoming: Receiver<Vec<u8>>,
    /// Set by the thread reading the shell each time it printed something.
    fresh: Arc<AtomicBool>,
    screen: vt100::Parser,
    /// Lines scrolled up by the wheel, kept apart from the screen's whole lines.
    wheel: f32,
    /// Give the keyboard to the terminal on the next frame.
    pub focus: bool,
    running: bool,
    /// The keyboard of the view, made the first time it shows.
    handle: Option<FocusHandle>,
    /// Where the screen was last laid out, in the window, and the size of a cell.
    area: Rc<std::cell::Cell<Bounds<Pixels>>>,
    cell: Size<Pixels>,
    selection: Option<Selection>,
    /// The left button is held since it started the selection.
    selecting: bool,
    /// Redraws the view when the shell printed something.
    waker: Option<Task<()>>,
}

fn shell() -> CommandBuilder {
    let mut command = if cfg!(windows) {
        let mut command = CommandBuilder::new("powershell.exe");
        command.arg("-NoLogo");
        command
    } else {
        CommandBuilder::new_default_prog()
    };
    // Programs choose their colours from these: without them some print none at all.
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("TERM_PROGRAM", crate::APP_NAME);
    // CodeEditor started from a Claude Code session would pass its marks on: Claude Code
    // run in this terminal would then take itself for a child and keep no transcript.
    for mark in CLAUDE_SESSION_MARKS {
        command.env_remove(mark);
    }
    command
}

const CLAUDE_SESSION_MARKS: [&str; 11] = [
    "CLAUDECODE",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_CHILD_NOTES_DIR",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
];

fn pty_size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn non_zero(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value).unwrap_or(NonZeroU16::MIN)
}

/// A place on the screen: row, then column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Spot {
    row: u16,
    col: u16,
}

/// Text selected with the mouse: from where the button went down to where it is.
#[derive(Clone, Copy, Debug)]
struct Selection {
    anchor: Spot,
    head: Spot,
}

impl Selection {
    fn ordered(&self) -> (Spot, Spot) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// The columns selected in `row`.
    fn columns(&self, row: u16) -> Option<Range<u16>> {
        let (start, end) = self.ordered();
        if row < start.row || row > end.row {
            return None;
        }
        let from = if row == start.row { start.col } else { 0 };
        let to = if row == end.row { end.col } else { u16::MAX };
        (from < to).then_some(from..to)
    }
}

impl Terminal {
    /// Start a shell in `folder`, with `values` added to its environment.
    pub fn start(
        folder: &Path,
        ctx: &LiteContext,
        values: &[(String, String)],
    ) -> Result<Self, String> {
        let fail = |err: &dyn std::fmt::Display| format!("Cannot start the terminal: {err}");
        let (rows, cols) = (24, 80);
        let pair = native_pty_system()
            .openpty(pty_size(rows, cols))
            .map_err(|err| fail(&err))?;
        let mut command = shell();
        command.cwd(folder);
        // Unbuffered so prints show at once.
        command.env("PYTHONUNBUFFERED", "1");
        command.env("PYTHONUTF8", "1");
        for (name, value) in values {
            command.env(name, value);
        }
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|err| fail(&err))?;
        // The shell holds its end; ours would keep the console open after it ends.
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|err| fail(&err))?;
        let writer = pair.master.take_writer().map_err(|err| fail(&err))?;
        let (sender, incoming) = channel();
        let fresh = Arc::new(AtomicBool::new(false));
        let (ctx, printed) = (ctx.clone(), fresh.clone());
        std::thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            while let Ok(read) = reader.read(&mut buffer) {
                if read == 0 || sender.send(buffer[..read].to_vec()).is_err() {
                    break;
                }
                printed.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            }
            printed.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        });
        Ok(Self {
            pty: pair.master,
            writer,
            child,
            incoming,
            fresh,
            screen: vt100::Parser::new(non_zero(rows), non_zero(cols), SCROLLBACK),
            wheel: 0.0,
            focus: true,
            running: true,
            handle: None,
            area: Rc::default(),
            cell: size(px(8.0), px(18.0)),
            selection: None,
            selecting: false,
            waker: None,
        })
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Wipe the screen and what scrolled off it; the shell redraws its prompt.
    pub fn clear(&mut self) {
        self.screen.process(b"\x1b[2J\x1b[3J\x1b[H");
        self.write(b"\x0c");
    }

    /// Type `line` and Enter, for the shell or the program reading its input.
    pub fn send(&mut self, line: &str) {
        self.write(format!("{line}\r").as_bytes());
    }

    fn write(&mut self, bytes: &[u8]) {
        let written = self
            .writer
            .write_all(bytes)
            .and_then(|()| self.writer.flush());
        if written.is_err() && self.running {
            self.running = false;
            self.screen
                .process(b"\r\n[The shell has ended. Restart the terminal.]\r\n");
        }
        // What is typed is seen: back to the bottom.
        self.screen.screen_mut().set_scrollback(0);
        self.wheel = 0.0;
        self.selection = None;
    }

    /// End the shell and everything it started.
    pub fn stop(&mut self) {
        #[cfg(windows)]
        if let Some(pid) = self.child.process_id() {
            let mut kill = std::process::Command::new("taskkill");
            kill.args(["/PID", &pid.to_string(), "/T", "/F"]);
            tools::hidden(&mut kill);
            // Best effort: the shell may be gone already.
            let _ = kill.output();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.running = false;
    }

    /// Take in what the shell printed since the last frame. True when the shell has just
    /// ended.
    pub fn poll(&mut self) -> bool {
        while let Ok(bytes) = self.incoming.try_recv() {
            self.screen.process(&bytes);
            // Asked where the cursor is (ConPTY waits for it before printing).
            if bytes.windows(4).any(|window| window == b"\x1b[6n") {
                let (row, col) = self.screen.screen().cursor_position();
                let answer = format!("\x1b[{};{}R", row + 1, col + 1);
                let _ = self.writer.write_all(answer.as_bytes());
                let _ = self.writer.flush();
            }
        }
        if self.running && matches!(self.child.try_wait(), Ok(Some(_))) {
            self.running = false;
            self.screen.process(b"\r\n[The shell has ended.]\r\n");
            return true;
        }
        false
    }

    // ------------------------------------------------------------ keyboard and clipboard

    /// Whether the terminal has the keyboard.
    pub fn is_focused(&self, window: &Window) -> bool {
        self.handle
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window))
    }

    /// A key pressed while the terminal has the keyboard: whether it took it.
    pub fn key(&mut self, keystroke: &Keystroke, cx: &mut App) -> bool {
        let mods = keystroke.modifiers;
        let command = mods.secondary(cx) && !mods.alt;
        // Ctrl+C copies what is selected; with nothing selected it interrupts.
        if command && keystroke.key == "c" && self.copy(cx) {
            return true;
        }
        if command && keystroke.key == "v" {
            self.paste(cx);
            return true;
        }
        let application_cursor = self.screen.screen().application_cursor();
        if let Some(bytes) = pty_key(keystroke, application_cursor) {
            self.write(&bytes);
            return true;
        }
        // A character, typed here rather than left to the system, which would give it
        // after the keys sent since. Ctrl+Alt is AltGr on Windows: it types characters.
        if mods.platform || (mods.control && !mods.alt) {
            return false;
        }
        let typed = keystroke
            .key_char
            .as_deref()
            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control));
        let Some(text) = typed else {
            return false;
        };
        self.write(text.as_bytes());
        true
    }

    /// Copy the text selected; `false` when nothing is.
    fn copy(&mut self, cx: &mut App) -> bool {
        let Some(selection) = self.selection.take().filter(|chosen| !chosen.is_empty()) else {
            return false;
        };
        let (start, end) = selection.ordered();
        let screen = self.screen.screen();
        let cols = screen.size().1.get();
        let text = screen.contents_between(start.row, start.col, end.row, end.col.min(cols));
        if text.is_empty() {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    /// Type what the clipboard holds, marked as pasted when the program asked for it.
    fn paste(&mut self, cx: &App) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if self.screen.screen().bracketed_paste() {
            self.write(format!("\x1b[200~{text}\x1b[201~").as_bytes());
        } else {
            self.write(text.as_bytes());
        }
    }

    // ------------------------------------------------------------ mouse

    /// The cell under `position`, a place in the window.
    fn spot(&self, position: Point<Pixels>) -> Spot {
        let at = position - self.area.get().origin;
        let (rows, cols) = self.screen.screen().size();
        let row = (at.y / self.cell.height).floor().max(0.0) as u16;
        let col = (at.x / self.cell.width).round().max(0.0) as u16;
        Spot {
            row: row.min(rows.get() - 1),
            col: col.min(cols.get()),
        }
    }

    /// The left button down: one click starts a selection, two take a word, three a row.
    fn press(&mut self, event: &MouseDownEvent) {
        let spot = self.spot(event.position);
        let screen = self.screen.screen();
        let (from, to) = match event.click_count {
            1 => (spot.col, spot.col),
            2 => word_around(screen, spot),
            _ => (0, screen.size().1.get()),
        };
        self.selection = Some(Selection {
            anchor: Spot { col: from, ..spot },
            head: Spot { col: to, ..spot },
        });
        self.selecting = event.click_count == 1;
    }

    /// The pointer moved with the left button held: whether the selection changed.
    fn drag(&mut self, position: Point<Pixels>) -> bool {
        let spot = self.spot(position);
        match &mut self.selection {
            Some(selection) if self.selecting && selection.head != spot => {
                selection.head = spot;
                true
            }
            _ => false,
        }
    }

    fn release(&mut self) {
        self.selecting = false;
        if self.selection.is_some_and(|selection| selection.is_empty()) {
            self.selection = None;
        }
    }

    /// The wheel scrolls back through what went off the screen.
    fn scroll(&mut self, event: &ScrollEvent) {
        let delta = event.delta.pixel_delta(self.cell.height).y;
        if delta == px(0.0) {
            return;
        }
        let screen = self.screen.screen_mut();
        self.wheel = (self.wheel + delta / self.cell.height).max(0.0);
        screen.set_scrollback(self.wheel as usize);
        // Clamped by the screen to what it holds.
        self.wheel = self.wheel.min(screen.scrollback() as f32 + 0.99);
        self.selection = None;
    }

    // ------------------------------------------------------------ view

    /// Redraw the view `V` holding the terminal each time the shell printed something.
    fn wake<V: 'static>(&mut self, cx: &mut gpui_kit::Context<V>) {
        if self.waker.is_some() {
            return;
        }
        let fresh = self.fresh.clone();
        self.waker = Some(cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(WAKE).await;
                if fresh.swap(false, Ordering::Relaxed)
                    && view.update(cx, |_, cx| cx.notify()).is_err()
                {
                    break;
                }
            }
        }));
    }

    /// Make the screen as many cells as fit where it was last laid out.
    fn fit(&mut self) {
        let area = self.area.get().size;
        // Not laid out yet: the shell keeps its size until it is.
        if area.width <= px(0.0) || area.height <= px(0.0) {
            return;
        }
        let rows = ((area.height / self.cell.height) as u16).max(2);
        let cols = ((area.width / self.cell.width) as u16).max(10);
        let (had_rows, had_cols) = self.screen.screen().size();
        if (had_rows.get(), had_cols.get()) != (rows, cols) {
            self.screen.set_size(non_zero(rows), non_zero(cols));
            self.selection = None;
            // Best effort: a shell that has ended has nothing to tell.
            let _ = self.pty.resize(pty_size(rows, cols));
        }
    }

    /// The terminal, filling the place it is given: a click in it takes the keyboard.
    /// `of` finds it again in the view `V` holding it, for the mouse and the keyboard.
    pub fn view<V: 'static>(
        &mut self,
        font_size: Pixels,
        window: &mut Window,
        cx: &mut gpui_kit::Context<V>,
        of: fn(&mut V) -> Option<&mut Terminal>,
    ) -> AnyElement {
        let handle = self
            .handle
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        if std::mem::take(&mut self.focus) {
            window.focus(&handle, cx);
        }
        self.wake(cx);
        let family = ui::code_font(cx);
        let text_system = window.text_system().clone();
        let face = text_system.resolve_font(&font(family.clone()));
        let width = text_system
            .advance(face, font_size, 'm')
            .map_or(font_size * 0.6, |advance| advance.width);
        self.cell = size(width, (font_size * 1.35).round());
        self.fit();

        let focused = handle.is_focused(window);
        let marks = self.marks(&family, font_size, focused, &text_system);
        let laid_out = self.area.get().size;
        let (area, line_height) = (self.area.clone(), self.cell.height);
        let view = cx.entity().downgrade();
        let typing = handle.clone();
        let screen = canvas(
            move |bounds, window, _| {
                area.set(bounds);
                // Laid out at another size than the screen was cut for: cut it again.
                if bounds.size != laid_out {
                    window.request_animation_frame();
                }
            },
            move |bounds, (), window, cx| {
                window.handle_input(&typing, Typing { view, of }, cx);
                for mark in marks {
                    match mark {
                        Mark::Quad(at, color) => {
                            let at = Bounds::new(bounds.origin + at.origin, at.size);
                            window.paint_quad(fill(at, color));
                        }
                        Mark::Text(at, line) => {
                            let origin = bounds.origin + at;
                            // Best effort: a glyph that cannot be drawn leaves a blank.
                            let _ = line.paint(origin, line_height, TextAlign::Left, None, window, cx);
                        }
                    }
                }
            },
        )
        .size_full();

        div()
            .id("terminal")
            .track_focus(&handle)
            .size_full()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                    let Some(terminal) = of(view) else {
                        return;
                    };
                    terminal.press(event);
                    if let Some(handle) = &terminal.handle {
                        window.focus(handle, cx);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |view, event: &MouseMoveEvent, _, cx| {
                let held = event.pressed_button == Some(MouseButton::Left);
                if held && of(view).is_some_and(|terminal| terminal.drag(event.position)) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |view, _: &MouseUpEvent, _, cx| {
                    if let Some(terminal) = of(view) {
                        terminal.release();
                        cx.notify();
                    }
                }),
            )
            // Right click copies the selection, or pastes: as Windows Terminal does.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |view, _: &MouseDownEvent, _, cx| {
                    if let Some(terminal) = of(view) {
                        if !terminal.copy(cx) {
                            terminal.paste(cx);
                        }
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(move |view, event: &ScrollEvent, _, cx| {
                if let Some(terminal) = of(view) {
                    terminal.scroll(event);
                    cx.notify();
                }
            }))
            .child(screen)
            .into_any_element()
    }

    /// What to paint: backgrounds, the selection, the cursor, then the text, each cell at
    /// its column.
    fn marks(
        &self,
        family: &SharedString,
        font_size: Pixels,
        focused: bool,
        text_system: &WindowTextSystem,
    ) -> Vec<Mark> {
        let p = ui::pal();
        let screen = self.screen.screen();
        let (rows, cols) = screen.size();
        let (rows, cols) = (rows.get(), cols.get());
        let cell = self.cell;
        let shown = focused && self.running && !screen.hide_cursor() && screen.scrollback() == 0;
        let cursor = shown.then(|| screen.cursor_position());
        let quad = |row: u16, col: u16, span: u16, color: Hsla| {
            let origin = point(cell.width * f32::from(col), cell.height * f32::from(row));
            let bounds = Bounds::new(origin, size(cell.width * f32::from(span), cell.height));
            Mark::Quad(bounds, color)
        };
        let mut back = Vec::new();
        let mut front = Vec::new();
        let mut shaper = Shaper {
            cell,
            font_size,
            text_system,
            out: &mut front,
        };
        for row in 0..rows {
            let mut run = Run::default();
            // A background colour from a column to another, merged so no seam shows.
            let mut background: Option<(u16, u16, Hsla)> = None;
            let mut col = 0;
            while col < cols {
                let Some(found) = screen.cell(row, col) else {
                    break;
                };
                let span = if found.is_wide() { 2 } else { 1 };
                let look = Look::of(found, &p, cursor == Some((row, col)));
                match (background, look.back) {
                    (Some((start, end, color)), Some(next)) if end == col && color == next => {
                        background = Some((start, col + span, color));
                    }
                    (before, next) => {
                        if let Some((start, end, color)) = before {
                            back.push(quad(row, start, end - start, color));
                        }
                        background = next.map(|color| (col, col + span, color));
                    }
                }
                // Glyphs are forced to the width of a cell so nothing drifts; a wide or
                // composed character stands alone.
                let text = found.contents();
                // Block and line characters fill their cell edge to edge, as a terminal
                // draws them: the glyphs of the font leave gaps between the rows.
                if let Some(parts) = single_char(text).and_then(block_parts) {
                    shaper.flush(row, &mut run);
                    let origin = point(cell.width * f32::from(col), cell.height * f32::from(row));
                    for (left, top, right, bottom, shade) in parts {
                        let at = Bounds::from_corners(
                            origin + point(cell.width * left, cell.height * top),
                            origin + point(cell.width * right, cell.height * bottom),
                        );
                        shaper.out.push(Mark::Quad(at, alpha(look.ink, look.ink.a * shade)));
                    }
                    col += span;
                    continue;
                }
                let alone = span > 1 || text.chars().nth(1).is_some();
                if !found.has_contents() || alone {
                    shaper.flush(row, &mut run);
                }
                if found.has_contents() {
                    if run.text.is_empty() {
                        run.col = col;
                        run.wide = span > 1;
                    }
                    run.push(text, look.text_run(family, text.len()));
                    if alone {
                        shaper.flush(row, &mut run);
                    }
                }
                col += span;
            }
            shaper.flush(row, &mut run);
            if let Some((start, end, color)) = background {
                back.push(quad(row, start, end - start, color));
            }
            if let Some(columns) = self.selection.and_then(|selection| selection.columns(row)) {
                let end = columns.end.min(cols);
                if end > columns.start {
                    let color = alpha(p.accent, 0.35);
                    back.push(quad(row, columns.start, end - columns.start, color));
                }
            }
        }
        if let Some((row, col)) = cursor {
            let wide = screen.cell(row, col).is_some_and(vt100::Cell::is_wide);
            back.push(quad(row, col, if wide { 2 } else { 1 }, p.text));
        }
        back.extend(front);
        back
    }
}

fn single_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

/// A rectangle of a cell, as fractions of it (left, top, right, bottom), with its opacity.
type Part = (f32, f32, f32, f32, f32);

/// The rectangles of a block or straight line character; `None` for any other.
fn block_parts(c: char) -> Option<Vec<Part>> {
    const UL: Part = (0.0, 0.0, 0.5, 0.5, 1.0);
    const UR: Part = (0.5, 0.0, 1.0, 0.5, 1.0);
    const LL: Part = (0.0, 0.5, 0.5, 1.0, 1.0);
    const LR: Part = (0.5, 0.5, 1.0, 1.0, 1.0);
    // Lines a twelfth of the cell thick, a sixth when heavy, through its middle.
    let (thin, heavy) = (1.0 / 12.0, 1.0 / 6.0);
    let across = |weight: f32| vec![(0.0, 0.5 - weight / 2.0, 1.0, 0.5 + weight / 2.0, 1.0)];
    let down = |weight: f32| vec![(0.5 - weight / 2.0, 0.0, 0.5 + weight / 2.0, 1.0, 1.0)];
    let code = u32::from(c);
    Some(match c {
        '─' => across(thin),
        '━' => across(heavy),
        '│' => down(thin),
        '┃' => down(heavy),
        '▀' => vec![(0.0, 0.0, 1.0, 0.5, 1.0)],
        // Lower one eighth up to full.
        '▁'..='█' => vec![(0.0, 1.0 - (code - 0x2580) as f32 / 8.0, 1.0, 1.0, 1.0)],
        // Left seven eighths down to one eighth.
        '▉'..='▏' => vec![(0.0, 0.0, 1.0 - (code - 0x2588) as f32 / 8.0, 1.0, 1.0)],
        '▐' => vec![(0.5, 0.0, 1.0, 1.0, 1.0)],
        '░' => vec![(0.0, 0.0, 1.0, 1.0, 0.25)],
        '▒' => vec![(0.0, 0.0, 1.0, 1.0, 0.5)],
        '▓' => vec![(0.0, 0.0, 1.0, 1.0, 0.75)],
        '▔' => vec![(0.0, 0.0, 1.0, 0.125, 1.0)],
        '▕' => vec![(0.875, 0.0, 1.0, 1.0, 1.0)],
        '▖' => vec![LL],
        '▗' => vec![LR],
        '▘' => vec![UL],
        '▙' => vec![UL, LL, LR],
        '▚' => vec![UL, LR],
        '▛' => vec![UL, UR, LL],
        '▜' => vec![UL, UR, LR],
        '▝' => vec![UR],
        '▞' => vec![UR, LL],
        '▟' => vec![UR, LL, LR],
        _ => return None,
    })
}

/// Something to paint, placed from the top left corner of the screen.
enum Mark {
    Quad(Bounds<Pixels>, Hsla),
    Text(Point<Pixels>, ShapedLine),
}

/// The colours and style of a cell.
struct Look {
    ink: Hsla,
    back: Option<Hsla>,
    bold: bool,
    italic: bool,
    underline: bool,
}

impl Look {
    fn of(cell: &vt100::Cell, p: &Pal, on_cursor: bool) -> Self {
        let mut ink = rgb(cell.fgcolor()).map_or(p.text, Hsla::from);
        let mut back = rgb(cell.bgcolor()).map(Hsla::from);
        if cell.inverse() {
            (ink, back) = (back.unwrap_or(p.bg), Some(ink));
        }
        if cell.dim() {
            ink = alpha(ink, ink.a * 0.6);
        }
        // The cursor is a block: the character under it takes the colour of the panel.
        if on_cursor {
            ink = p.bg;
        }
        Self {
            ink,
            back,
            bold: cell.bold(),
            italic: cell.italic(),
            underline: cell.underline(),
        }
    }

    fn text_run(&self, family: &SharedString, len: usize) -> TextRun {
        let mut face = font(family.clone());
        if self.bold {
            face.weight = FontWeight::BOLD;
        }
        if self.italic {
            face.style = FontStyle::Italic;
        }
        TextRun {
            len,
            font: face,
            color: self.ink,
            background_color: None,
            underline: self.underline.then_some(UnderlineStyle {
                thickness: px(1.0),
                color: Some(self.ink),
                wavy: false,
            }),
            strikethrough: None,
        }
    }
}

/// Cells of a row gathered into one text, from column `col`.
#[derive(Default)]
struct Run {
    col: u16,
    /// It is one character two cells wide.
    wide: bool,
    text: String,
    runs: Vec<TextRun>,
}

impl Run {
    fn push(&mut self, text: &str, run: TextRun) {
        self.text.push_str(text);
        match self.runs.last_mut() {
            Some(last) if last.font == run.font && last.color == run.color && last.underline == run.underline => {
                last.len += run.len;
            }
            _ => self.runs.push(run),
        }
    }
}

/// Shapes the runs of cells into lines to paint.
struct Shaper<'a> {
    cell: Size<Pixels>,
    font_size: Pixels,
    text_system: &'a WindowTextSystem,
    out: &'a mut Vec<Mark>,
}

impl Shaper<'_> {
    fn flush(&mut self, row: u16, run: &mut Run) {
        if run.text.is_empty() {
            return;
        }
        let text = SharedString::from(std::mem::take(&mut run.text));
        let runs = std::mem::take(&mut run.runs);
        let forced = (!run.wide).then_some(self.cell.width);
        let line = self.text_system.shape_line(text, self.font_size, &runs, forced);
        let at = point(
            self.cell.width * f32::from(run.col),
            self.cell.height * f32::from(row),
        );
        self.out.push(Mark::Text(at, line));
    }
}

/// The columns of the word under `spot`: a run of non-blank characters.
fn word_around(screen: &vt100::Screen, spot: Spot) -> (u16, u16) {
    let cols = screen.size().1.get();
    let cell = |col: u16| screen.cell(spot.row, col);
    let word = |col: u16| {
        cell(col).is_some_and(|found| {
            found.is_wide_continuation()
                || (found.has_contents() && !found.contents().starts_with(char::is_whitespace))
        })
    };
    if spot.col >= cols || !word(spot.col) {
        return (spot.col, spot.col);
    }
    let mut from = spot.col;
    while from > 0 && word(from - 1) {
        from -= 1;
    }
    let mut to = spot.col + 1;
    while to < cols && word(to) {
        to += 1;
    }
    (from, to)
}

/// Where the system writes text composed with an input method or dead keys: it goes to
/// the shell once committed.
struct Typing<V: 'static> {
    view: WeakEntity<V>,
    of: fn(&mut V) -> Option<&mut Terminal>,
}

impl<V: 'static> InputHandler for Typing<V> {
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut App,
    ) -> Option<UTF16Selection> {
        None
    }

    fn marked_text_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
        None
    }

    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut App,
    ) {
        let of = self.of;
        // The view may be gone with its window.
        let _ = self.view.update(cx, |view, cx| {
            if let Some(terminal) = of(view) {
                terminal.write(text.as_bytes());
                cx.notify();
            }
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) {
        // Text being composed is taken once it is committed.
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut App) {}

    /// The cursor: the system shows what to compose next to it.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        let of = self.of;
        self.view
            .update(cx, |view, _| {
                let terminal = of(view)?;
                let (row, col) = terminal.screen.screen().cursor_position();
                let cell = terminal.cell;
                let at = point(cell.width * f32::from(col), cell.height * f32::from(row));
                Some(Bounds::new(terminal.area.get().origin + at, cell))
            })
            .ok()
            .flatten()
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<usize> {
        None
    }
}

/// Keys as a terminal sends them to the program; `None` for text, which comes as typed.
fn pty_key(key: &Keystroke, application_cursor: bool) -> Option<Vec<u8>> {
    let mods = key.modifiers;
    // xterm's modifier number: 1, plus 1 for Shift, 2 for Alt, 4 for Ctrl.
    let modifier = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.control);
    let arrow = |code: char| {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{code}")
        } else if application_cursor {
            format!("\x1bO{code}")
        } else {
            format!("\x1b[{code}")
        }
    };
    let tilde = |number: u8| {
        if modifier > 1 {
            format!("\x1b[{number};{modifier}~")
        } else {
            format!("\x1b[{number}~")
        }
    };
    let text = match key.key.as_str() {
        "enter" if mods.shift || mods.alt => "\x1b\r".to_owned(),
        "enter" => "\r".to_owned(),
        "backspace" if mods.control => "\x08".to_owned(),
        "backspace" if mods.alt => "\x1b\x7f".to_owned(),
        "backspace" => "\x7f".to_owned(),
        "tab" if mods.shift => "\x1b[Z".to_owned(),
        "tab" => "\t".to_owned(),
        "escape" => "\x1b".to_owned(),
        "up" => arrow('A'),
        "down" => arrow('B'),
        "right" => arrow('C'),
        "left" => arrow('D'),
        "home" => arrow('H'),
        "end" => arrow('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f1" => "\x1bOP".to_owned(),
        "f2" => "\x1bOQ".to_owned(),
        "f3" => "\x1bOR".to_owned(),
        "f4" => "\x1bOS".to_owned(),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        "space" if mods.control && !mods.alt => "\x00".to_owned(),
        // Ctrl and a letter: the control character. Ctrl+Alt is AltGr on Windows: it
        // types characters, they come as text.
        name if mods.control && !mods.alt => {
            let [byte] = name.as_bytes() else {
                return None;
            };
            let code = match byte {
                b'a'..=b'z' => byte - b'a' + 1,
                b'[' => 0x1b,
                b'\\' => 0x1c,
                b']' => 0x1d,
                b'^' | b'6' => 0x1e,
                b'_' | b'-' => 0x1f,
                b'@' | b'2' => 0,
                _ => return None,
            };
            return Some(vec![code]);
        }
        _ if mods.alt && !mods.control => format!("\x1b{}", key.key_char.as_deref()?),
        _ => return None,
    };
    Some(text.into_bytes())
}

/// The colours of the indexes 0 to 15, as the dark terminal of VS Code shows them:
/// readable on a dark panel, where the blue of Windows Terminal is not.
const ANSI: [(u8, u8, u8); 16] = [
    (0, 0, 0),
    (205, 49, 49),
    (13, 188, 121),
    (229, 229, 16),
    (36, 114, 200),
    (188, 63, 188),
    (17, 168, 205),
    (229, 229, 229),
    (102, 102, 102),
    (241, 76, 76),
    (35, 209, 139),
    (245, 245, 67),
    (59, 142, 234),
    (214, 112, 214),
    (41, 184, 219),
    (229, 229, 229),
];

/// The colour of `color`; `None` for the default one.
fn rgb(color: vt100::Color) -> Option<Color32> {
    let (r, g, b) = match color {
        vt100::Color::Default => return None,
        vt100::Color::Rgb(r, g, b) => (r, g, b),
        vt100::Color::Idx(index @ 0..=15) => ANSI[usize::from(index)],
        // The 6×6×6 cube, then the greys.
        vt100::Color::Idx(index @ 16..=231) => {
            let level = |value: u8| if value == 0 { 0 } else { 55 + value * 40 };
            let index = index - 16;
            (level(index / 36), level(index / 6 % 6), level(index % 6))
        }
        vt100::Color::Idx(index) => {
            let grey = 8 + (index - 232) * 10;
            (grey, grey, grey)
        }
    };
    Some(Color32::from_rgb(r, g, b))
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    // Explicit, so GPUI's `test` macro from the glob import does not shadow it.
    use core::prelude::v1::test;

    use super::*;

    /// Wait until the screen shows a line that is `wanted`.
    fn wait_for(terminal: &mut Terminal, wanted: &str) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            terminal.poll();
            let contents = terminal.screen.screen().contents();
            if contents.lines().any(|line| line.trim() == wanted) {
                return true;
            }
            if std::time::Instant::now() > deadline {
                eprintln!("screen: {contents}");
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    fn key(text: &'static str) -> Keystroke {
        Keystroke::parse(text).expect("a keystroke")
    }

    #[test]
    fn the_shell_runs_what_it_is_sent() {
        let ctx = LiteContext::default();
        let mut terminal = Terminal::start(&std::env::temp_dir(), &ctx, &[]).expect("a shell");
        // The answer differs from the command, which the shell echoes.
        terminal.send(if cfg!(windows) {
            "echo (40+2)"
        } else {
            "echo $((40+2))"
        });
        assert!(wait_for(&mut terminal, "42"));
        terminal.stop();
        assert!(!terminal.is_running());
    }

    /// What installers do to ask a choice: read the arrows key by key.
    #[cfg(windows)]
    #[test]
    fn a_program_reading_keys_gets_the_arrows() {
        let ctx = LiteContext::default();
        let mut terminal = Terminal::start(&std::env::temp_dir(), &ctx, &[]).expect("a shell");
        terminal.send("echo ready; 'got ' + [Console]::ReadKey($true).Key");
        assert!(wait_for(&mut terminal, "ready"));
        std::thread::sleep(std::time::Duration::from_millis(500));
        let down = pty_key(&key("down"), false).expect("the bytes of an arrow");
        terminal.write(&down);
        assert!(wait_for(&mut terminal, "got DownArrow"));
    }

    #[test]
    fn keys_are_sent_as_a_terminal_sends_them() {
        assert_eq!(pty_key(&key("down"), false), Some(b"\x1b[B".to_vec()));
        assert_eq!(pty_key(&key("down"), true), Some(b"\x1bOB".to_vec()));
        assert_eq!(pty_key(&key("enter"), false), Some(b"\r".to_vec()));
        assert_eq!(pty_key(&key("ctrl-d"), false), Some(vec![4]));
        assert_eq!(pty_key(&key("ctrl-left"), false), Some(b"\x1b[1;5D".to_vec()));
        assert_eq!(pty_key(&key("d"), false), None);
    }

    #[test]
    fn colours_are_read_from_the_screen() {
        assert_eq!(rgb(vt100::Color::Default), None);
        assert_eq!(
            rgb(vt100::Color::Idx(1)),
            Some(Color32::from_rgb(205, 49, 49))
        );
        assert_eq!(rgb(vt100::Color::Idx(16)), Some(Color32::from_rgb(0, 0, 0)));
        assert_eq!(
            rgb(vt100::Color::Idx(231)),
            Some(Color32::from_rgb(255, 255, 255))
        );
        assert_eq!(
            rgb(vt100::Color::Idx(255)),
            Some(Color32::from_rgb(238, 238, 238))
        );
    }

    #[test]
    fn a_selection_spans_its_rows() {
        let selection = Selection {
            anchor: Spot { row: 3, col: 2 },
            head: Spot { row: 1, col: 4 },
        };
        assert_eq!(selection.columns(0), None);
        assert_eq!(selection.columns(1), Some(4..u16::MAX));
        assert_eq!(selection.columns(2), Some(0..u16::MAX));
        assert_eq!(selection.columns(3), Some(0..2));
    }

    #[test]
    fn double_click_takes_the_word() {
        let mut parser = vt100::Parser::new(non_zero(2), non_zero(20), 0);
        parser.process("git commit -m 漢字".as_bytes());
        let screen = parser.screen();
        let at = |col| Spot { row: 0, col };
        assert_eq!(word_around(screen, at(5)), (4, 10));
        assert_eq!(word_around(screen, at(0)), (0, 3));
        assert_eq!(word_around(screen, at(3)), (3, 3));
        // Wide characters are whole: both their cells are taken.
        assert_eq!(word_around(screen, at(15)), (14, 18));
        assert_eq!(word_around(screen, at(19)), (19, 19));
    }
}
