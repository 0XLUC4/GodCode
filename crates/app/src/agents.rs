//! Coding agents installed on the computer (Claude Code, Codex), asked from the chat:
//! each question runs the agent once, without a window, in the folder of the project.
//! They only read: nothing is written by them, a change comes back as text to review.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::assistant::Message;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    ClaudeCode,
    Codex,
}

impl Agent {
    pub const ALL: [Agent; 2] = [Agent::ClaudeCode, Agent::Codex];

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    fn program(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
        }
    }

    pub fn install(self) -> &'static str {
        match self {
            Self::ClaudeCode => "npm install -g @anthropic-ai/claude-code",
            Self::Codex => "npm install -g @openai/codex",
        }
    }

    pub fn named(name: &str) -> Option<Agent> {
        Self::ALL.into_iter().find(|agent| agent.name() == name)
    }

    /// Where its program is, when it is installed.
    pub fn found(self) -> Option<PathBuf> {
        let paths = std::env::var_os("PATH")?;
        // As installed by npm on Windows, a program is a `.cmd` file; the file of the same
        // name without an extension is a script for Unix shells, Windows cannot run it.
        let names = match cfg!(windows) {
            true => vec![
                format!("{}.exe", self.program()),
                format!("{}.cmd", self.program()),
            ],
            false => vec![self.program().to_owned()],
        };
        std::env::split_paths(&paths)
            .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
            .find(|path| path.is_file())
    }
}

/// What the agent is told: what it is to know of the file in front, then the talk. When
/// it remembers the talk itself (`resumed`), the last question alone.
pub fn prompt(system: &str, messages: &[Message], resumed: bool) -> String {
    let mut prompt = format!("{system}\n\n");
    let told = match resumed {
        true => messages.len().saturating_sub(1),
        false => 0,
    };
    let said = &messages[told..];
    if said.len() > 1 {
        prompt.push_str("The conversation so far:\n\n");
    }
    for message in said {
        let who = if message.from_user { "User" } else { "You" };
        match said.len() {
            1 => prompt.push_str(&message.text),
            _ => prompt.push_str(&format!("{who}: {}\n\n", message.text)),
        }
    }
    prompt
}

/// The answer of Claude Code printed as JSON: what it said, and the talk to resume.
fn claude_reply(printed: &str) -> Result<(String, Option<String>), String> {
    let reply: serde_json::Value =
        serde_json::from_str(printed.trim()).map_err(|_| first_line(printed))?;
    let said = reply["result"].as_str().unwrap_or_default().to_owned();
    if reply["is_error"].as_bool() == Some(true) {
        return Err(if said.is_empty() {
            "Claude Code could not answer".to_owned()
        } else {
            said
        });
    }
    let session = reply["session_id"].as_str().map(str::to_owned);
    Ok((said, session))
}

/// Why Codex did not answer: the message of its last error, else its last line.
fn codex_failure(complaint: &str) -> String {
    let last = complaint.lines().rev().find(|line| !line.trim().is_empty());
    let errors = complaint
        .lines()
        .rev()
        .filter_map(|line| line.strip_prefix("ERROR: "));
    match errors.into_iter().next() {
        Some(error) => serde_json::from_str::<serde_json::Value>(error)
            .ok()
            .and_then(|value| value["error"]["message"].as_str().map(str::to_owned))
            .unwrap_or_else(|| error.trim().to_owned()),
        None => last.unwrap_or("Codex said nothing").trim().to_owned(),
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty());
    line.unwrap_or("The agent said nothing").trim().to_owned()
}

/// Ask `agent` `prompt` in `folder`, resuming `session` when it has one. Returns what it
/// answered and the talk to resume next time. Waits as long as it works.
pub fn ask(
    agent: Agent,
    folder: &Path,
    prompt: &str,
    session: Option<&str>,
) -> Result<(String, Option<String>), String> {
    let program = agent.found().ok_or_else(|| {
        format!(
            "{} is not installed. To install it: {}",
            agent.name(),
            agent.install()
        )
    })?;
    let mut command = Command::new(&program);
    // Codex writes its last message here, apart from what it shows of its work.
    let answer_file =
        std::env::temp_dir().join(format!("godcode-codex-{}.txt", std::process::id()));
    match agent {
        Agent::ClaudeCode => {
            command.args(["-p", "--output-format", "json"]);
            if let Some(session) = session {
                command.args(["--resume", session]);
            }
        }
        Agent::Codex => {
            command.args(["exec", "--skip-git-repo-check", "--color", "never"]);
            command
                .args(["--sandbox", "read-only", "-o"])
                .arg(&answer_file);
        }
    }
    command
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::tools::hidden(&mut command);
    let mut child = command
        .spawn()
        .map_err(|err| format!("Cannot start {}: {err}", agent.name()))?;
    // The question goes in by the input: a file is longer than a command line may be.
    if let Some(mut input) = child.stdin.take() {
        let source = prompt.to_owned();
        std::thread::spawn(move || input.write_all(source.as_bytes()));
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("{} stopped: {err}", agent.name()))?;
    let printed = String::from_utf8_lossy(&output.stdout);
    match agent {
        Agent::ClaudeCode => claude_reply(&printed).map_err(|err| match output.status.success() {
            true => err,
            false => first_line(&String::from_utf8_lossy(&output.stderr)),
        }),
        Agent::Codex => {
            let said = std::fs::read_to_string(&answer_file).unwrap_or_default();
            let _ = std::fs::remove_file(&answer_file);
            if output.status.success() && !said.trim().is_empty() {
                Ok((said.trim().to_owned(), None))
            } else {
                Err(codex_failure(&String::from_utf8_lossy(&output.stderr)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(from_user: bool, text: &str) -> Message {
        Message {
            from_user,
            text: text.to_owned(),
        }
    }

    #[test]
    fn prompts() {
        let talk = [said(true, "hi"), said(false, "hello"), said(true, "why?")];
        let whole = prompt("SYSTEM", &talk, false);
        assert!(whole.starts_with("SYSTEM\n\nThe conversation so far:"));
        assert!(whole.contains("User: hi") && whole.contains("You: hello"));
        assert_eq!(prompt("SYSTEM", &talk, true), "SYSTEM\n\nwhy?");
        assert_eq!(prompt("S", &talk[..1], false), "S\n\nhi");
    }

    #[test]
    fn claude_replies() {
        let printed = r#"{"type":"result","is_error":false,"result":"Done.","session_id":"abc"}"#;
        assert_eq!(
            claude_reply(printed),
            Ok(("Done.".to_owned(), Some("abc".to_owned())))
        );
        let failed = r#"{"type":"result","is_error":true,"result":"Not logged in"}"#;
        assert_eq!(claude_reply(failed), Err("Not logged in".to_owned()));
        assert_eq!(claude_reply("oops\nmore"), Err("oops".to_owned()));
    }

    #[test]
    fn codex_failures() {
        let complaint = "noise
ERROR: {\"type\":\"error\",\"error\":{\"message\":\"Model not supported\"}}
";
        assert_eq!(codex_failure(complaint), "Model not supported");
        assert_eq!(
            codex_failure(
                "a
last words
"
            ),
            "last words"
        );
    }

    #[test]
    fn names() {
        assert_eq!(Agent::named("Codex"), Some(Agent::Codex));
        assert_eq!(Agent::named("Ollama"), None);
    }
}
