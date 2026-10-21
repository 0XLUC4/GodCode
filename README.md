<p align="center"><img src="assets/logo.png" width="160" alt="GodCode logo"></p>

<h1 align="center">GodCode</h1>
<p align="center">A code editor written in pure Rust. Local first: no account, no cloud, no telemetry.</p>

<p align="center"><img src="docs/demo.gif" alt="GodCode: git blame and graph, coding time, project X-ray, and Claude Code editing a file with its changes shown in the editor" width="900"></p>

## Download

Windows: get `GodCode-windows-x64.exe` from the [latest release](https://github.com/0XLUC4/GodCode/releases/latest).
It is a single file, nothing to install. It is not signed, so Windows SmartScreen may ask before running it.
New versions come through the Updates button: it downloads one and restarts on it.

## What it does

**Editing**
- Its own text field: syntax colours for 76 languages, folding, minimap, sticky scroll, soft wrap, several carets, column selection
- Completion: fuzzy matching, snippets, words of the files, structures such as `main`, `for`, `class` in the main languages
- Writing helps: auto-closing pairs and tags, surround the selection, smart indentation, Emmet, comment continuation, cut or copy a whole line
- Vim and Emacs keys: registers, macros, marks, `:s`, `:g`
- Large files: plain text up to 64 MB
- Pictures (PNG, JPEG, GIF, WebP, BMP, ICO) open in a tab with zoom; videos and sounds play in a tab (Windows), or in the player of the system
- Change case: toggle upper and lower, or invert each letter, from the right-click menu

**Languages**
- Language servers (LSP): diagnostics, completion, go to definition, rename, inlay hints, folding, quick fixes
- Debugger (DAP): breakpoints with conditions, call stack, variables you can change, watches

**Project**
- New project window: 14 starters (React + Vite, Node, Python, FastAPI, Rust, Go, C, C++, Java, C# and more), with a Git repository and the dependencies installed in one go
- New file: the kinds of file of the project offered first, and a first page, class or component written for you
- A missing language server is offered when its first file opens, installed in the terminal with one click
- Explorer, search in files, structure view, command palette, split editors, tabs you can drag
- Git: commit panel with a tick per file, pull, push, fetch, branches, stash, log, graph, blame, diff, three-column merge view
- Run tasks, tests with results, coverage in the margin, terminal

**Tools**
- HTTP client for `.http` files, with environments and WebSocket (`ws://`)
- Live web preview inside the window
- Database windows: SQLite files (read-only, with `SELECT`) and PostgreSQL
- Docker: containers, images, compose
- Assistant: a chat at the right of the window (Ctrl+Shift+I) that sees the file in front and its selection, with a local model through Ollama, Anthropic with your own key, or the Claude Code and Codex already installed on the computer. Those agents can change the files of the open project themselves: each changed file is then listed to see its diff, keep it or undo it. Code in the answers is compact, with a Copy button
- Plugins: WebAssembly modules run in a sandbox

**Guards and insight, built in**
- Secret guard: before a commit, the ticked files are read for API keys, tokens, private keys and passwords written in clear (AWS, GitHub, GitLab, Anthropic, OpenAI, Google, Stripe, Slack, Discord, npm, Hugging Face, SendGrid, `.env` and key files). The commit waits and shows each line; a scan of the whole project is one command away
- Ports in use: every port that listens on the computer, the program that holds it, open it in the browser or end it in two clicks. No more "port 3000 is already in use"
- Project X-ray: lines per language, the biggest files, the notes left in the code (TODO, FIXME, HACK), the dependencies of `Cargo.toml` and `package.json` with the ones that have a new major version
- Mock API: write the answers under the requests of a `.http` file and serve them on `localhost`, with `{id}` in paths, CORS, a log of the requests, answers that follow the file as it is edited
- Developer toolbox: decode a JWT (with its expiry), Base64 and URL both ways, JSON pretty or minified, Unix time to a date and back, UUIDs, MD5 / SHA-1 / SHA-256. Opened on a selection, it picks the tool that reads it
- Regex lab: the matches marked in the text as the pattern is typed, every group by name or number, the result of a replacement
- Coding time: the time spent per day, project and language, counted while you type, click or scroll; kept on this computer only
- The memory GodCode uses, in the status bar

**Looks**
- Six themes plus your own, a font of your choice, layouts you can save, Zen mode

## GodCode, VS Code and Zed

✓ built in · ✗ not there · *extension*: only once an extension is added · *partly*: some of it

**Only in GodCode, out of the box**

| | GodCode | VS Code | Zed |
|---|:---:|:---:|:---:|
| Secret guard: a commit waits when it holds API keys, tokens or private keys | ✓ | ✗ | ✗ |
| Ports in use: every listening port, its program, open or end it | ✓ | partly (forwarding) | ✗ |
| Mock API served from the answers written in a `.http` file | ✓ | ✗ | ✗ |
| Project X-ray: lines per language, biggest files, notes, outdated dependencies | ✓ | ✗ | ✗ |
| Developer toolbox: JWT, Base64, URL, JSON, Unix time, UUID, hashes | ✓ | extension | ✗ |
| Regex lab with groups and replacement | ✓ | extension | ✗ |
| Coding time per project and language, kept on your computer | ✓ | extension | ✗ |
| HTTP client for `.http` files, with environments and WebSocket | ✓ | extension | ✗ |
| SQLite and PostgreSQL windows | ✓ | extension | ✗ |
| Docker: containers, images, compose | ✓ | extension | ✗ |

**The everyday editor**

| | GodCode | VS Code | Zed |
|---|:---:|:---:|:---:|
| Language servers (LSP) | ✓ | ✓ | ✓ |
| Debugger (DAP) | ✓ | ✓ | ✓ |
| Git: commit by file, branches, blame | ✓ | ✓ | ✓ |
| Git graph and three-column merge view | ✓ | ✓ | partly |
| Terminal | ✓ | ✓ | ✓ |
| Vim keys | ✓ | extension | ✓ |
| Assistant with a local model (Ollama) or your own key | ✓ | partly | ✓ |
| Live web preview inside the window | ✓ | extension | ✗ |

**Where the others are ahead**

| | GodCode | VS Code | Zed |
|---|:---:|:---:|:---:|
| Number of extensions | a few (WebAssembly, sandboxed) | tens of thousands | hundreds |
| Real-time collaboration | ✗ | extension | ✓ |
| Remote development (SSH, containers) | ✗ | extension | ✓ |
| Years of use and fixes | young | many | a few |

**How it is made**

| | GodCode | VS Code | Zed |
|---|:---:|:---:|:---:|
| Written in | Rust (egui) | TypeScript (Electron) | Rust (GPUI) |
| What you download | one 20 MB `.exe`, nothing to install | an installer | an installer |
| Account | never | for sync and Copilot | for collaboration and AI |

GodCode's memory, measured on Windows 11 with a folder open and nothing else done: about 76 MB (Task Manager). Measure the others on your own machine.
The table says what each one does without anything added, as far as we know in October 2026. Each editor moves fast: [open an issue](https://github.com/0XLUC4/GodCode/issues) if a line is wrong.

## State of the project

GodCode is young. Everything listed above is built and covered by tests, but a good part of it has only been
tried against test doubles, not real services: PostgreSQL, the assistant, MCP tools, Docker and the WebSocket
client in particular. The PostgreSQL client has no encryption and is meant for a local or development server.
Expect rough edges, and please report what breaks.

## Build

Requires a recent Rust toolchain (built here with 1.94).

```sh
cargo run --release -p godcode
cargo test --workspace
```

## Workspace

| Crate | Role |
|-------|------|
| `crates/core` (`godcode-core`) | Logic with no interface: syntax, completion, editing, Vim, Git parsing, SQLite reader, merge, secrets, ports, mock API |
| `crates/lsp` (`godcode-lsp`) | Language server and debug adapter clients |
| `crates/app` (`godcode`) | The `egui`/`eframe` desktop app |

Two dependencies go beyond pure Rust code of our own: `wry` for the embedded web preview (the system web view,
Windows only) and `wasmi` to run plugins.

## License

MIT OR Apache-2.0. The file-type icons use the [Devicon](https://devicon.dev) font (MIT), see `assets/devicon-LICENSE.txt`.
