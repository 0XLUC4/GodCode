//! Coding agents installed on the computer (Claude Code, Codex), asked from the chat:
//! each question runs the agent once, without a window, in the folder of the project.
//! Allowed to, they change its files themselves; the project is read before, so each
//! change can be looked at, kept or undone.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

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
    edits: bool,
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
        std::env::temp_dir().join(format!("codeeditor-codex-{}.txt", std::process::id()));
    match agent {
        Agent::ClaudeCode => {
            command.args(["-p", "--output-format", "json"]);
            // Its edits are made without asking: they are reviewed in the chat after.
            if edits {
                command.args(["--permission-mode", "acceptEdits"]);
            }
            if let Some(session) = session {
                command.args(["--resume", session]);
            }
        }
        Agent::Codex => {
            command.args(["exec", "--skip-git-repo-check", "--color", "never"]);
            let sandbox = if edits {
                "workspace-write"
            } else {
                "read-only"
            };
            command.args(["--sandbox", sandbox, "-o"]).arg(&answer_file);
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

/// Files larger than this are not kept: a change to one is told, it cannot be undone.
const KEPT_FILE: u64 = 2_000_000;
/// All the files kept, at most.
const KEPT_IN_ALL: u64 = 200_000_000;

/// The files of a project as they were before an agent worked in it: when each was
/// changed, and its bytes when they were kept.
pub struct Snapshot {
    root: PathBuf,
    files: HashMap<PathBuf, (Option<SystemTime>, Option<Vec<u8>>)>,
}

/// What a file was before an agent changed it.
#[derive(Clone, Debug, PartialEq)]
pub enum Before {
    /// It did not exist: the agent made it.
    Missing,
    Bytes(Vec<u8>),
    /// Too large to have been kept.
    Unknown,
}

/// What an agent changed in a file, for the editor to colour until it is kept or undone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Review {
    /// The lines it wrote, counted from 0.
    pub added: Vec<std::ops::Range<usize>>,
    /// The lines it took out, each group with the line (from 0) now standing in its place.
    pub removed: Vec<(usize, Vec<String>)>,
}

/// How `now` differs from the text the file had `before` the agent.
pub fn review(before: &str, now: &str) -> Review {
    let before = before.replace("\r\n", "\n");
    let old: Vec<&str> = before.lines().collect();
    let mut review = Review::default();
    for edit in codeeditor_core::merge::diff(&before, now) {
        if !edit.new.is_empty() {
            review.added.push(edit.new.clone());
        }
        let gone = old.get(edit.old.clone()).unwrap_or_default();
        if !gone.is_empty() {
            let gone = gone.iter().map(|line| (*line).to_owned()).collect();
            review.removed.push((edit.new.start, gone));
        }
    }
    review
}

/// A file an agent made, changed or deleted.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: PathBuf,
    pub before: Before,
}

impl Change {
    /// The agent deleted it.
    pub fn deleted(&self) -> bool {
        !self.path.exists()
    }
}

fn changed_at(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
}

/// Read the files of the project in `root`, as the search sees them.
pub fn snapshot(root: &Path) -> Snapshot {
    let mut kept = 0;
    let files = codeeditor_core::search::files(root, &AtomicBool::new(false))
        .into_iter()
        .map(|path| {
            let size = std::fs::metadata(&path).map_or(u64::MAX, |meta| meta.len());
            let small = size <= KEPT_FILE && kept + size <= KEPT_IN_ALL;
            let bytes = small.then(|| std::fs::read(&path).ok()).flatten();
            kept += bytes.as_ref().map_or(0, |bytes| bytes.len() as u64);
            let at = changed_at(&path);
            (path, (at, bytes))
        })
        .collect();
    Snapshot {
        root: root.to_path_buf(),
        files,
    }
}

/// What changed in the project since `snapshot`, in the order of the paths.
pub fn changes(snapshot: &Snapshot) -> Vec<Change> {
    let now = codeeditor_core::search::files(&snapshot.root, &AtomicBool::new(false));
    let mut changes: Vec<Change> = Vec::new();
    for path in &now {
        let before = match snapshot.files.get(path) {
            None => Before::Missing,
            Some((_, Some(bytes))) if std::fs::read(path).ok().as_ref() == Some(bytes) => continue,
            Some((_, Some(bytes))) => Before::Bytes(bytes.clone()),
            Some((at, None)) if changed_at(path) == *at => continue,
            Some((_, None)) => Before::Unknown,
        };
        changes.push(Change {
            path: path.clone(),
            before,
        });
    }
    for (path, (_, bytes)) in &snapshot.files {
        if !path.exists() {
            let before = bytes.clone().map_or(Before::Unknown, Before::Bytes);
            changes.push(Change {
                path: path.clone(),
                before,
            });
        }
    }
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    changes
}

/// Put the file of `change` back as it was.
pub fn undo(change: &Change) -> Result<(), String> {
    let name = change.path.display();
    match &change.before {
        Before::Missing => {
            std::fs::remove_file(&change.path).map_err(|err| format!("Cannot delete {name}: {err}"))
        }
        Before::Bytes(bytes) => {
            let folder = change.path.parent().map_or(Ok(()), std::fs::create_dir_all);
            folder
                .and_then(|()| std::fs::write(&change.path, bytes))
                .map_err(|err| format!("Cannot write {name}: {err}"))
        }
        Before::Unknown => Err(format!(
            "{name} was too large to be kept: it cannot be undone"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviews() {
        let review = super::review("a\r\nb\r\nc\r\n", "a\nB\nc\nd\n");
        assert_eq!(review.added, vec![1..2, 3..4]);
        assert_eq!(review.removed, vec![(1, vec!["b".to_owned()])]);
        assert_eq!(super::review("", "x\n").added, vec![0..1]);
        let gone = super::review("x\ny\n", "x\n").removed;
        assert_eq!(gone, vec![(1, vec!["y".to_owned()])]);
    }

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
    fn changes_are_found_and_undone() {
        let root = std::env::temp_dir().join(format!("codeeditor-agent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/main.rs"),
            "fn main() {}
",
        )
        .unwrap();
        std::fs::write(
            root.join("old.txt"),
            "old
",
        )
        .unwrap();
        std::fs::write(
            root.join("same.txt"),
            "same
",
        )
        .unwrap();
        let before = snapshot(&root);
        std::fs::write(
            root.join("src/main.rs"),
            "fn main() { run(); }
",
        )
        .unwrap();
        std::fs::remove_file(root.join("old.txt")).unwrap();
        std::fs::write(
            root.join("new.txt"),
            "new
",
        )
        .unwrap();
        let found = changes(&before);
        let names: Vec<String> = found
            .iter()
            .map(|change| {
                change
                    .path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(names, ["new.txt", "old.txt", "src/main.rs"]);
        assert_eq!(found[0].before, Before::Missing);
        assert!(found[1].deleted());
        for change in &found {
            undo(change).unwrap();
        }
        assert!(!root.join("new.txt").exists());
        assert_eq!(
            std::fs::read_to_string(root.join("old.txt")).unwrap(),
            "old
"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("src/main.rs")).unwrap(),
            "fn main() {}
"
        );
        assert!(changes(&before).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn names() {
        assert_eq!(Agent::named("Codex"), Some(Agent::Codex));
        assert_eq!(Agent::named("Ollama"), None);
    }
}
