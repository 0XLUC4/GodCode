//! The windows over data: the containers and images of Docker, a PostgreSQL server, and
//! a SQLite file.

use std::ops::Range;
use std::sync::mpsc::Receiver;

use codeeditor_core::docker::{self, Action};
use codeeditor_core::sqlite::Value;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::{DATABASE_ANSWER, DATABASE_CELL, DATABASE_PAGE, GodApp, PostgresAsk, PostgresSaid};
use super::{Frame, enabled, error, grid, spinner};
use crate::app::view::Cx;
use crate::icon;
use crate::lite::Id;
use crate::ui::{self, pal};

/// Widest a column of a table gets, in chars: longer values are cut.
const COLUMN_CHARS: usize = 48;
/// Rows of a table looked at to size its columns.
const SIZED_ROWS: usize = 100;
const ROW_HEIGHT: f32 = 22.0;

/// One value of a table: its text, and whether it is NULL.
type Cell = (String, bool);

/// `value` on one line, and not all of a long one.
fn one_line(value: &str) -> String {
    let mut shown: String = value
        .chars()
        .take(DATABASE_CELL)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    if shown.len() < value.len() {
        shown.push('…');
    }
    shown
}

/// The values of a row a PostgreSQL server answered; `None` is NULL.
fn postgres_cells(row: &[Option<String>]) -> Vec<Cell> {
    row.iter()
        .map(|value| match value {
            Some(value) => (one_line(value), false),
            None => ("NULL".to_owned(), true),
        })
        .collect()
}

/// The values of a row of a SQLite file.
fn sqlite_cells(row: &[Value]) -> Vec<Cell> {
    row.iter()
        .map(|value| (one_line(&value.to_string()), matches!(value, Value::Null)))
        .collect()
}

/// The width of each column of a table, from its name and its first values.
fn column_widths(columns: &[String], rows: impl Iterator<Item = Vec<Cell>>) -> Vec<f32> {
    let mut chars: Vec<usize> = columns.iter().map(|name| name.chars().count()).collect();
    for row in rows.take(SIZED_ROWS) {
        for (width, (text, _)) in chars.iter_mut().zip(row) {
            *width = (*width).max(text.chars().count());
        }
    }
    // The code font is about six tenths as wide as it is tall.
    let char_width = 13.0 * 0.6;
    chars
        .into_iter()
        .map(|count| count.clamp(4, COLUMN_CHARS) as f32 * char_width + 16.0)
        .collect()
}

/// A table of many rows: only those in view are laid out. `row` reads a row from the app.
fn rows_table(
    id: &'static str,
    columns: Vec<String>,
    widths: Vec<f32>,
    count: usize,
    row: fn(&GodApp, usize) -> Option<Vec<Cell>>,
    cx: &mut Cx,
) -> impl IntoElement {
    let p = pal();
    let font = ui::code_font(cx);
    let total: f32 = widths.iter().sum();
    let header = div()
        .flex()
        .flex_none()
        .h(px(ROW_HEIGHT))
        .border_b_1()
        .border_color(p.border)
        .font_weight(FontWeight::SEMIBOLD)
        .children(columns.into_iter().zip(&widths).map(|(name, width)| {
            div().w(px(*width)).px_2().truncate().child(name)
        }));
    let rows = uniform_list(
        id,
        count,
        cx.processor(move |this, range: Range<usize>, _, _| {
            let p = pal();
            range
                .filter_map(|index| Some((index, row(this, index)?)))
                .map(|(index, cells)| {
                    div()
                        .flex()
                        .h(px(ROW_HEIGHT))
                        .items_center()
                        .when(index % 2 == 1, |row| row.bg(ui::alpha(p.hover, 0.5)))
                        .children(cells.into_iter().zip(&widths).map(|((text, null), width)| {
                            div()
                                .w(px(*width))
                                .px_2()
                                .truncate()
                                .when(null, |cell| cell.text_color(p.text_dim))
                                .child(text)
                        }))
                })
                .collect()
        }),
    )
    .flex_1();
    div()
        .id(SharedString::from(format!("{id}-scroll")))
        .flex()
        .flex_1()
        .min_h_0()
        .overflow_x_scroll()
        .font_family(font)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(total.max(200.0)))
                .h_full()
                .child(header)
                .child(rows),
        )
}

impl GodApp {
    // ------------------------------------------------------------ Docker

    /// The containers and the images of Docker: start, stop, restart, read the logs.
    pub(super) fn docker_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let shown = self.docker.as_mut()?;
        if let Some(Ok((done, containers, images))) = shown.asking.as_ref().map(Receiver::try_recv) {
            shown.asking = None;
            shown.containers = docker::containers(&containers);
            shown.images = docker::images(&images);
            // Nothing listed: what docker printed says why (it is not running, not there).
            let nothing = shown.containers.is_empty() && shown.images.is_empty();
            shown.said = match nothing {
                true => format!("{done}{containers}").trim().to_owned(),
                false => done.trim().to_owned(),
            };
        }
        let p = pal();
        let idle = shown.asking.is_none();
        let mut body = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    ui::button("docker-refresh", "Refresh").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        let ctx = this.ctx.clone();
                        this.ask_docker(&ctx, None);
                        cx.notify();
                    })),
                )
                .when(!idle, |row| row.child(spinner())),
        );
        if !shown.said.is_empty() {
            body = body.child(ui::dim(shown.said.clone()));
        }
        if !shown.services.is_empty() {
            let offered = [
                ("Up", "docker compose up -d"),
                ("Stop", "docker compose stop"),
                ("Logs", "docker compose logs --tail 200 -f"),
            ];
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Compose"))
                    .child(div().flex_1().min_w_0().truncate().child(shown.services.join(", ")))
                    .children(offered.into_iter().map(|(label, command)| {
                        let button = ui::button(SharedString::from(format!("compose-{label}")), label);
                        enabled(button, idle).when(idle, |button| {
                            button.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.docker_compose(command);
                                cx.notify();
                            }))
                        })
                    })),
            );
        }
        let containers: Vec<Vec<AnyElement>> = shown
            .containers
            .iter()
            .map(|container| {
                let (state, ink) = match container.running {
                    true => ("running", p.success),
                    false => ("stopped", p.text_dim),
                };
                let offered: &[(&str, Action)] = match container.running {
                    true => &[
                        ("Stop", Action::Stop),
                        ("Restart", Action::Restart),
                        ("Logs", Action::Logs),
                        ("Shell", Action::Shell),
                    ],
                    false => &[("Start", Action::Start), ("Logs", Action::Logs)],
                };
                let buttons = offered.iter().map(|&(label, action)| {
                    let id = container.id.clone();
                    let button = ui::button(SharedString::from(format!("docker-{label}-{id}")), label);
                    enabled(button, idle).when(idle, |button| {
                        button.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.docker_act(action, &id);
                            cx.notify();
                        }))
                    })
                });
                vec![
                    div().text_color(ink).child(state).into_any_element(),
                    div().child(container.name.clone()).into_any_element(),
                    div().child(container.image.clone()).into_any_element(),
                    div().child(container.status.clone()).into_any_element(),
                    div().child(container.ports.clone()).into_any_element(),
                    div().flex().gap_1().children(buttons).into_any_element(),
                ]
            })
            .collect();
        let images: Vec<Vec<AnyElement>> = shown
            .images
            .iter()
            .map(|image| {
                [&image.name, &image.size, &image.created]
                    .map(|text| div().child(text.clone()).into_any_element())
                    .into()
            })
            .collect();
        let title = |text: String| div().pt_2().font_weight(FontWeight::SEMIBOLD).child(text);
        body = body.child(
            div()
                .id("docker-lists")
                .flex()
                .flex_col()
                .gap_1()
                .overflow_x_scroll()
                .child(title(format!("Containers ({})", shown.containers.len())))
                .child(grid(6, None, containers))
                .child(title(format!("Images ({})", shown.images.len())))
                .child(grid(3, None, images)),
        );
        let frame = Frame::new("docker-window", "Docker", 980.0, 600.0).glyph(icon::PACKAGE);
        Some(self.floating(frame, body, |app| app.docker = None, window, cx))
    }

    /// Do what is asked of the services of the compose file of the folder, all together.
    fn docker_compose(&mut self, command: &'static str) {
        let ctx = self.ctx.clone();
        // The logs go on as long as the services run: they are for the terminal.
        if command.contains(" logs ") {
            self.docker = None;
            self.run_task(&ctx, command.to_owned());
        } else {
            self.ask_docker(&ctx, Some(command.to_owned()));
        }
    }

    /// Do `action` to the container `id`.
    fn docker_act(&mut self, action: Action, id: &str) {
        let ctx = self.ctx.clone();
        let command = docker::command(action, id);
        if command.is_empty() {
            return;
        }
        match action {
            // The logs go on as long as the container runs: they are for the terminal.
            Action::Logs => {
                self.docker = None;
                self.run_task(&ctx, command);
            }
            // So is a shell in the container. The terminal here is no real one: the shell
            // is asked for without one, and shows no prompt.
            Action::Shell => {
                self.docker = None;
                self.run_task(&ctx, command.replacen(" -it ", " -i ", 1));
            }
            _ => self.ask_docker(&ctx, Some(command)),
        }
    }

    // ------------------------------------------------------------ PostgreSQL

    /// The tables of a PostgreSQL server, the question asked of it and what it answered.
    pub(super) fn postgres_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let server = self.postgres.as_mut()?;
        while let Ok(said) = server.said.try_recv() {
            server.waiting = server.waiting.saturating_sub(1);
            server.error = None;
            match said {
                PostgresSaid::Tables(Ok(tables)) => server.tables = tables,
                PostgresSaid::Answer(Ok(answer)) => server.answer = Some(answer),
                PostgresSaid::Tables(Err(err)) | PostgresSaid::Answer(Err(err)) => {
                    server.error = Some(err);
                }
            }
        }
        let field_id = Id::new("postgres-asked");
        let field = self.fields.bind(
            field_id,
            &mut server.asked,
            window,
            cx,
            |state| state.placeholder("SELECT …"),
            |app| &mut app.fields,
        );
        if self.fields.news(field_id).entered {
            self.postgres_run();
        }
        let server = self.postgres.as_ref()?;
        let p = pal();
        let tables = div()
            .id("postgres-tables")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(server.tables.iter().enumerate().map(|(index, table)| {
                let table = table.clone();
                ui::list_row(("postgres-table", index), false)
                    .child(table.clone())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(server) = &mut this.postgres {
                            server.asked = format!("SELECT * FROM {table} LIMIT 200");
                        }
                        this.postgres_run();
                        cx.notify();
                    }))
            }));
        let left = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(220.0))
            .gap_2()
            .pr_2()
            .border_r_1()
            .border_color(p.border)
            .child(ui::button("postgres-refresh", "Refresh").on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    this.postgres_send(PostgresAsk::Tables);
                    cx.notify();
                },
            )))
            .child(tables);
        let status = div()
            .flex()
            .items_center()
            .gap_2()
            .when(server.waiting > 0, |row| row.child(spinner()))
            .when_some(server.answer.as_ref(), |row, answer| {
                let more = if answer.cut { ", more were left out" } else { "" };
                let rows = answer.rows.len();
                row.child(format!("{}  ({rows} rows shown{more})", answer.done))
            });
        let mut right = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().font_family(ui::code_font(cx)).child(ui::input(&field)))
                    .child(ui::button("postgres-run", "Run").on_click(cx.listener(
                        |this, _: &ClickEvent, _, cx| {
                            this.postgres_run();
                            cx.notify();
                        },
                    ))),
            )
            .child(status)
            .when_some(server.error.clone(), |right, err| right.child(error(err)));
        if let Some(answer) = &server.answer {
            let cells = answer.rows.iter().map(|row| postgres_cells(row));
            let widths = column_widths(&answer.columns, cells);
            let (columns, count) = (answer.columns.clone(), answer.rows.len());
            let row = |app: &GodApp, index: usize| {
                let answer = app.postgres.as_ref()?.answer.as_ref()?;
                answer.rows.get(index).map(|row| postgres_cells(row))
            };
            right = right.child(rows_table("postgres-rows", columns, widths, count, row, cx));
        }
        let body = div().flex().flex_1().min_h_0().gap_3().child(left).child(right);
        let frame = Frame::new("postgres-window", format!("PostgreSQL: {}", server.name), 1180.0, 640.0)
            .glyph(icon::DATABASE)
            .fill();
        Some(self.floating(frame, body, |app| app.postgres = None, window, cx))
    }

    /// Send the question written to the server.
    fn postgres_run(&mut self) {
        let Some(asked) = self.postgres.as_ref().map(|server| server.asked.trim().to_owned()) else {
            return;
        };
        if !asked.is_empty() {
            self.postgres_send(PostgresAsk::Query(asked));
        }
    }

    fn postgres_send(&mut self, wanted: PostgresAsk) {
        let Some(server) = &mut self.postgres else {
            return;
        };
        match server.ask.send(wanted) {
            Ok(()) => server.waiting += 1,
            Err(_) => server.error = Some("The connection to the server is closed".to_owned()),
        }
    }

    // ------------------------------------------------------------ SQLite

    /// The tables of a database and the rows of one of them, a page at a time.
    pub(super) fn database_window(&mut self, window: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        let browsing = self.database.as_mut()?;
        let field_id = Id::new("database-asked");
        let field = self.fields.bind(
            field_id,
            &mut browsing.asked,
            window,
            cx,
            |state| state.placeholder("SELECT * FROM … WHERE … ORDER BY … LIMIT …"),
            |app| &mut app.fields,
        );
        if self.fields.news(field_id).entered {
            self.database_run();
        }
        let browsing = self.database.as_ref()?;
        let p = pal();
        let tables = browsing.database.tables();
        let list = div()
            .id("database-tables")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(200.0))
            .pr_2()
            .border_r_1()
            .border_color(p.border)
            .overflow_y_scroll()
            .when(tables.is_empty(), |list| list.child(ui::dim("No table")))
            .children(tables.iter().enumerate().map(|(index, found)| {
                let sql = SharedString::from(found.sql.clone());
                ui::list_row(("database-table", index), index == browsing.table)
                    .child(found.name.clone())
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(sql.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(browsing) = &mut this.database {
                            (browsing.table, browsing.page) = (index, 0);
                            browsing.answer = None;
                            browsing.read();
                        }
                        cx.notify();
                    }))
            }));
        let back = || {
            ui::button("database-back", "Back to the table").on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    if let Some(browsing) = &mut this.database {
                        browsing.answer = None;
                    }
                    cx.notify();
                },
            ))
        };
        let pages = browsing.count.div_ceil(DATABASE_PAGE).max(1);
        let page = browsing.page;
        let turn = |id: &'static str, label: &'static str, allowed: bool, to: usize| {
            enabled(ui::button(id, label), allowed).when(allowed, |button| {
                button.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(browsing) = &mut this.database {
                        browsing.page = to;
                        browsing.read();
                    }
                    cx.notify();
                }))
            })
        };
        let status = div().flex().items_center().gap_2();
        let status = match &browsing.answer {
            Some(Ok(answer)) => {
                let more = if answer.cut { ", more were left out" } else { "" };
                status
                    .child(format!("{} rows answered{more}", answer.rows.len()))
                    .child(back())
            }
            Some(Err(_)) => status.child(back()),
            None => status
                .child(format!("{} rows", browsing.count))
                .child(turn("database-previous", "Previous", page > 0, page.saturating_sub(1)))
                .child(format!("{} / {pages}", page + 1))
                .child(turn("database-next", "Next", page + 1 < pages, page + 1)),
        };
        let refused = browsing.answer.as_ref().and_then(|answer| answer.as_ref().err());
        let mut right = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().font_family(ui::code_font(cx)).child(ui::input(&field)))
                    .child(ui::button("database-run", "Run").on_click(cx.listener(
                        |this, _: &ClickEvent, _, cx| {
                            this.database_run();
                            cx.notify();
                        },
                    ))),
            )
            .child(status)
            .when_some(refused.or(browsing.error.as_ref()).cloned(), |right, err| {
                right.child(error(err))
            });
        // The answer to the question when there is one, else the table.
        let answer = browsing.answer.as_ref().and_then(|answer| answer.as_ref().ok());
        let (columns, count) = match answer {
            Some(answer) => (answer.columns.clone(), answer.rows.len()),
            None => {
                let of_table = tables.get(browsing.table);
                let columns = of_table.map_or_else(Vec::new, |found| found.columns.clone());
                (columns, browsing.rows.len())
            }
        };
        let shown_rows = answer.map_or(&browsing.rows, |answer| &answer.rows);
        let widths = column_widths(&columns, shown_rows.iter().map(|row| sqlite_cells(row)));
        let row = |app: &GodApp, index: usize| {
            let browsing = app.database.as_ref()?;
            let answer = browsing.answer.as_ref().and_then(|answer| answer.as_ref().ok());
            let rows = answer.map_or(&browsing.rows, |answer| &answer.rows);
            rows.get(index).map(|row| sqlite_cells(row))
        };
        right = right.child(rows_table("database-rows", columns, widths, count, row, cx));
        let mut body = div().flex().flex_col().flex_1().min_h_0().gap_2();
        if browsing.behind {
            body = body.child(ui::dim(
                "Changes still in its write-ahead log (-wal file) do not show here",
            ));
        }
        let body = body.child(div().flex().flex_1().min_h_0().gap_3().child(list).child(right));
        let frame = Frame::new("database-window", format!("Database: {}", browsing.name), 1180.0, 640.0)
            .glyph(icon::DATABASE)
            .fill();
        Some(self.floating(frame, body, |app| app.database = None, window, cx))
    }

    /// Answer the question written about the database.
    fn database_run(&mut self) {
        let Some(browsing) = &mut self.database else {
            return;
        };
        if !browsing.asked.trim().is_empty() {
            let asked = codeeditor_core::sql::select(&browsing.database, &browsing.asked, DATABASE_ANSWER);
            browsing.answer = Some(asked);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DATABASE_CELL, one_line};

    #[test]
    fn long_values_are_cut_on_one_line() {
        assert_eq!(one_line("a\nb"), "a b");
        let long = "x".repeat(DATABASE_CELL + 5);
        let shown = one_line(&long);
        assert!(shown.ends_with('…'));
        assert_eq!(shown.chars().count(), DATABASE_CELL + 1);
    }
}
