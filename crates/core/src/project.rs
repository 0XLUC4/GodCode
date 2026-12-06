//! New projects and new files: the templates a project starts from, the kinds of file
//! offered when one is created, and the first lines each kind starts with.

use std::path::{Path, PathBuf};

/// A project to start from.
pub struct Template {
    pub name: &'static str,
    /// The heading it is listed under.
    pub group: &'static str,
    /// A file name whose icon stands for the template.
    pub icon: &'static str,
    pub about: &'static str,
    /// Its files as (path, content). `{{name}}` becomes the package name, `{{snake}}` the
    /// same with underscores.
    pub files: &'static [(&'static str, &'static str)],
    /// The file opened once it is written.
    pub open: &'static str,
    /// The command that fetches what it depends on, run once it is written.
    pub setup: Option<&'static str>,
}

const NODE_IGNORE: &str = "node_modules/\ndist/\n.env\n";

pub const TEMPLATES: &[Template] = &[
    Template {
        name: "Empty project",
        group: "General",
        icon: "README.md",
        about: "A folder with a README, nothing else.",
        files: &[("README.md", "# {{name}}\n")],
        open: "README.md",
        setup: None,
    },
    Template {
        name: "Web page",
        group: "Web",
        icon: "index.html",
        about: "HTML, CSS and JavaScript with no build step. Open the live preview to see it.",
        files: &[
            (
                "index.html",
                r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{{name}}</title>
  <link rel="stylesheet" href="style.css">
</head>
<body>
  <h1>{{name}}</h1>
  <script src="main.js"></script>
</body>
</html>
"#,
            ),
            (
                "style.css",
                "body {\n  font-family: system-ui, sans-serif;\n  margin: 2rem;\n}\n",
            ),
            ("main.js", "console.log(\"ready\");\n"),
        ],
        open: "index.html",
        setup: None,
    },
    Template {
        name: "React + Vite",
        group: "Web",
        icon: "App.tsx",
        about: "A React app in TypeScript, served by Vite with instant reload.",
        files: &[
            (
                "package.json",
                r#"{
  "name": "{{name}}",
  "private": true,
  "version": "0.1.0",
  "type": "module",
  "scripts": {
    "dev": "vite",
    "build": "tsc -b && vite build",
    "preview": "vite preview"
  },
  "dependencies": {
    "react": "^19.0.0",
    "react-dom": "^19.0.0"
  },
  "devDependencies": {
    "@types/react": "^19.0.0",
    "@types/react-dom": "^19.0.0",
    "@vitejs/plugin-react": "^5.0.0",
    "typescript": "^5.6.0",
    "vite": "^7.0.0"
  }
}
"#,
            ),
            (
                "vite.config.ts",
                "import { defineConfig } from \"vite\";\nimport react from \"@vitejs/plugin-react\";\n\nexport default defineConfig({\n  plugins: [react()],\n});\n",
            ),
            (
                "tsconfig.json",
                r#"{
  "compilerOptions": {
    "target": "ES2022",
    "lib": ["ES2022", "DOM", "DOM.Iterable"],
    "module": "ESNext",
    "moduleResolution": "bundler",
    "jsx": "react-jsx",
    "strict": true,
    "noEmit": true,
    "skipLibCheck": true
  },
  "include": ["src"]
}
"#,
            ),
            (
                "index.html",
                r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{{name}}</title>
</head>
<body>
  <div id="root"></div>
  <script type="module" src="/src/main.tsx"></script>
</body>
</html>
"#,
            ),
            (
                "src/main.tsx",
                r#"import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import "./index.css";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
"#,
            ),
            (
                "src/App.tsx",
                r#"import { useState } from "react";

export default function App() {
  const [count, setCount] = useState(0);
  return (
    <main>
      <h1>{{name}}</h1>
      <button type="button" onClick={() => setCount(count + 1)}>
        Clicked {count} times
      </button>
    </main>
  );
}
"#,
            ),
            (
                "src/index.css",
                "body {\n  font-family: system-ui, sans-serif;\n  margin: 2rem;\n}\n",
            ),
            (".gitignore", NODE_IGNORE),
        ],
        open: "src/App.tsx",
        setup: Some("npm install"),
    },
    Template {
        name: "Node.js",
        group: "Web",
        icon: "index.ts",
        about: "A TypeScript program for Node, run with tsx, tested with Vitest.",
        files: &[
            (
                "package.json",
                r#"{
  "name": "{{name}}",
  "version": "0.1.0",
  "type": "module",
  "scripts": {
    "start": "tsx src/index.ts",
    "test": "vitest run"
  },
  "devDependencies": {
    "tsx": "^4.0.0",
    "typescript": "^5.6.0",
    "vitest": "^3.0.0"
  }
}
"#,
            ),
            (
                "tsconfig.json",
                "{\n  \"compilerOptions\": {\n    \"strict\": true,\n    \"module\": \"NodeNext\",\n    \"target\": \"ES2022\"\n  },\n  \"include\": [\"src\"]\n}\n",
            ),
            (
                "src/index.ts",
                "export function greet(who: string): string {\n  return `Hello ${who}`;\n}\n\nconsole.log(greet(\"world\"));\n",
            ),
            (".gitignore", NODE_IGNORE),
        ],
        open: "src/index.ts",
        setup: Some("npm install"),
    },
    Template {
        name: "Python",
        group: "Python",
        icon: "main.py",
        about: "A Python program with a pyproject.toml and a pytest test.",
        files: &[
            (
                "pyproject.toml",
                "[project]\nname = \"{{name}}\"\nversion = \"0.1.0\"\nrequires-python = \">=3.10\"\n\n[tool.pytest.ini_options]\npythonpath = [\".\"]\n",
            ),
            (
                "main.py",
                "def main() -> None:\n    print(\"Hello\")\n\n\nif __name__ == \"__main__\":\n    main()\n",
            ),
            (
                "test_main.py",
                "from main import main\n\n\ndef test_main() -> None:\n    main()\n",
            ),
            (".gitignore", "__pycache__/\n.venv/\n*.pyc\n"),
        ],
        open: "main.py",
        setup: None,
    },
    Template {
        name: "FastAPI",
        group: "Python",
        icon: "app.py",
        about: "A web API in Python. Start it with: uvicorn main:app --reload",
        files: &[
            ("requirements.txt", "fastapi\nuvicorn[standard]\n"),
            (
                "main.py",
                r#"from fastapi import FastAPI

app = FastAPI(title="{{name}}")


@app.get("/")
def root() -> dict[str, str]:
    return {"message": "Hello"}
"#,
            ),
            (".gitignore", "__pycache__/\n.venv/\n*.pyc\n"),
        ],
        open: "main.py",
        setup: Some("pip install -r requirements.txt"),
    },
    Template {
        name: "Rust program",
        group: "Rust",
        icon: "main.rs",
        about: "A Rust binary built with Cargo.",
        files: &[
            (
                "Cargo.toml",
                "[package]\nname = \"{{name}}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n",
            ),
            ("src/main.rs", "fn main() {\n    println!(\"Hello\");\n}\n"),
            (".gitignore", "/target\n"),
        ],
        open: "src/main.rs",
        setup: None,
    },
    Template {
        name: "Rust library",
        group: "Rust",
        icon: "lib.rs",
        about: "A Rust crate other programs use, with a test.",
        files: &[
            (
                "Cargo.toml",
                "[package]\nname = \"{{name}}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n",
            ),
            (
                "src/lib.rs",
                r#"/// The sum of `left` and `right`.
pub fn add(left: u64, right: u64) -> u64 {
    left + right
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds() {
        assert_eq!(add(2, 2), 4);
    }
}
"#,
            ),
            (".gitignore", "/target\n"),
        ],
        open: "src/lib.rs",
        setup: None,
    },
    Template {
        name: "Go",
        group: "Systems",
        icon: "main.go",
        about: "A Go module with one program.",
        files: &[
            ("go.mod", "module {{name}}\n\ngo 1.22\n"),
            (
                "main.go",
                "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Println(\"Hello\")\n}\n",
            ),
        ],
        open: "main.go",
        setup: None,
    },
    Template {
        name: "C",
        group: "Systems",
        icon: "main.c",
        about: "A C program built with make.",
        files: &[
            (
                "Makefile",
                "CFLAGS = -Wall -Wextra -O2\n\n{{name}}: main.c\n\t$(CC) $(CFLAGS) -o $@ main.c\n\nclean:\n\trm -f {{name}}\n",
            ),
            (
                "main.c",
                "#include <stdio.h>\n\nint main(void) {\n    printf(\"Hello\\n\");\n    return 0;\n}\n",
            ),
            (".gitignore", "{{name}}\n*.o\n*.exe\n"),
        ],
        open: "main.c",
        setup: None,
    },
    Template {
        name: "C++",
        group: "Systems",
        icon: "main.cpp",
        about: "A C++20 program built with CMake.",
        files: &[
            (
                "CMakeLists.txt",
                "cmake_minimum_required(VERSION 3.20)\nproject({{snake}} CXX)\n\nset(CMAKE_CXX_STANDARD 20)\nset(CMAKE_CXX_STANDARD_REQUIRED ON)\nset(CMAKE_EXPORT_COMPILE_COMMANDS ON)\n\nadd_executable({{snake}} src/main.cpp)\n",
            ),
            (
                "src/main.cpp",
                "#include <iostream>\n\nint main() {\n    std::cout << \"Hello\\n\";\n    return 0;\n}\n",
            ),
            (".gitignore", "build/\n"),
        ],
        open: "src/main.cpp",
        setup: None,
    },
    Template {
        name: "Java",
        group: "JVM and .NET",
        icon: "Main.java",
        about: "A Java 21 program built with Maven.",
        files: &[
            (
                "pom.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0"
         xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
         xsi:schemaLocation="http://maven.apache.org/POM/4.0.0 https://maven.apache.org/xsd/maven-4.0.0.xsd">
  <modelVersion>4.0.0</modelVersion>
  <groupId>app</groupId>
  <artifactId>{{name}}</artifactId>
  <version>0.1.0</version>
  <properties>
    <maven.compiler.release>21</maven.compiler.release>
    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
  </properties>
</project>
"#,
            ),
            (
                "src/main/java/app/Main.java",
                "package app;\n\npublic class Main {\n    public static void main(String[] args) {\n        System.out.println(\"Hello\");\n    }\n}\n",
            ),
            (".gitignore", "target/\n"),
        ],
        open: "src/main/java/app/Main.java",
        setup: None,
    },
    Template {
        name: "C# console",
        group: "JVM and .NET",
        icon: "Program.cs",
        about: "A .NET console program. Run it with: dotnet run",
        files: &[
            (
                "{{name}}.csproj",
                r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net8.0</TargetFramework>
    <Nullable>enable</Nullable>
    <ImplicitUsings>enable</ImplicitUsings>
  </PropertyGroup>
</Project>
"#,
            ),
            ("Program.cs", "Console.WriteLine(\"Hello\");\n"),
            (".gitignore", "bin/\nobj/\n"),
        ],
        open: "Program.cs",
        setup: None,
    },
];

/// `name` as a package name: lowercase letters, digits and dashes.
pub fn package_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    match out.chars().next() {
        None => "app".to_owned(),
        Some(first) if first.is_ascii_digit() => format!("app-{out}"),
        Some(_) => out.to_owned(),
    }
}

/// Why `name` cannot be the name of a folder, if it cannot.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name");
    }
    if name == "." || name == ".." || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
    {
        return Err("A name cannot hold < > : \" / \\ | ? *");
    }
    Ok(())
}

/// The files of `template` for a project called `name`, as (path, content).
pub fn files(template: &Template, name: &str) -> Vec<(String, String)> {
    let package = package_name(name);
    let snake = package.replace('-', "_");
    let fill = |text: &str| {
        text.replace("{{name}}", &package)
            .replace("{{snake}}", &snake)
    };
    template
        .files
        .iter()
        .map(|(path, content)| (fill(path), fill(content)))
        .collect()
}

/// Write `template` into the new folder `root`, named after its last part. Returns the
/// file to open. A folder that already holds something is left alone.
pub fn create(root: &Path, template: &Template) -> Result<PathBuf, String> {
    let name = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    check_name(&name).map_err(str::to_owned)?;
    let taken = std::fs::read_dir(root).is_ok_and(|mut entries| entries.next().is_some());
    if taken {
        return Err(format!(
            "{} already exists and is not empty",
            root.display()
        ));
    }
    for (path, content) in files(template, &name) {
        let file = root.join(&path);
        let written = file.parent().map_or(Ok(()), std::fs::create_dir_all);
        written
            .and_then(|()| std::fs::write(&file, content))
            .map_err(|err| format!("Cannot write {path}: {err}"))?;
    }
    let package = package_name(&name);
    Ok(root.join(template.open.replace("{{name}}", &package)))
}

/// The kinds of file offered when one is created: extension, then what it is.
pub const FILE_KINDS: &[(&str, &str)] = &[
    ("rs", "Rust"),
    ("py", "Python"),
    ("ts", "TypeScript"),
    ("tsx", "React (TS)"),
    ("js", "JavaScript"),
    ("jsx", "React (JS)"),
    ("html", "HTML"),
    ("css", "CSS"),
    ("scss", "Sass"),
    ("vue", "Vue"),
    ("svelte", "Svelte"),
    ("json", "JSON"),
    ("md", "Markdown"),
    ("go", "Go"),
    ("java", "Java"),
    ("kt", "Kotlin"),
    ("cs", "C#"),
    ("c", "C"),
    ("h", "C header"),
    ("cpp", "C++"),
    ("hpp", "C++ header"),
    ("php", "PHP"),
    ("rb", "Ruby"),
    ("swift", "Swift"),
    ("dart", "Dart"),
    ("lua", "Lua"),
    ("zig", "Zig"),
    ("sql", "SQL"),
    ("sh", "Shell"),
    ("ps1", "PowerShell"),
    ("yaml", "YAML"),
    ("toml", "TOML"),
    ("http", "HTTP requests"),
    ("txt", "Text"),
];

/// [`FILE_KINDS`], those most found in `files` first.
pub fn kinds_for<'a>(
    files: impl IntoIterator<Item = &'a str>,
) -> Vec<(&'static str, &'static str)> {
    let mut counts = vec![0usize; FILE_KINDS.len()];
    for file in files {
        let Some((_, extension)) = file.rsplit_once('.') else {
            continue;
        };
        let extension = extension.to_ascii_lowercase();
        if let Some(index) = FILE_KINDS.iter().position(|(kind, _)| *kind == extension) {
            counts[index] += 1;
        }
    }
    let mut order: Vec<usize> = (0..FILE_KINDS.len()).collect();
    // Stable: kinds found as often keep the order of the list.
    order.sort_by_key(|index| std::cmp::Reverse(counts[*index]));
    order.into_iter().map(|index| FILE_KINDS[index]).collect()
}

/// `name` with its extension made `extension`.
pub fn with_extension(name: &str, extension: &str) -> String {
    let name = name.trim();
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    };
    format!("{stem}.{extension}")
}

/// What a new file called `name` starts with: a page, a class or a component named after
/// it where its language has one, nothing otherwise.
pub fn starter(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let Some((stem, extension)) = file.rsplit_once('.') else {
        return String::new();
    };
    // Classes and components are named like types.
    let mut type_name: String = stem
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or(String::new(), |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect();
    if type_name.is_empty() || type_name.starts_with(|ch: char| ch.is_ascii_digit()) {
        type_name.insert_str(0, "New");
    }
    match extension.to_ascii_lowercase().as_str() {
        "html" | "htm" => format!(
            "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <title>{stem}</title>\n</head>\n<body>\n\n</body>\n</html>\n"
        ),
        "java" => format!("public class {type_name} {{\n\n}}\n"),
        "kt" => format!("class {type_name} {{\n\n}}\n"),
        "cs" => format!("public class {type_name}\n{{\n\n}}\n"),
        "swift" => format!("struct {type_name} {{\n\n}}\n"),
        "tsx" | "jsx" => format!(
            "export default function {type_name}() {{\n  return <div>{type_name}</div>;\n}}\n"
        ),
        "vue" => "<script setup lang=\"ts\">\n</script>\n\n<template>\n  <div></div>\n</template>\n\n<style scoped>\n</style>\n".to_owned(),
        "svelte" => "<script lang=\"ts\">\n</script>\n\n<div></div>\n\n<style>\n</style>\n".to_owned(),
        "h" | "hpp" => {
            let guard: String = format!("{stem}_{extension}")
                .chars()
                .map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_uppercase() } else { '_' })
                .collect();
            format!("#ifndef {guard}\n#define {guard}\n\n#endif\n")
        }
        "sh" | "bash" => "#!/usr/bin/env bash\nset -euo pipefail\n\n".to_owned(),
        "py" if stem.starts_with("test_") => "def test_it() -> None:\n    assert True\n".to_owned(),
        "md" => format!("# {stem}\n"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names() {
        assert_eq!(package_name("My Cool App!"), "my-cool-app");
        assert_eq!(package_name("  "), "app");
        assert_eq!(package_name("2048"), "app-2048");
    }

    #[test]
    fn names_are_checked() {
        assert!(check_name("demo").is_ok());
        assert!(check_name("").is_err());
        assert!(check_name("a/b").is_err());
        assert!(check_name("..").is_err());
    }

    #[test]
    fn every_template_opens_one_of_its_files() {
        for template in TEMPLATES {
            let files = files(template, "Demo App");
            assert!(
                files.iter().any(|(path, _)| *path == template.open),
                "{} opens a file it does not write",
                template.name
            );
            let filled = |text: &String| !text.contains("{{name}}") && !text.contains("{{snake}}");
            assert!(
                files
                    .iter()
                    .all(|(path, text)| filled(path) && filled(text))
            );
        }
    }

    #[test]
    fn creates_a_project_once() {
        let root = std::env::temp_dir().join(format!("codeeditor-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let rust = TEMPLATES.iter().find(|t| t.name == "Rust program").unwrap();
        let open = create(&root, rust).unwrap();
        assert!(open.ends_with("src/main.rs"));
        let package = package_name(&root.file_name().unwrap().to_string_lossy());
        let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
        assert!(manifest.contains(&format!("name = \"{package}\"")));
        assert!(
            create(&root, rust).is_err(),
            "a folder with files is left alone"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn kinds_of_the_project_come_first() {
        let kinds = kinds_for(["a.go", "b.go", "c.md", "d"]);
        assert_eq!(kinds[0].0, "go");
        assert_eq!(kinds[1].0, "md");
        assert_eq!(kinds[2].0, "rs");
        assert_eq!(kinds.len(), FILE_KINDS.len());
    }

    #[test]
    fn extensions_are_swapped() {
        assert_eq!(with_extension("main", "rs"), "main.rs");
        assert_eq!(with_extension("main.py", "rs"), "main.rs");
        assert_eq!(with_extension(".env", "rs"), ".env.rs");
    }

    #[test]
    fn starters() {
        assert_eq!(
            starter("src/user_card.java"),
            "public class UserCard {\n\n}\n"
        );
        assert!(starter("Button.tsx").contains("function Button()"));
        assert!(starter("about.html").contains("<title>about</title>"));
        assert_eq!(
            starter("my-util.h"),
            "#ifndef MY_UTIL_H\n#define MY_UTIL_H\n\n#endif\n"
        );
        assert_eq!(starter("main.rs"), "");
        assert_eq!(starter("Makefile"), "");
    }
}
