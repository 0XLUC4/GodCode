//! The terminal panel: a shell on a real pseudo console (ConPTY on Windows, a pty
//! elsewhere), its screen kept by a VT100 emulator and drawn cell by cell.
//!
//! Keys go to the shell as a terminal sends them, so the prompts that are answered with
//! the arrows (installers, `npm create`, …) and full-screen programs work.

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Context, Event, EventFilter, FontId, Id, Key, Label, Modifiers, Sense, Ui};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::theme::Palette;
#[cfg(windows)]
use crate::tools;

/// Lines kept above the screen, to scroll back to.
const SCROLLBACK: usize = 5000;

pub struct Terminal {
    pty: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    incoming: Receiver<Vec<u8>>,
    screen: vt100::Parser,
    /// Lines scrolled up by the wheel, kept apart from the screen's whole lines.
    wheel: f32,
    /// Give the keyboard to the terminal on the next frame.
    pub focus: bool,
    running: bool,
}

fn shell() -> CommandBuilder {
    if cfg!(windows) {
        let mut command = CommandBuilder::new("powershell.exe");
        command.arg("-NoLogo");
        command
    } else {
        let mut command = CommandBuilder::new_default_prog();
        command.env("TERM", "xterm-256color");
        command
    }
}

fn size(rows: u16, cols: u16) -> PtySize {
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

impl Terminal {
    /// Start a shell in `folder`, with `values` added to its environment.
    pub fn start(
        folder: &Path,
        ctx: &Context,
        values: &[(String, String)],
    ) -> Result<Self, String> {
        let fail = |err: &dyn std::fmt::Display| format!("Cannot start the terminal: {err}");
        let (rows, cols) = (24, 80);
        let pair = native_pty_system()
            .openpty(size(rows, cols))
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
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            while let Ok(read) = reader.read(&mut buffer) {
                if read == 0 || sender.send(buffer[..read].to_vec()).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
            ctx.request_repaint();
        });
        Ok(Self {
            pty: pair.master,
            writer,
            child,
            incoming,
            screen: vt100::Parser::new(non_zero(rows), non_zero(cols), SCROLLBACK),
            wheel: 0.0,
            focus: true,
            running: true,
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

    /// Take in what the shell printed since the last frame.
    pub fn poll(&mut self) {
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
        }
    }

    /// The keys of this frame, as a terminal sends them.
    fn keys(&self, ui: &Ui) -> Vec<u8> {
        let screen = self.screen.screen();
        let selected = ui
            .ctx()
            .plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .has_selection();
        let mut bytes = Vec::new();
        for event in ui.input(|input| input.events.clone()) {
            match event {
                Event::Text(text) => bytes.extend_from_slice(text.as_bytes()),
                Event::Paste(text) if screen.bracketed_paste() => {
                    bytes.extend_from_slice(b"\x1b[200~");
                    bytes.extend_from_slice(text.as_bytes());
                    bytes.extend_from_slice(b"\x1b[201~");
                }
                Event::Paste(text) => bytes.extend_from_slice(text.replace('\n', "\r").as_bytes()),
                // Ctrl+C copies what is selected; with nothing selected it interrupts.
                Event::Copy if !selected => bytes.push(0x03),
                Event::Cut => bytes.push(0x18),
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => bytes.extend(key_bytes(key, modifiers, screen.application_cursor())),
                _ => {}
            }
        }
        bytes
    }

    /// Show the terminal over the rest of `ui`. A click anywhere in it takes the keyboard.
    pub fn show(&mut self, ui: &mut Ui) {
        let palette = Palette::of(ui);
        let font = FontId::monospace(13.0);
        let (row_height, glyph) =
            ui.fonts_mut(|fonts| (fonts.row_height(&font), fonts.glyph_width(&font, ' ')));
        let id = Id::new("terminal");
        let area = ui.available_rect_before_wrap();
        let panel = ui.interact(area, id, Sense::click());
        // The rows sit on top and take their own clicks (to select text).
        let clicked_inside = ui.input(|input| {
            input.pointer.primary_clicked()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| area.contains(pos))
        });
        if std::mem::take(&mut self.focus) || clicked_inside {
            panel.request_focus();
        }

        // The screen is as many cells as fit.
        let rows = ((area.height() / row_height) as u16).max(2);
        let cols = ((area.width() / glyph) as u16).max(10);
        let (had_rows, had_cols) = self.screen.screen().size();
        if (had_rows.get(), had_cols.get()) != (rows, cols) {
            self.screen.set_size(non_zero(rows), non_zero(cols));
            // Best effort: a shell that has ended has nothing to tell.
            let _ = self.pty.resize(size(rows, cols));
        }

        let focused = panel.has_focus();
        if focused {
            // Tab, the arrows and Escape belong to the shell, not to the focus.
            let filter = EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
            let typed = self.keys(ui);
            if !typed.is_empty() {
                self.write(&typed);
            }
        }

        // The wheel scrolls back through what went off the screen.
        if ui.rect_contains_pointer(area) {
            let delta = ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.y));
            if delta != 0.0 {
                let screen = self.screen.screen_mut();
                self.wheel = (self.wheel + delta / row_height).max(0.0);
                screen.set_scrollback(self.wheel as usize);
                // Clamped by the screen to what it holds.
                self.wheel = self.wheel.min(screen.scrollback() as f32 + 0.99);
            }
        }

        let screen = self.screen.screen();
        for row in 0..rows {
            let top = area.min + egui::vec2(0.0, f32::from(row) * row_height);
            let rect = egui::Rect::from_min_size(top, egui::vec2(area.width(), row_height));
            let job = row_job(screen, row, cols, &font, &palette);
            // Each row from the left edge, cell under cell (`put` would centre it).
            let cell = egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Min));
            ui.scope_builder(cell, |ui| {
                ui.add(Label::new(job).extend().selectable(true));
            });
        }
        let (cursor_row, cursor_col) = screen.cursor_position();
        if focused && self.running && !screen.hide_cursor() && screen.scrollback() == 0 {
            let blink_on = ui.input(|input| input.time) % 1.0 < 0.5;
            if blink_on {
                let top = area.min
                    + egui::vec2(
                        f32::from(cursor_col) * glyph,
                        f32::from(cursor_row) * row_height,
                    );
                let caret = egui::Rect::from_min_size(top, egui::vec2(2.0, row_height));
                ui.painter().rect_filled(caret, 0.0, palette.text);
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}

/// What a terminal sends for `key`; nothing for keys that type text (they come as text).
fn key_bytes(key: Key, modifiers: Modifiers, application_cursor: bool) -> Vec<u8> {
    let arrow = |letter: u8| {
        let lead: &[u8] = if application_cursor {
            b"\x1bO"
        } else {
            b"\x1b["
        };
        [lead, &[letter]].concat()
    };
    // Ctrl and a letter: the control character (Ctrl+C itself comes as a copy).
    if modifiers.ctrl && !modifiers.alt {
        let name = key.name().as_bytes();
        if let [letter @ b'A'..=b'Z'] = name {
            return vec![letter - b'A' + 1];
        }
    }
    match key {
        Key::Enter => b"\r".to_vec(),
        Key::Backspace => b"\x7f".to_vec(),
        Key::Tab if modifiers.shift => b"\x1b[Z".to_vec(),
        Key::Tab => b"\t".to_vec(),
        Key::Escape => b"\x1b".to_vec(),
        Key::ArrowUp => arrow(b'A'),
        Key::ArrowDown => arrow(b'B'),
        Key::ArrowRight => arrow(b'C'),
        Key::ArrowLeft => arrow(b'D'),
        Key::Home => arrow(b'H'),
        Key::End => arrow(b'F'),
        Key::Insert => b"\x1b[2~".to_vec(),
        Key::Delete => b"\x1b[3~".to_vec(),
        Key::PageUp => b"\x1b[5~".to_vec(),
        Key::PageDown => b"\x1b[6~".to_vec(),
        _ => Vec::new(),
    }
}

/// The colours of the indexes 0 to 15, as Windows Terminal shows them.
const ANSI: [(u8, u8, u8); 16] = [
    (12, 12, 12),
    (197, 15, 31),
    (19, 161, 14),
    (193, 156, 0),
    (0, 55, 218),
    (136, 23, 152),
    (58, 150, 221),
    (204, 204, 204),
    (118, 118, 118),
    (231, 72, 86),
    (22, 198, 12),
    (249, 241, 165),
    (59, 120, 255),
    (180, 0, 158),
    (97, 214, 214),
    (242, 242, 242),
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

/// Row `row` of the screen, its cells as coloured sections.
fn row_job(
    screen: &vt100::Screen,
    row: u16,
    cols: u16,
    font: &FontId,
    palette: &Palette,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    for col in 0..cols {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let mut ink = rgb(cell.fgcolor()).unwrap_or(palette.text);
        let mut background = rgb(cell.bgcolor()).unwrap_or(Color32::TRANSPARENT);
        if cell.inverse() {
            let back = if background == Color32::TRANSPARENT {
                palette.bg
            } else {
                background
            };
            (ink, background) = (back, ink);
        }
        if cell.dim() {
            ink = ink.gamma_multiply(0.6);
        }
        let underline = if cell.underline() {
            egui::Stroke::new(1.0, ink)
        } else {
            egui::Stroke::NONE
        };
        let format = TextFormat {
            font_id: font.clone(),
            color: ink,
            background,
            italics: cell.italic(),
            underline,
            ..Default::default()
        };
        let text = if cell.has_contents() {
            cell.contents()
        } else {
            " "
        };
        job.append(text, 0.0, format);
    }
    // An empty row still takes its height.
    if job.text.is_empty() {
        job.append(" ", 0.0, TextFormat::simple(font.clone(), palette.text));
    }
    job
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn the_shell_runs_what_it_is_sent() {
        let ctx = Context::default();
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

    #[test]
    fn rows_start_at_the_left_edge() {
        let ctx = Context::default();
        let mut terminal = Terminal::start(&std::env::temp_dir(), &ctx, &[]).expect("a shell");
        terminal.stop();
        terminal.screen.process(b"\x1b[2J\x1b[Hshort");
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 300.0),
            )),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| terminal.show(ui));
        let lefts: Vec<f32> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text().starts_with("short") => {
                    Some(text.pos.x)
                }
                _ => None,
            })
            .collect();
        assert_eq!(lefts.len(), 1);
        assert!(lefts[0] < 20.0, "drawn at {lefts:?}");
    }

    /// What installers do to ask a choice: read the arrows key by key.
    #[cfg(windows)]
    #[test]
    fn a_program_reading_keys_gets_the_arrows() {
        let ctx = Context::default();
        let mut terminal = Terminal::start(&std::env::temp_dir(), &ctx, &[]).expect("a shell");
        terminal.send("echo ready; 'got ' + [Console]::ReadKey($true).Key");
        assert!(wait_for(&mut terminal, "ready"));
        std::thread::sleep(std::time::Duration::from_millis(500));
        terminal.write(&key_bytes(Key::ArrowDown, Modifiers::NONE, false));
        assert!(wait_for(&mut terminal, "got DownArrow"));
    }

    #[test]
    fn keys_are_sent_as_a_terminal_sends_them() {
        let none = Modifiers::NONE;
        assert_eq!(key_bytes(Key::ArrowDown, none, false), b"\x1b[B");
        assert_eq!(key_bytes(Key::ArrowDown, none, true), b"\x1bOB");
        assert_eq!(key_bytes(Key::Enter, none, false), b"\r");
        assert_eq!(key_bytes(Key::D, Modifiers::CTRL, false), [4]);
        assert!(key_bytes(Key::D, none, false).is_empty());
    }

    #[test]
    fn colours_are_read_from_the_screen() {
        assert_eq!(rgb(vt100::Color::Default), None);
        assert_eq!(
            rgb(vt100::Color::Idx(1)),
            Some(Color32::from_rgb(197, 15, 31))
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
}
