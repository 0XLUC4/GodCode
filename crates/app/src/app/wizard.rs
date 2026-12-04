//! Starting work: the New Project window, the kinds of file offered in the New File
//! question, and the bar that offers to install the language server a file is missing.

use godcode_core::project::{self, TEMPLATES};

use super::*;

/// The New Project window.
pub(super) struct NewProject {
    selected: usize,
    name: String,
    location: String,
    git: bool,
    setup: bool,
    focus: bool,
    error: Option<String>,
}

/// Where projects go when none was made yet: a `Projects` folder in the home folder.
fn default_location() -> String {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    home.map(|home| Path::new(&home).join("Projects").display().to_string())
        .unwrap_or_default()
}

impl GodApp {
    pub(super) fn open_new_project(&mut self) {
        let location = match self.project_location.is_empty() {
            true => default_location(),
            false => self.project_location.clone(),
        };
        self.new_project = Some(NewProject {
            selected: 0,
            name: "untitled".to_owned(),
            location,
            git: true,
            setup: true,
            focus: true,
            error: None,
        });
    }

    /// The kinds of file offered for a new file, those of the open project first.
    pub(super) fn file_kinds(&self) -> Vec<(&'static str, &'static str)> {
        project::kinds_for(self.index.iter().map(String::as_str))
    }

    /// The language server the file in front lacks, unless the offer was turned down.
    fn server_wanted(&self) -> Option<(&'static str, servers::Known)> {
        let tab = self.tabs.get(self.active)?;
        let language = tab.language.name;
        let known = self.servers.not_installed(language)?;
        let declined = self
            .servers_declined
            .iter()
            .any(|name| name == known.program);
        // A command of a few words runs; "install the Dart SDK" is only told.
        let runnable = !known.install.starts_with("install ");
        (runnable && !declined && !self.servers_later.contains(known.program))
            .then_some((language, known))
    }

    /// The bar over the editor that offers the language server of the file in front.
    pub(super) fn has_server_offer(&self) -> bool {
        self.server_wanted().is_some()
    }

}
