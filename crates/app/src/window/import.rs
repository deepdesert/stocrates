//! The parts of the window that take holdings files: the invitation when
//! nothing has been imported, the hint while files are held over the window,
//! and the sheet that reports what each reader found and asks whether to
//! save it.

use super::Message;
use super::figures::display_name;
use super::format::{count, money, short_date};
use super::skin::{
    Icon, MEDIUM, Press, STRONG, Skin, figure, group, head, icon, one_line, push_button, scroll,
    separator, sheet as sheet_box, small, title,
};
use iced::widget::{Space, column, container, row, text};
use iced::{Background, Center, Element, Fill, Right, Theme, border};
use rust_decimal::Decimal;
use std::path::PathBuf;
use stocrates_core::Failure;
use stocrates_core::model::{ImportReport, Snapshot};

/// What the pane shows before anything has been imported: where the files
/// go, and what they are.
pub fn empty<'a>(skin: Skin) -> Element<'a, Message> {
    iced::widget::center(
        column![
            icon(Icon::Import, 44.0, skin.ink3),
            Space::new().height(6),
            text("No holdings yet")
                .size(17)
                .font(STRONG)
                .color(skin.ink),
            text(
                "Drop a positions file from Schwab and OfxDownload.csv from Vanguard on this \
                 window."
            )
            .size(13)
            .color(skin.ink2),
            Space::new().height(8),
            push_button(
                "Choose Files\u{2026}",
                Press::Default,
                Some(Message::ChooseFiles),
                skin
            ),
            Space::new().height(8),
            small(
                "The files stay on this Mac. Ticker symbols go to your data sources, such as \
                 Yahoo, for prices. An AI is told nothing until you use Insights or Chat.",
                skin
            ),
        ]
        .spacing(6)
        .align_x(Center),
    )
    .into()
}

/// What covers the window while files are held over it.
pub fn drop_hint<'a>(skin: Skin) -> Element<'a, Message> {
    container(iced::widget::center(
        container(
            column![
                icon(Icon::Import, 40.0, skin.accent),
                text("Drop to import").size(17).font(STRONG).color(skin.ink),
            ]
            .spacing(10)
            .align_x(Center),
        )
        .padding([28, 44])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(skin.sidebar)),
            border: border::rounded(14.0).color(skin.accent).width(2.0),
            ..container::Style::default()
        }),
    ))
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(skin.scrim)),
        ..container::Style::default()
    })
    .into()
}

/// The sheet over the window: the files dropped or chosen, what each reader
/// found in them, and the two buttons. Nothing is saved until the investor
/// presses Save.
pub fn sheet<'a>(
    files: &'a [PathBuf],
    report: Option<&'a ImportReport>,
    failure: Option<&'a Failure>,
    checking: bool,
    skin: Skin,
) -> Element<'a, Message> {
    let names: Vec<String> = files
        .iter()
        .filter_map(|f| f.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .collect();
    let mut body = column![].spacing(12);
    if let Some(failure) = failure {
        let mut said = column![
            text(&failure.sentence)
                .size(13)
                .font(MEDIUM)
                .color(skin.ink)
        ]
        .spacing(3);
        if let Some(detail) = &failure.detail {
            said = said.push(text(detail).size(12).color(skin.ink));
        }
        if let Some(next) = &failure.next_step {
            said = said.push(small(next.clone(), skin));
        }
        said = said.push(text(&failure.code).size(10).color(skin.ink3));
        body = body.push(
            container(
                row![icon(Icon::Warning, 18.0, skin.notice), said]
                    .spacing(10)
                    .align_y(iced::Top),
            )
            .padding([10, 12])
            .width(Fill)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(skin.notice_wash)),
                border: border::rounded(8.0),
                ..container::Style::default()
            }),
        );
    }
    if checking {
        body = body.push(small("Reading the files\u{2026}", skin));
    }
    if let Some(report) = report {
        for snapshot in &report.snapshots {
            body = body.push(broker_file(snapshot, skin));
        }
    }
    let can_save = report.is_some() && !checking && failure.is_none();
    let state = if can_save {
        "Nothing is saved yet. A broker's file replaces that broker's holdings and leaves the \
         other's as they were."
    } else {
        ""
    };
    // With a report the sheet is tall and its middle scrolls. With only a
    // failure to show, it is as tall as what it says.
    let tall = report.is_some();
    let middle: Element<'a, Message> = if tall {
        scroll(body, skin).height(Fill).into()
    } else {
        body.into()
    };
    let sheet = sheet_box(
        column![
            column![
                text("Import holdings")
                    .size(15)
                    .font(STRONG)
                    .color(skin.ink),
                small(names.join(", "), skin),
            ]
            .spacing(3),
            middle,
            row![
                container(small(state, skin)).width(Fill),
                push_button("Cancel", Press::Plain, Some(Message::ClearFiles), skin),
                push_button(
                    "Save",
                    Press::Default,
                    can_save.then_some(Message::SaveImport),
                    skin
                ),
            ]
            .spacing(10)
            .align_y(Center),
        ]
        .spacing(14),
        skin,
    )
    .width(720);
    if tall {
        sheet.height(560).into()
    } else {
        sheet.into()
    }
}

struct AccountLine {
    label: String,
    positions: usize,
    total: Decimal,
}

fn cell<'a>(content: impl Into<Element<'a, Message>>, width: f32) -> Element<'a, Message> {
    container(content).width(width).align_x(Right).into()
}

/// What a reader found in one broker's file.
fn broker_file(snapshot: &Snapshot, skin: Skin) -> Element<'_, Message> {
    let date = snapshot
        .accounts
        .first()
        .map(|a| short_date(a.source.as_of))
        .unwrap_or_default();
    let accounts: Vec<AccountLine> = snapshot
        .accounts
        .iter()
        .map(|a| {
            let rows = snapshot.positions.iter().filter(|p| p.account == a.key);
            let digits = a.key.split_once('-').map_or(a.key.as_str(), |(_, d)| d);
            AccountLine {
                label: format!("{} \u{2026}{digits}", snapshot.broker.title()),
                positions: rows.clone().count(),
                total: rows.map(|p| p.value).sum(),
            }
        })
        .collect();
    let left = if snapshot.left_out.is_empty() {
        "nothing left out".to_string()
    } else {
        format!("{} left out", count(snapshot.left_out.len(), "row", "rows"))
    };
    let mut part = column![
        row![
            title(snapshot.broker.title(), skin),
            Space::new().width(Fill),
            small(format!("file of {date}"), skin)
        ]
        .align_y(Center)
        .padding([0, 14]),
        container(small(
            format!(
                "{}, {}, {left}.",
                count(snapshot.accounts.len(), "account", "accounts"),
                count(snapshot.positions.len(), "position", "positions"),
            ),
            skin
        ))
        .padding([0, 14]),
        row![
            container(head("Account", skin)).width(Fill),
            cell(head("Positions", skin), 90.0),
            cell(head("File's total", skin), 140.0),
        ]
        .padding([0, 14]),
        separator(skin),
    ]
    .spacing(6);
    for (i, a) in accounts.into_iter().enumerate() {
        if i > 0 {
            part = part.push(separator(skin));
        }
        part = part.push(
            row![
                container(text(a.label).size(13).font(MEDIUM).color(skin.ink)).width(Fill),
                cell(figure(a.positions.to_string(), skin.ink2), 90.0),
                cell(figure(money(a.total), skin.ink), 140.0),
            ]
            .padding([0, 14]),
        );
    }
    if !snapshot.left_out.is_empty() {
        part = part
            .push(Space::new().height(4))
            .push(container(title("Left out", skin)).padding([0, 14]))
            .push(separator(skin));
        for (i, l) in snapshot.left_out.iter().enumerate() {
            if i > 0 {
                part = part.push(separator(skin));
            }
            part = part.push(
                row![
                    container(one_line(l.source_name.clone(), 12.0, skin.ink))
                        .width(Fill)
                        .clip(true),
                    cell(text(&l.reason).size(12).color(skin.notice), 300.0),
                ]
                .padding([0, 14]),
            );
        }
    }
    part = part
        .push(Space::new().height(4))
        .push(container(title("Positions", skin)).padding([0, 14]))
        .push(separator(skin));
    for (i, p) in snapshot.positions.iter().enumerate() {
        if i > 0 {
            part = part.push(separator(skin));
        }
        part = part.push(
            row![
                container(
                    one_line(
                        super::figures::symbol_shown(&p.instrument).to_string(),
                        12.0,
                        skin.ink
                    )
                    .font(MEDIUM)
                )
                .width(78),
                container(one_line(
                    display_name(&p.source_name, &p.instrument),
                    12.0,
                    skin.ink2
                ))
                .width(Fill)
                .clip(true),
                cell(
                    text(money(p.value))
                        .size(12)
                        .font(super::skin::FIGURE)
                        .color(skin.ink),
                    130.0
                ),
            ]
            .padding([0, 14]),
        );
    }
    group(part.push(Space::new().height(2)), skin)
        .padding([12, 0])
        .width(Fill)
        .into()
}
