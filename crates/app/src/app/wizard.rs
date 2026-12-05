//! Starting work: the New Project window, the kinds of file offered in the New File
//! question, and the bar that offers to install the language server a file is missing.

use godcode_core::project::{self, TEMPLATES};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

use super::view::Cx;
use super::windows::{checkbox, error};
use super::*;
use crate::ui::{self, pal};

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

/// The icon of the file `name`: the logo of its language in its colour, a letter badge
/// for a language without one, or a filled glyph.
fn file_icon(name: &str) -> Div {
    let found = tools::file_icon(name);
    let color = ui::hsla(found.color);
    let place = div().flex().flex_none().w(px(20.0)).justify_center().items_center();
    if let Some(logo) = found.logo {
        return place.child(
            div()
                .font_family(ui::LOGOS)
                .text_size(px(15.0))
                .text_color(color)
                .child(logo.to_string()),
        );
    }
    let Some(label) = found.badge else {
        return place.child(ui::icon_filled(found.glyph).text_size(px(16.0)).text_color(color));
    };
    let [red, green, blue, _] = found.color.to_array();
    let light = u32::from(red) * 299 + u32::from(green) * 587 + u32::from(blue) * 114 > 150_000;
    let ink = match light {
        true => Color32::from_rgb(0x14, 0x16, 0x1A),
        false => Color32::WHITE,
    };
    let size = if label.len() > 1 { 9.0 } else { 10.5 };
    place.child(
        div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(17.0))
            .h(px(15.0))
            .rounded(px(3.0))
            .bg(color)
            .text_color(ui::hsla(ink))
            .text_size(px(size))
            .font_weight(FontWeight::BOLD)
            .child(label),
    )
}

/// A row of a list with the icon of the file `icon` in front.
fn icon_row(id: impl Into<gpui_kit::ElementId>, selected: bool, icon: &str, label: &str, height: f32) -> Stateful<Div> {
    ui::list_row(id, selected)
        .h(px(height))
        .rounded(px(6.0))
        .child(file_icon(icon))
        .child(div().min_w_0().truncate().child(label.to_owned()))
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

    pub(super) fn server_offer_bar(&mut self, cx: &mut Cx) -> AnyElement {
        let Some((language, known)) = self.server_wanted() else {
            return div().into_any_element();
        };
        let p = pal();
        let program = known.program;
        let installing = self.installing == Some(program);
        let text = match installing {
            true => format!("Installing {program} in the terminal. Once it is done:"),
            false => format!(
                "{language} gets completion, errors and go to definition from {program}. Install it?"
            ),
        };
        let act = if installing {
            ui::button("server-start", "Start it").on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.installing = None;
                    this.servers.retry(program);
                    cx.notify();
                },
            ))
        } else {
            let install = known.install;
            ui::icon_text_button("server-install", icon::DOWNLOAD_SIMPLE, "Install")
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(install).build(window, cx)
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.installing = Some(program);
                    let ctx = this.ctx.clone();
                    this.show_terminal(&ctx);
                    if let Some(terminal) = &mut this.terminal {
                        terminal.send(install);
                    }
                    cx.notify();
                }))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .bg(p.surface)
            .border_b_1()
            .border_color(p.border)
            .child(ui::icon(icon::LIGHTBULB).text_color(p.accent))
            .child(div().min_w_0().truncate().child(text))
            .child(act)
            .child(ui::button("server-later", "Not now").on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.servers_later.insert(program);
                    cx.notify();
                },
            )))
            .child(ui::button("server-never", "Don't ask again").on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.servers_declined.push(program.to_owned());
                    cx.notify();
                },
            )))
            .into_any_element()
    }

    pub(super) fn new_project_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let shown = self.new_project.as_mut()?;
        let named = shown.name.clone();
        let name_id = Id::new("new-project-name");
        let location_id = Id::new("new-project-location");
        let name = self.fields.bind(name_id, &mut shown.name, window, cx, |state| state, |app| &mut app.fields);
        let location = self.fields.bind(
            location_id,
            &mut shown.location,
            window,
            cx,
            |state| state,
            |app| &mut app.fields,
        );
        if shown.name != named {
            shown.error = None;
        }
        if std::mem::take(&mut shown.focus) {
            self.fields.focus(name_id, window, cx);
        }
        let entered = self.fields.news(name_id).entered | self.fields.news(location_id).entered;
        if entered {
            self.create_project();
        }
        let shown = self.new_project.as_ref()?;
        let mut templates = div()
            .id("templates")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(220.0))
            .max_h(px(420.0))
            .overflow_y_scroll();
        let mut group = "";
        for (index, template) in TEMPLATES.iter().enumerate() {
            if template.group != group {
                group = template.group;
                templates = templates.child(ui::heading(group.to_uppercase()).pt_2().pb_1());
            }
            let row = icon_row(("template", index), shown.selected == index, template.icon, template.name, 30.0)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(shown) = &mut this.new_project {
                        shown.selected = index;
                        shown.error = None;
                    }
                    cx.notify();
                }));
            templates = templates.child(row);
        }
        let template = &TEMPLATES[shown.selected];
        let root = Path::new(shown.location.trim()).join(shown.name.trim());
        let browse = cx.listener(|this, _: &ClickEvent, _, cx| {
            let Some(shown) = &mut this.new_project else {
                return;
            };
            if let Some(folder) = platform::pick_folder(Some(Path::new(&shown.location))) {
                shown.location = folder.display().to_string();
            }
            cx.notify();
        });
        let toggle = |id: &'static str, label: String, on: bool, set: fn(&mut NewProject, bool)| {
            checkbox(id, label, on, cx.listener(move |this, checked: &bool, _, cx| {
                if let Some(shown) = &mut this.new_project {
                    set(shown, *checked);
                }
                cx.notify();
            }))
        };
        let files = project::files(template, &shown.name);
        let listed = files.iter().enumerate().map(|(index, (path, _))| {
            let file = path.rsplit('/').next().unwrap_or(path);
            icon_row(("template-file", index), false, file, path, 22.0).cursor_default()
        });
        let details = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(div().text_size(px(20.0)).font_weight(FontWeight::BOLD).child(template.name))
            .child(ui::dim(template.about))
            .child(div().pt_3().child("Name"))
            .child(ui::input(&name))
            .child(div().pt_2().child("Location"))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(ui::icon_text_button("new-project-browse", icon::FOLDER_OPEN, "Browse…").on_click(browse))
                    .child(div().flex_1().child(ui::input(&location))),
            )
            .child(ui::dim(format!("Created in {}", root.display())).text_xs())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_2()
                    .child(toggle("new-project-git", "Create a Git repository".to_owned(), shown.git, |shown, on| {
                        shown.git = on
                    }))
                    .when_some(template.setup, |column, setup| {
                        column.child(toggle("new-project-setup", format!("Then run {setup}"), shown.setup, |shown, on| {
                            shown.setup = on
                        }))
                    }),
            )
            .child(ui::heading("FILES").pt_2())
            .child(
                div()
                    .id("template-files")
                    .flex()
                    .flex_col()
                    .max_h(px(150.0))
                    .overflow_y_scroll()
                    .children(listed),
            )
            .when_some(shown.error.clone(), |details, err| details.child(error(err).pt_1()));
        let dismiss = |cx: &mut Cx| {
            let this = cx.entity().downgrade();
            move |_: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    this.new_project = None;
                    cx.notify();
                });
            }
        };
        let dialog = ui::dialog("new-project", "", 780.0, dismiss(cx))
            .child(ui::with_icon(icon::FOLDER_PLUS, "New project").text_lg().font_weight(FontWeight::SEMIBOLD))
            .child(div().flex().gap_4().child(templates).child(details))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::button("new-project-cancel", "Cancel").on_click(cx.listener(
                        |this, _: &ClickEvent, _, cx| {
                            this.new_project = None;
                            cx.notify();
                        },
                    )))
                    .child(ui::primary_button("new-project-create", "Create").w(px(96.0)).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.create_project();
                            cx.notify();
                        }),
                    )),
            );
        Some(ui::backdrop(dialog, dismiss(cx)).into_any_element())
    }

    /// Write the project chosen, open it, and run what sets it up.
    fn create_project(&mut self) {
        let Some(shown) = &mut self.new_project else {
            return;
        };
        if let Err(why) = project::check_name(&shown.name) {
            shown.error = Some(why.to_owned());
            return;
        }
        let template = &TEMPLATES[shown.selected];
        let root = Path::new(shown.location.trim()).join(shown.name.trim());
        let open = match project::create(&root, template) {
            Ok(open) => open,
            Err(err) => {
                shown.error = Some(err);
                return;
            }
        };
        let Some(shown) = self.new_project.take() else {
            return;
        };
        // A project without Git is still a project: it is said, not refused.
        if shown.git
            && let Err(err) = tools::git(&root, &["init", "--quiet"])
        {
            self.toasts.error(format!("Git: {err}"));
        }
        let ctx = self.ctx.clone();
        self.project_location = shown.location.trim().to_owned();
        self.open_folder(&ctx, root.clone());
        self.open_file(&ctx, &open);
        self.toasts.success(format!("Created {}", shown.name.trim()));
        if let Some(setup) = template.setup.filter(|_| shown.setup) {
            self.show_terminal(&ctx);
            if let Some(terminal) = &mut self.terminal {
                // The terminal may have been started in another folder.
                terminal.send(&format!("cd '{}'", root.display()));
                terminal.send(setup);
            }
        }
    }
}
