//! What the plugins show, and the question asked before one reads the project.

use gpui_kit::*;

use super::super::GodApp;
use super::Frame;
use crate::app::view::Cx;
use crate::ui;

impl GodApp {
    /// A plugin that reads the files of the project is let do it, or not, the first time
    /// one of its commands is run.
    pub(super) fn plugin_consent(&mut self, _window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let (plugin, _) = self.plugin_asked?;
        let Some(name) = self.plugins.get(plugin).map(|loaded| loaded.name().to_owned()) else {
            self.plugin_asked = None;
            return None;
        };
        let refuse = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.plugin_asked = None;
            cx.notify();
        });
        let dismiss = |cx: &mut Cx| {
            let this = cx.entity().downgrade();
            move |_: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    this.plugin_asked = None;
                    cx.notify();
                });
            }
        };
        let said = format!(
            "{name} asks to read the files of the open folder. It cannot write, reach the \
             network, nor read outside the folder or in .git."
        );
        let dialog = ui::dialog("plugin-consent", "Let this plugin read the project?", 420.0, dismiss(cx))
            .child(div().child(said))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .pt_2()
                    .child(ui::primary_button("plugin-allow", "Allow").on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            if let Some((plugin, command)) = this.plugin_asked.take() {
                                this.plugins_allowed.insert(name.clone());
                                let ctx = this.ctx.clone();
                                this.run_plugin(&ctx, plugin, command);
                            }
                            cx.notify();
                        },
                    )))
                    .child(ui::button("plugin-refuse", "Cancel").on_click(refuse)),
            );
        Some(ui::backdrop(dialog, dismiss(cx)).into_any_element())
    }

    /// What a command of a plugin gave to show.
    pub(super) fn plugin_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let (title, said) = self.plugin_shown.as_ref()?;
        let frame = Frame::new("plugin-window", title.clone(), 760.0, 480.0).fill();
        let mut said = said.clone();
        let id = crate::lite::Id::new("plugin-said");
        // Selectable, so that what it said can be copied; written again each frame, so
        // it cannot be changed.
        let state = self.fields.bind_area(
            id,
            &mut said,
            window,
            cx,
            |state| state,
            |app| &mut app.fields,
        );
        let body = ui::textarea(&state)
            .readonly(true)
            .h_full()
            .font_family(ui::code_font(cx));
        Some(self.floating(frame, body, |app| app.plugin_shown = None, window, cx))
    }
}
