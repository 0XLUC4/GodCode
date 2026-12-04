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

/// A row of a list with the icon of the file `icon` in front.
fn icon_row(ui: &mut Ui, selected: bool, icon: &str, label: &str, height: f32) -> Response {
    let text = format!("      {label}");
    let row = Button::selectable(selected, text)
        .frame_when_inactive(selected)
        .stroke(Stroke::NONE)
        .wrap_mode(egui::TextWrapMode::Truncate)
        .min_size(vec2(ui.available_width(), height));
    let row = ui.add(row);
    let center = pos2(row.rect.min.x + 16.0, row.rect.center().y);
    widgets::paint_file_icon(ui.painter(), center, &tools::file_icon(icon));
    row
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

    pub(super) fn new_project_window(&mut self, ctx: &Context) {
        let Some(mut shown) = self.new_project.take() else {
            return;
        };
        let mut create = false;
        let mut cancel = false;
        let response = Modal::new(Id::new("new-project")).show(ctx, |ui| {
            let palette = Palette::of(ui);
            ui.set_width(780.0);
            ui.heading(with_icon(icon::FOLDER_PLUS, "New project"));
            ui.add_space(8.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(220.0);
                    ScrollArea::vertical()
                        .id_salt("templates")
                        .max_height(420.0)
                        .show(ui, |ui| {
                            let mut group = "";
                            for (index, template) in TEMPLATES.iter().enumerate() {
                                if template.group != group {
                                    group = template.group;
                                    ui.add_space(6.0);
                                    let heading = RichText::new(group.to_uppercase()).size(11.0);
                                    ui.label(heading.color(palette.text_dim));
                                }
                                let picked = shown.selected == index;
                                let row = icon_row(ui, picked, template.icon, template.name, 30.0);
                                if row.clicked() {
                                    shown.selected = index;
                                    shown.error = None;
                                }
                            }
                        });
                });
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.set_width(520.0);
                    let template = &TEMPLATES[shown.selected];
                    ui.label(RichText::new(template.name).size(20.0).strong());
                    ui.label(RichText::new(template.about).color(palette.text_dim));
                    ui.add_space(12.0);
                    ui.label("Name");
                    let name = ui.add(
                        TextEdit::singleline(&mut shown.name)
                            .margin(widgets::FIELD_MARGIN)
                            .desired_width(ui.available_width()),
                    );
                    if std::mem::take(&mut shown.focus) {
                        name.request_focus();
                    }
                    if name.changed() {
                        shown.error = None;
                    }
                    ui.add_space(6.0);
                    ui.label("Location");
                    ui.horizontal(|ui| {
                        let browse = ui.button(with_icon(icon::FOLDER_OPEN, "Browse…"));
                        ui.add(
                            TextEdit::singleline(&mut shown.location)
                                .margin(widgets::FIELD_MARGIN)
                                .desired_width(ui.available_width()),
                        );
                        if browse.clicked()
                            && let Some(folder) =
                                platform::pick_folder(Some(Path::new(&shown.location)))
                        {
                            shown.location = folder.display().to_string();
                        }
                    });
                    let root = Path::new(shown.location.trim()).join(shown.name.trim());
                    let created = format!("Created in {}", root.display());
                    ui.label(RichText::new(created).size(12.0).color(palette.text_dim));
                    ui.add_space(8.0);
                    ui.checkbox(&mut shown.git, "Create a Git repository");
                    if let Some(setup) = template.setup {
                        ui.checkbox(&mut shown.setup, format!("Then run {setup}"));
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("FILES").size(11.0).color(palette.text_dim));
                    let files = project::files(template, &shown.name);
                    ScrollArea::vertical()
                        .id_salt("template-files")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for (path, _) in &files {
                                let file = path.rsplit('/').next().unwrap_or(path);
                                icon_row(ui, false, file, path, 22.0);
                            }
                        });
                    if let Some(error) = &shown.error {
                        ui.add_space(6.0);
                        ui.colored_label(palette.error, error);
                    }
                });
            });
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = RichText::new("Create").color(palette.bg);
                let button = Button::new(label)
                    .fill(palette.accent)
                    .min_size(vec2(96.0, 30.0));
                create |= ui.add(button).clicked();
                cancel = ui.button("Cancel").clicked();
            });
            create |= ui.input(|input| input.key_pressed(Key::Enter));
        });
        if cancel || (response.should_close() && !create) {
            return;
        }
        if !create {
            self.new_project = Some(shown);
            return;
        }
        if let Err(why) = project::check_name(&shown.name) {
            shown.error = Some(why.to_owned());
            self.new_project = Some(shown);
            return;
        }
        let template = &TEMPLATES[shown.selected];
        let root = Path::new(shown.location.trim()).join(shown.name.trim());
        let open = match project::create(&root, template) {
            Ok(open) => open,
            Err(err) => {
                shown.error = Some(err);
                self.new_project = Some(shown);
                return;
            }
        };
        // A project without Git is still a project: it is said, not refused.
        if shown.git
            && let Err(err) = tools::git(&root, &["init", "--quiet"])
        {
            self.toasts.error(format!("Git: {err}"));
        }
        self.project_location = shown.location.trim().to_owned();
        self.open_folder(ctx, root.clone());
        self.open_file(ctx, &open);
        self.toasts
            .success(format!("Created {}", shown.name.trim()));
        if let Some(setup) = template.setup.filter(|_| shown.setup) {
            self.show_terminal(ctx);
            if let Some(terminal) = &mut self.terminal {
                // The terminal may have been started in another folder.
                terminal.send(&format!("cd '{}'", root.display()));
                terminal.send(setup);
            }
        }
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

    pub(super) fn server_offer(&mut self, ui: &mut Ui) {
        let Some((language, known)) = self.server_wanted() else {
            return;
        };
        let palette = Palette::of(ui);
        let installing = self.installing == Some(known.program);
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::LIGHTBULB).color(palette.accent));
            let text = if installing {
                format!(
                    "Installing {} in the terminal. Once it is done:",
                    known.program
                )
            } else {
                format!(
                    "{language} gets completion, errors and go to definition from {}. Install it?",
                    known.program
                )
            };
            ui.label(text);
            if installing {
                if ui.button("Start it").clicked() {
                    self.installing = None;
                    self.servers.retry(known.program);
                    ui.ctx().request_repaint();
                }
            } else if ui
                .button(with_icon(icon::DOWNLOAD_SIMPLE, "Install"))
                .on_hover_text(known.install)
                .clicked()
            {
                self.installing = Some(known.program);
                self.show_terminal(ui.ctx());
                if let Some(terminal) = &mut self.terminal {
                    terminal.send(known.install);
                }
            }
            if ui.button("Not now").clicked() {
                self.servers_later.insert(known.program);
            }
            if ui.button("Don't ask again").clicked() {
                self.servers_declined.push(known.program.to_owned());
            }
        });
    }
}
