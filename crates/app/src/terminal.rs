//! The terminal panel: a shell on a real pseudo console (ConPTY on Windows, a pty
//! elsewhere), its screen kept by a VT100 emulator and drawn cell by cell.
//!
//! Keys go to the shell as a terminal sends them, so the prompts that are answered with
//! the arrows (installers, `npm create`, …) and full-screen programs work.

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};

use crate::lite::{Color32, Context, Key, Modifiers};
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

}
