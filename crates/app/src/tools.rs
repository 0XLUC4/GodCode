//! What belongs to a kind of file: how to run it, how to check it, its icon.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::lite::Color32;
use codeeditor_core::syntax::Language;

use crate::icon;

/// A compiler or linter run to find the problems of a file.
pub struct Checker {
    pub program: &'static str,
    pub args: Vec<String>,
    /// Where it runs; the paths it prints are relative to this folder.
    pub cwd: PathBuf,
}

/// Keep a console program from opening a console window of its own.
pub fn hidden(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// The outermost folder above `file` holding a `Cargo.toml`: the workspace when there is one.
fn cargo_root(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .filter(|folder| folder.join("Cargo.toml").is_file())
        .last()
        .map(Path::to_path_buf)
}

fn parent(file: &Path) -> PathBuf {
    file.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// The shell command that runs `file`, for the languages that have an obvious one.
pub fn run_command(language: &str, file: &Path) -> Option<String> {
    let with = |program: &str| Some(format!("{program} \"{}\"", file.display()));
    // `build` makes `output` next to the source; `run` starts it only when the build succeeded.
    let then = |build: String, run: String| {
        // The terminal is Windows PowerShell 5.1 there, which has no `&&`.
        Some(match cfg!(windows) {
            true => format!("{build}; if ($?) {{ {run} }}"),
            false => format!("{build} && {run}"),
        })
    };
    let compiled = |compiler: &str| {
        let program = file.with_extension(std::env::consts::EXE_EXTENSION);
        let program = program.display();
        let build = format!("{compiler} \"{}\" -o \"{program}\"", file.display());
        let call = if cfg!(windows) { "& " } else { "" };
        then(build, format!("{call}\"{program}\""))
    };
    let extension = file
        .extension()
        .and_then(|it| it.to_str())
        .unwrap_or_default();
    match language {
        "Rust" => match file
            .ancestors()
            .skip(1)
            .find(|folder| folder.join("Cargo.toml").is_file())
        {
            Some(root) => {
                let manifest = root.join("Cargo.toml");
                Some(format!(
                    "cargo run --manifest-path \"{}\"",
                    manifest.display()
                ))
            }
            None => compiled("rustc"),
        },
        // shortcut: one file built alone, no Makefile or CMake; upgrade when projects are asked for.
        "C" => compiled("gcc"),
        "C++" => compiled("g++"),
        "Fortran" => compiled("gfortran"),
        "Pascal" => compiled("fpc"),
        "Kotlin" if extension == "kts" => with("kotlin"),
        "Kotlin" => {
            let jar = file.with_extension("jar");
            let jar = jar.display();
            let build = format!(
                "kotlinc \"{}\" -include-runtime -d \"{jar}\"",
                file.display()
            );
            then(build, format!("java -jar \"{jar}\""))
        }
        "C#" => with("dotnet run"),
        "F#" => with("dotnet fsi"),
        "Swift" => with("swift"),
        "Dart" => with("dart run"),
        "Scala" => with("scala run"),
        "Groovy" => with("groovy"),
        "Zig" => with("zig run"),
        "D" => with("rdmd"),
        "Nim" => with("nim r"),
        "Haskell" => with("runghc"),
        "OCaml" => with("ocaml"),
        "Elixir" => with("elixir"),
        "Erlang" => with("escript"),
        "Perl" => with("perl"),
        "R" => with("Rscript"),
        "Julia" => with("julia"),
        "Tcl" => with("tclsh"),
        "Lisp" => match extension {
            "lisp" => with("sbcl --script"),
            "clj" => with("clojure -M"),
            "scm" | "rkt" => with("racket"),
            _ => None,
        },
        "Python" => with("python"),
        "JavaScript" => with("node"),
        "TypeScript" => with("npx tsx"),
        "Go" => with("go run"),
        "Ruby" => with("ruby"),
        "PHP" => with("php"),
        "Lua" => with("lua"),
        "Java" => with("java"),
        "Shell" if file.extension().is_some() => with("bash"),
        "PowerShell" | "Batch" => with("&"),
        // Opens in the default browser.
        "HTML" if cfg!(windows) => with("Start-Process"),
        "HTML" => with("xdg-open"),
        _ => None,
    }
}

/// The program that finds the problems of `file`, when its language has a common one.
pub fn checker(language: &str, file: &Path) -> Option<Checker> {
    let path = file.display().to_string();
    let (program, args, cwd) = match language {
        "Rust" => (
            "cargo",
            vec!["check", "--message-format=short", "--color=never"],
            cargo_root(file)?,
        ),
        // Parsing only: nothing is run and no cache file is written.
        "Python" => (
            "python",
            vec![
                "-c",
                "import ast,sys; ast.parse(open(sys.argv[1], encoding='utf-8-sig').read(), sys.argv[1])",
                &path,
            ],
            parent(file),
        ),
        "JavaScript" => ("node", vec!["--check", &path], parent(file)),
        "Go" => ("go", vec!["vet", "."], parent(file)),
        _ => return None,
    };
    Some(Checker {
        program,
        args: args.into_iter().map(str::to_owned).collect(),
        cwd,
    })
}

/// Run `checker` to its end and return everything it printed.
pub fn check(checker: &Checker) -> Result<String, String> {
    let mut command = Command::new(checker.program);
    command.args(&checker.args).current_dir(&checker.cwd);
    hidden(&mut command);
    let output = command
        .output()
        .map_err(|err| format!("Cannot run {}: {err}", checker.program))?;
    let mut printed = String::from_utf8_lossy(&output.stdout).into_owned();
    printed.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok(printed)
}

/// Where a project keeps the commands it runs, by name: a JSON object, from its root.
pub const RUN_FILE: &str = ".codeeditor/run.json";

/// `command` with what stands for the file in front (`${file}`, `${fileName}`) and for
/// the project (`${folder}`) written in. A path with spaces is quoted.
pub fn with_places(command: &str, file: Option<&Path>, folder: Option<&Path>) -> String {
    let quoted = |path: &Path| {
        let path = path.display().to_string();
        match path.contains(' ') {
            true => format!("\"{path}\""),
            false => path,
        }
    };
    let name = file.and_then(Path::file_name).map(Path::new);
    let places = [
        ("${fileName}", name),
        ("${file}", file),
        ("${folder}", folder),
    ];
    let mut command = command.to_owned();
    for (place, path) in places {
        if let Some(path) = path {
            let bare = format!("\"{}\"", path.display());
            command = command.replace(&format!("\"{place}\""), &bare);
            command = command.replace(place, &quoted(path));
        }
    }
    command
}

/// The files that make a folder a project of its own.
const PROJECT_FILES: [&str; 4] = ["package.json", "Cargo.toml", "go.mod", "pyproject.toml"];
/// The folders the projects of a bigger one are usually kept in.
const PROJECT_FOLDERS: [&str; 6] = ["packages", "apps", "crates", "services", "libs", "modules"];

/// The projects kept inside the one in `root`, as their paths from it, sorted: its
/// folders, and those of `packages`, `apps`, `crates` and the like, that hold a file such
/// as `package.json` or `Cargo.toml`.
pub fn projects(root: &Path) -> Vec<String> {
    let folders = |inside: &Path| -> Vec<String> {
        let listed = std::fs::read_dir(inside).into_iter().flatten().flatten();
        let named = listed.filter(|entry| entry.path().is_dir());
        let names = named.filter_map(|entry| entry.file_name().into_string().ok());
        // What is hidden or made by tools is no project.
        let kept =
            |name: &String| !name.starts_with('.') && name != "node_modules" && name != "target";
        names.filter(kept).collect()
    };
    let mut found = Vec::new();
    for name in folders(root) {
        if PROJECT_FOLDERS.contains(&name.as_str()) {
            let inside = folders(&root.join(&name)).into_iter();
            found.extend(inside.map(|project| format!("{name}/{project}")));
        }
        found.push(name);
    }
    let is_project = |path: &String| {
        PROJECT_FILES
            .iter()
            .any(|file| root.join(path).join(file).is_file())
    };
    found.retain(is_project);
    found.sort();
    found
}

/// `command`, run in the folder `inside` of the one the terminal is in, which it comes
/// back to.
fn run_inside(inside: &str, command: &str) -> String {
    if cfg!(windows) {
        format!("Push-Location \"{inside}\"; {command}; Pop-Location")
    } else {
        format!("(cd \"{inside}\" && {command})")
    }
}

/// What the project in `root` can run, as (what it is called, the command): its own
/// tasks, then those of the projects kept inside it, each run in its folder.
pub fn tasks(root: &Path) -> Vec<(String, String)> {
    let mut found = own_tasks(root);
    for project in projects(root) {
        let inside = own_tasks(&root.join(&project)).into_iter();
        found.extend(inside.map(|(name, command)| {
            (
                format!("{project} › {name}"),
                run_inside(&project, &command),
            )
        }));
    }
    found
}

/// What the project in `root` can run by itself: the scripts of `package.json`, the usual
/// commands of Cargo and Go, the targets of a `Makefile`.
fn own_tasks(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let read = |name: &str| std::fs::read_to_string(root.join(name)).ok();
    // The commands the project wrote down for itself come first.
    let own = read(RUN_FILE).and_then(|text| serde_json::from_str(&text).ok());
    let own: Option<serde_json::Value> = own;
    for (name, command) in own.iter().filter_map(|own| own.as_object()).flatten() {
        if let Some(command) = command.as_str() {
            found.push((format!("run: {name}"), command.to_owned()));
        }
    }
    let package = read("package.json").and_then(|text| serde_json::from_str(&text).ok());
    let package: Option<serde_json::Value> = package;
    if let Some(scripts) = package
        .as_ref()
        .and_then(|package| package["scripts"].as_object())
    {
        for name in scripts.keys() {
            found.push((format!("npm: {name}"), format!("npm run {name}")));
        }
    }
    if root.join("Cargo.toml").is_file() {
        for task in [
            "run",
            "build",
            "test",
            "check",
            "clippy",
            "fmt",
            "build --release",
        ] {
            found.push((format!("cargo: {task}"), format!("cargo {task}")));
        }
    }
    if root.join("go.mod").is_file() {
        for task in ["run .", "build ./...", "test ./...", "vet ./..."] {
            found.push((format!("go: {task}"), format!("go {task}")));
        }
    }
    for line in read("Makefile").unwrap_or_default().lines() {
        let target = line.split(':').next().unwrap_or("");
        let named = !target.is_empty()
            && line.contains(':')
            && target
                .chars()
                .all(|ch| ch.is_alphanumeric() || "-_".contains(ch));
        if named {
            found.push((format!("make: {target}"), format!("make {target}")));
        }
    }
    found
}

/// Send `request` with curl and return what came back, headers first.
pub fn send(request: &codeeditor_core::http::Request) -> Result<String, String> {
    let mut command = Command::new("curl");
    command.args([
        "-sS",
        "-i",
        "--max-time",
        "30",
        "-X",
        &request.method,
        &request.url,
    ]);
    for header in &request.headers {
        command.args(["-H", header]);
    }
    if !request.body.is_empty() {
        command.args(["--data-binary", &request.body]);
    }
    hidden(&mut command);
    let output = command
        .output()
        .map_err(|err| format!("Cannot run curl: {err}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let received = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    // A JSON body is easier to read laid out.
    let (head, body) = received.split_once("\n\n").unwrap_or((&received, ""));
    let json = body.trim_start().starts_with(['{', '[']);
    let body = match Language::named("JSON").filter(|_| json) {
        Some(language) => codeeditor_core::format::format(body, language, "  "),
        None => body.to_owned(),
    };
    Ok(format!("{head}\n\n{body}"))
}

/// The command that runs the one test called `name`, written in `file`.
pub fn test_one(language: &str, file: &Path, name: &str) -> Option<String> {
    Some(match language {
        "Rust" => format!("cargo test {name}"),
        "Python" => format!("pytest \"{}::{name}\"", file.display()),
        "Go" => format!("go test -run \"^{name}$\" ./..."),
        "JavaScript" | "TypeScript" => format!("npm test -- -t \"{name}\""),
        _ => return None,
    })
}

/// Open `url` in the browser of the system.
pub fn open_in_browser(url: &str) -> Result<(), String> {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", "", url]);
        command
    } else if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg(url);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    };
    hidden(&mut command);
    command
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Cannot open the browser: {err}"))
}

/// The command that runs the tests of the project in `root`, told by the files it holds.
pub fn test_command(root: &Path) -> Option<&'static str> {
    let told_by = [
        ("Cargo.toml", "cargo test"),
        ("package.json", "npm test"),
        ("go.mod", "go test ./..."),
        ("pyproject.toml", "pytest"),
        ("pytest.ini", "pytest"),
        ("pom.xml", "mvn test"),
        ("build.gradle", "gradle test"),
        ("build.gradle.kts", "gradle test"),
    ];
    let found = told_by
        .into_iter()
        .find(|(file, _)| root.join(file).is_file());
    found.map(|(_, command)| command)
}

/// The command that runs the tests of the project in `root` and writes down which lines
/// ran, in one of [`COVERAGE_REPORTS`]; each test is named with whether it passed.
pub fn coverage_command(root: &Path) -> Option<&'static str> {
    Some(match test_command(root)? {
        "cargo test" => "cargo llvm-cov --lcov --output-path lcov.info",
        "npm test" => "npm test -- --coverage",
        "go test ./..." => "go test -v ./... -coverprofile=coverage.out",
        "pytest" => "pytest -v --cov --cov-report=lcov:lcov.info",
        _ => return None,
    })
}

/// Where the report of the lines that ran is looked for, from the root of the project.
pub const COVERAGE_REPORTS: [&str; 5] = [
    "lcov.info",
    "coverage/lcov.info",
    "coverage.out",
    "cover.out",
    "target/llvm-cov/lcov.info",
];

/// `command`, a command that runs tests, asked to name each test it runs and say whether
/// it passed, where it does not by itself.
pub fn with_results(command: &str) -> String {
    for quiet in ["pytest", "go test"] {
        if let Some(rest) = command.strip_prefix(quiet) {
            return format!("{quiet} -v{rest}");
        }
    }
    command.to_owned()
}

/// The names a compose file goes by, in the order Docker looks for them.
pub const COMPOSE_FILES: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];

/// Run `docker` with `args` in `folder`, without a window and without a shell, and return
/// all it printed; or why it could not run.
pub fn docker(folder: Option<&Path>, args: &[&str]) -> String {
    let mut run = Command::new("docker");
    run.args(args);
    if let Some(folder) = folder {
        run.current_dir(folder);
    }
    hidden(&mut run);
    match run.output() {
        Ok(output) => {
            let printed = String::from_utf8_lossy(&output.stdout);
            let complained = String::from_utf8_lossy(&output.stderr);
            format!("{printed}{complained}")
        }
        Err(err) => format!("Cannot run docker: {err}\n"),
    }
}

/// Run `command` through the shell in `folder`, without a window, and return all it
/// printed; or why it could not run. `values` are added to its environment.
pub fn run_captured(folder: &Path, command: &str, values: &[(String, String)]) -> String {
    let (shell, flag) = if cfg!(windows) {
        ("cmd", "/C")
    } else {
        ("sh", "-c")
    };
    let mut run = Command::new(shell);
    run.args([flag, command]).current_dir(folder);
    run.envs(values.iter().map(|(name, value)| (name, value)));
    hidden(&mut run);
    match run.output() {
        Ok(output) => {
            let printed = String::from_utf8_lossy(&output.stdout);
            let complained = String::from_utf8_lossy(&output.stderr);
            format!("{printed}{complained}")
        }
        Err(err) => format!("Cannot run `{command}`: {err}\n"),
    }
}

/// Run `git` in `folder` for something that talks to another computer (pull, push,
/// fetch), and return all it said. It never waits for a password typed in a terminal:
/// there is none here, and it would wait for ever.
pub fn git_remote(folder: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    command.args(args).current_dir(folder);
    command.env("GIT_TERMINAL_PROMPT", "0");
    hidden(&mut command);
    let output = command
        .output()
        .map_err(|err| format!("Cannot run git: {err}"))?;
    let printed = String::from_utf8_lossy(&output.stdout);
    let complained = String::from_utf8_lossy(&output.stderr);
    let said = format!("{printed}{complained}").trim().to_owned();
    match output.status.success() {
        true => Ok(said),
        false => Err(said),
    }
}

/// Run `git` in `folder` and return what it printed; what it complained about when it fails.
pub fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    command.args(args).current_dir(folder);
    hidden(&mut command);
    let output = command
        .output()
        .map_err(|err| format!("Cannot run git: {err}"))?;
    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        return Ok(printed);
    }
    let complaint = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(if complaint.is_empty() {
        printed.trim().to_owned()
    } else {
        complaint
    })
}

/// Format `text` with the formatter of its language, when one is installed: `Some(Err)`
/// is what it complained about, `None` that there is none to run.
pub fn format_external(
    language: &str,
    text: &str,
    file: Option<&Path>,
) -> Option<Result<String, String>> {
    use std::io::Write as _;
    use std::process::Stdio;
    let (program, args): (&str, &[&str]) = match language {
        "Rust" => ("rustfmt", &["--edition", "2024", "--emit", "stdout"]),
        "Go" => ("gofmt", &[]),
        _ => return None,
    };
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(folder) = file.and_then(Path::parent) {
        command.current_dir(folder);
    }
    hidden(&mut command);
    let mut child = command.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    let source = text.to_owned();
    // Written from another thread: the formatter may fill its output before reading it all.
    let writer = std::thread::spawn(move || stdin.write_all(source.as_bytes()));
    let output = child.wait_with_output().ok()?;
    let _ = writer.join();
    Some(if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"))
    } else {
        let complaint = String::from_utf8_lossy(&output.stderr);
        Err(complaint.lines().next().unwrap_or(program).to_owned())
    })
}

/// How a file shows in lists.
/// The colour of the lines added since the last commit, in the margin and the tree.
pub const ADDED_COLOR: Color32 = Color32::from_rgb(0x58, 0x8C, 0x2C);
/// The colour of the lines changed since the last commit.
pub const MODIFIED_COLOR: Color32 = Color32::from_rgb(0x1B, 0x81, 0xA8);

pub struct FileIcon {
    /// Drawn alone when there is no badge, and wherever only text can go.
    pub glyph: &'static str,
    pub color: Color32,
    /// One or two letters on a square of `color`, for the languages known by their initials.
    pub badge: Option<&'static str>,
    /// The logo of the language, a glyph of the font of logos, when it has one there.
    pub logo: Option<char>,
}

fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Icon and brand colour of a file, from its name.
pub fn file_icon(name: &str) -> FileIcon {
    const GREY: u32 = 0x8F_9B_A8;
    let lower = name.to_lowercase();
    let extension = lower
        .rsplit_once('.')
        .map_or("", |(_, extension)| extension);
    let badge = |label, hex| (icon::FILE_CODE, hex, Some(label), None);
    let glyph = |glyph, hex| (glyph, hex, None, None);
    // The logo of a language, in its colour, lightened where it would not show on dark.
    let logo = |logo: char, hex| (icon::FILE_CODE, hex, None, Some(logo));
    let (glyph, hex, badge, logo) = match (lower.as_str(), extension) {
        ("cargo.toml" | "package.json" | "go.mod" | "pyproject.toml", _) => {
            glyph(icon::PACKAGE, 0xC9_8A_4B)
        }
        ("package-lock.json" | "cargo.lock" | "pnpm-lock.yaml" | "yarn.lock", _) => {
            glyph(icon::LOCK_SIMPLE, GREY)
        }
        (".gitignore" | ".gitattributes" | ".gitmodules", _) => logo('\u{ea2d}', 0xF0_50_33),
        ("dockerfile" | ".dockerignore", _) => logo('\u{e9c3}', 0x24_96_ED),
        ("cmakelists.txt", _) | (_, "cmake") => logo('\u{e97a}', 0x5B_9B_D5),
        ("makefile", _) => glyph(icon::TERMINAL_WINDOW, 0x4E_AA_25),
        (_, "gradle") => logo('\u{ea3e}', 0x4F_B0_8A),
        (_, "pl" | "pm") => logo('\u{eb5f}', 0x6F_8F_C0),
        (_, "clj" | "cljs" | "edn") => logo('\u{e974}', 0x63_B1_33),
        (_, "erl" | "hrl") => logo('\u{e9e6}', 0xD0_3A_5A),
        (_, "ml" | "mli") => logo('\u{eb3c}', 0xEC_68_13),
        (_, "fs" | "fsx") => logo('\u{ea0e}', 0x37_8B_BA),
        (_, "nim") => logo('\u{eb1e}', 0xFF_E9_53),
        (_, "ps1" | "psm1") => logo('\u{eb7d}', 0x53_91_FE),
        (_, "sh" | "bash" | "zsh") => logo('\u{e946}', 0x4E_AA_25),
        (_, "yml" | "yaml") => logo('\u{ecb5}', 0xE0_5A_5A),
        ("license" | "license.md" | "license.txt", _) => glyph(icon::SCALES, 0xD0_A8_3F),
        ("readme.md" | "readme" | "lisezmoi.txt", _) => glyph(icon::INFO, 0x51_9A_BA),
        (_, "rs") => logo('\u{ebe6}', 0xDE_A5_84),
        (_, "py" | "pyw" | "pyi") => logo('\u{eb9c}', 0x4B_8B_BE),
        (_, "js" | "mjs" | "cjs") => logo('\u{ea81}', 0xF1_D9_3A),
        (_, "ts" | "mts" | "cts") => logo('\u{ec63}', 0x3D_8F_E0),
        (_, "jsx" | "tsx") => logo('\u{ebbc}', 0x61_DA_FB),
        (_, "vue") => logo('\u{ec96}', 0x41_B8_83),
        (_, "svelte") => logo('\u{ec30}', 0xFF_3E_00),
        (_, "html" | "htm") => logo('\u{ea67}', 0xE4_4D_26),
        (_, "xml" | "xaml" | "plist" | "csproj") => logo('\u{ecb4}', GREY),
        (_, "css") => logo('\u{e9a1}', 0x33_A9_DC),
        (_, "scss" | "less") => logo('\u{ebee}', 0xCF_64_9A),
        (_, "c" | "h") => logo('\u{e998}', 0x7A_8B_E0),
        (_, "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx") => logo('\u{e99a}', 0xF3_4B_7D),
        (_, "cs") => logo('\u{e9a0}', 0xB0_6A_C0),
        (_, "go") => logo('\u{ea3d}', 0x00_AD_D8),
        (_, "java") => logo('\u{ea7f}', 0xE7_6F_00),
        (_, "kt" | "kts") => logo('\u{eab5}', 0x9B_7B_FF),
        (_, "swift") => logo('\u{ec34}', 0xF0_51_38),
        (_, "php") => logo('\u{eb68}', 0x8F_93_D0),
        (_, "rb") => logo('\u{ebe3}', 0xE0_4A_42),
        (_, "lua") => logo('\u{ead3}', 0x6C_6F_E0),
        (_, "sql") => glyph(icon::DATABASE, 0xE3_8C_00),
        (_, "md" | "markdown") => logo('\u{eadb}', 0x51_9A_BA),
        (_, "json" | "jsonc" | "webmanifest") => logo('\u{ea94}', 0xCB_CB_41),
        (_, "toml" | "ini" | "cfg" | "conf" | "env") => glyph(icon::GEAR, GREY),
        (_, "fish" | "bat" | "cmd") => glyph(icon::TERMINAL_WINDOW, 0x4E_AA_25),
        (_, "png" | "gif" | "bmp" | "ico" | "webp" | "jpg" | "jpeg") => {
            glyph(icon::IMAGE, 0xA0_74_C4)
        }
        (_, "svg") => glyph(icon::SHAPES, 0xFF_B1_3B),
        (_, "pdf") => glyph(icon::FILE_PDF, 0xE5_39_35),
        (_, "zip" | "gz" | "tar" | "7z" | "rar") => glyph(icon::FILE_ZIP, GREY),
        (_, "csv") => glyph(icon::FILE_CSV, 0x4E_AA_25),
        (_, "lock") => glyph(icon::LOCK_SIMPLE, GREY),
        (_, "txt" | "log") => glyph(icon::FILE_TEXT, GREY),
        (_, "dart") => logo('\u{e9aa}', 0x13_B9_FD),
        (_, "scala" | "sc") => logo('\u{ebef}', 0xDC_32_2F),
        (_, "zig") => logo('\u{ecc3}', 0xF7_A4_1D),
        (_, "hs") => logo('\u{ea58}', 0x9A_8A_D0),
        (_, "ex" | "exs") => logo('\u{e9db}', 0xA0_78_B8),
        (_, "jl") => logo('\u{ea97}', 0xAA_70_C8),
        (_, "r") => logo('\u{ebdb}', 0x4A_8D_E0),
        (_, "sol") => logo('\u{ec0b}', 0x62_7E_EA),
        (_, "tf" | "hcl" | "tfvars") => logo('\u{ec41}', 0x9A_6A_E0),
        (_, "tex" | "bib") => logo('\u{eac5}', 0x7F_B8_3A),
        (_, "graphql" | "gql") => logo('\u{ea45}', 0xE1_00_98),
        (_, "proto") => badge("PB", 0x4F_9C_E8),
        (_, "mm" | "m") => logo('\u{eb3b}', 0x43_8E_FF),
        (_, "gd") => logo('\u{ea33}', 0x47_8C_BF),
        (_, "glsl" | "hlsl" | "wgsl" | "vert" | "frag" | "shader") => glyph(icon::CUBE, 0x5B_8D_EF),
        // Any other file whose language is known is code.
        _ if Language::of(Path::new(name)).name != "Plain Text" => {
            glyph(icon::FILE_CODE, 0x4F_9C_E8)
        }
        _ => glyph(icon::FILE, GREY),
    };
    FileIcon {
        glyph,
        color: rgb(hex),
        badge,
        logo,
    }
}

/// Icon and colour of a folder: the ones every project has stand out.
pub fn folder_icon(name: &str, open: bool) -> (&'static str, Color32) {
    let hex = match name.to_lowercase().as_str() {
        "src" | "lib" | "app" | "crates" | "packages" => 0x4F_9C_E8,
        "test" | "tests" | "spec" | "__tests__" => 0x4E_AA_25,
        "public" | "assets" | "static" | "images" | "img" => 0xD0_A8_3F,
        ".git" | ".github" => 0xF0_50_33,
        "node_modules" | "target" | "dist" | "build" | ".venv" | "__pycache__" | ".wrangler" => {
            0x5F_67_70
        }
        _ => 0x8F_9B_A8,
    };
    let glyph = if open {
        icon::FOLDER_OPEN
    } else {
        icon::FOLDER
    };
    (glyph, rgb(hex))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_runs_the_commands_it_wrote_down() {
        let root = std::env::temp_dir().join(format!("codeeditor-run-{}", std::process::id()));
        std::fs::create_dir_all(root.join(".codeeditor")).expect("folder");
        std::fs::write(
            root.join(RUN_FILE),
            "{ \"Serve\": \"npm run dev -- --port 3000\", \"Bad\": 3 }",
        )
        .expect("file");
        std::fs::write(root.join("Cargo.toml"), "[package]").expect("file");
        let tasks = tasks(&root);
        // Its own first, then those of the tools it uses; what is no command is left out.
        assert_eq!(
            tasks[0],
            (
                "run: Serve".to_owned(),
                "npm run dev -- --port 3000".to_owned()
            )
        );
        assert_eq!(tasks[1].0, "cargo: run");
        assert!(tasks.iter().all(|(name, _)| name != "run: Bad"));
        let _ = std::fs::remove_dir_all(root);

        let file = Path::new("C:/my site/src/main.py");
        let folder = Path::new("C:/work");
        assert_eq!(
            with_places(
                "python ${file} --out ${folder}/out ${fileName}",
                Some(file),
                Some(folder)
            ),
            "python \"C:/my site/src/main.py\" --out C:/work/out main.py"
        );
        assert_eq!(
            with_places("python \"${file}\"", Some(file), None),
            "python \"C:/my site/src/main.py\""
        );
        // Nothing to write in: the command is left as it is.
        assert_eq!(with_places("run ${file}", None, None), "run ${file}");
    }

    #[test]
    fn a_command_is_run_and_what_it_printed_is_kept() {
        let printed = run_captured(&std::env::temp_dir(), "echo hello there", &[]);
        assert!(printed.contains("hello there"), "{printed}");
        assert_eq!(with_results("pytest"), "pytest -v");
        assert_eq!(with_results("cargo test"), "cargo test");
    }

    #[test]
    fn files_get_a_run_command_a_checker_and_an_icon() {
        let script = Path::new("C:/work/my app/main.py");
        assert_eq!(
            run_command("Python", script).as_deref(),
            Some("python \"C:/work/my app/main.py\"")
        );
        assert_eq!(run_command("Markdown", script), None);
        let built = run_command("C", Path::new("C:/work/hello.c")).unwrap_or_default();
        assert!(
            built.starts_with("gcc \"C:/work/hello.c\" -o \"C:/work/hello"),
            "{built}"
        );
        assert!(built.ends_with("hello.exe\" }") || built.ends_with("&& \"C:/work/hello\""));
        for language in [
            "C++", "C#", "Kotlin", "Swift", "Dart", "Zig", "Haskell", "Perl", "R",
        ] {
            assert!(run_command(language, script).is_some(), "{language}");
        }
        assert_eq!(
            checker("JavaScript", script).map(|it| it.program),
            Some("node")
        );
        assert!(checker("Markdown", script).is_none());
        // A language shows by its logo; one that has none, by its letters.
        assert_eq!(file_icon("Main.RS").logo, Some('\u{ebe6}'));
        assert_eq!(file_icon("index.html").logo, Some('\u{ea67}'));
        assert_eq!(file_icon("Dockerfile").logo, Some('\u{e9c3}'));
        assert_eq!(file_icon("build.yml").logo, Some('\u{ecb5}'));
        assert_eq!(file_icon("a.proto").badge, Some("PB"));
        assert!(file_icon("a.proto").logo.is_none());
        assert_eq!(file_icon("Cargo.toml").glyph, icon::PACKAGE);
        assert_eq!(file_icon("notes").glyph, icon::FILE);
        assert!(file_icon("notes").badge.is_none());
        assert_eq!(folder_icon("src", true).0, icon::FOLDER_OPEN);
    }

    #[test]
    fn the_tasks_of_the_projects_inside_a_project_are_listed_with_its_own() {
        let root = std::env::temp_dir().join(format!("codeeditor-mono-{}", std::process::id()));
        let web = root.join("packages").join("web");
        for folder in [
            &web,
            &root.join("api"),
            &root.join("docs"),
            &root.join("node_modules").join("x"),
        ] {
            std::fs::create_dir_all(folder).expect("folder");
        }
        std::fs::write(root.join("package.json"), r#"{"scripts":{"all":"x"}}"#).expect("file");
        std::fs::write(web.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).expect("file");
        std::fs::write(root.join("api").join("go.mod"), "module api\n").expect("file");
        let inside = root.join("node_modules").join("x").join("package.json");
        std::fs::write(inside, "{}").expect("file");
        // A folder without a project file is none; what tools make is not looked into.
        assert_eq!(projects(&root), ["api", "packages/web"]);
        let found = tasks(&root);
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names[0], "npm: all");
        assert!(names.contains(&"api › go: test ./..."), "{names:?}");
        let dev = found
            .iter()
            .find(|(name, _)| name == "packages/web › npm: dev");
        let command = &dev.expect("the script of the project inside").1;
        assert!(command.contains("\"packages/web\"") && command.contains("npm run dev"));
        let _ = std::fs::remove_dir_all(root);
    }
}
