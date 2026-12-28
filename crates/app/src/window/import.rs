//! The parts of the window that take holdings files: the invitation when
//! nothing has been imported, the hint while files are held over the window,
//! and the sheet that reports what each reader found and asks whether to
//! save it.

use super::Message;
use super::figures::{display_name, label_of};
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
use stocrates_core::model::{FileNote, Found, ImportReport, Snapshot, Unused};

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
                "Drop your files from Schwab, Vanguard and Empower on this window, as many as \
                 you have."
            )
            .size(13)
            .color(skin.ink2),
            small(
                "From Schwab the positions and the transaction history, from Vanguard \
                 OfxDownload.csv, from Empower the Quicken file.",
                skin
            ),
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
    // With a report each file has a line of its own.
    let names = if report.is_some() {
        count(names.len(), "file", "files")
    } else {
        names.join(", ")
    };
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
        body = body.push(found(&report.files, skin));
        for snapshot in &report.snapshots {
            body = body.push(broker_file(snapshot, skin));
        }
    }
    let something = report.is_some_and(|r| !r.snapshots.is_empty());
    let can_save = something && !checking && failure.is_none();
    let state = if can_save {
        "Nothing is saved yet. Holdings take the place of what their broker had before, and trades \
         are added to those already known."
    } else if report.is_some() && !something {
        "None of these can be used, so there is nothing to save."
    } else {
        ""
    };
    // With a report the sheet is tall and its middle scrolls. With only a
    // failure to show, it is as tall as what it says.
    let tall = something;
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
                small(names, skin),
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

/// What became of a file, in words, and whether it is used.
fn said(found: &Found) -> (String, bool) {
    let words = match found {
        Found::Holdings {
            broker,
            accounts,
            positions,
            as_of,
        } => {
            let words = format!(
                "{}: what {} on {}, {}",
                broker.title(),
                if *accounts == 1 {
                    "1 account held".to_string()
                } else {
                    format!("{accounts} accounts held")
                },
                short_date(*as_of),
                count(*positions, "position", "positions")
            );
            return (words, true);
        }
        Found::Trades {
            broker,
            account,
            trades,
            covered,
        } => {
            let words = format!(
                "{}: {} since {} {}",
                label_of(account, *broker),
                count(*trades, "trade", "trades"),
                short_date(covered.from),
                covered.from.year()
            );
            return (words, true);
        }
        Found::Lots {
            broker,
            lots,
            as_of,
        } => {
            let words = format!(
                "{}: its own list of {} on {}",
                broker.title(),
                count(*lots, "lot", "lots"),
                short_date(*as_of)
            );
            return (words, true);
        }
        Found::OlderTrades { broker, newer } => {
            let words = format!(
                "{}: only its older trades are used. {newer} has newer holdings.",
                broker.title()
            );
            return (words, true);
        }
        Found::Unused(why) => match why {
            Unused::Unknown => {
                "Not used. It is not a file that Stocrates knows from a broker.".to_string()
            }
            Unused::Unopened => "Not used. It could not be opened.".to_string(),
            Unused::Twice(name) => format!("Not used. It is the same as {name}."),
            Unused::Older(name) => {
                format!("Not used. {name} has newer holdings of the same accounts.")
            }
            Unused::OlderLots => "Not used. A newer list of the same lots is known.".to_string(),
            Unused::NoAccount => "Not used. It lists trades and does not say of which account. \
                                  Keep the name that Schwab gave it."
                .to_string(),
            Unused::NotHeld(broker, digits) => format!(
                "Not used. Nothing is known of {} \u{2026}{digits}. Import its positions as well.",
                broker.title()
            ),
        },
    };
    (words, false)
}

/// The files of an import, each with what became of it.
fn found(files: &[FileNote], skin: Skin) -> Element<'_, Message> {
    let mut part = column![container(title("Files", skin)).padding([0, 14])].spacing(6);
    for file in files {
        let (words, used) = said(&file.found);
        let (mark, color) = if used {
            (Icon::Works, skin.gain)
        } else {
            (Icon::Warning, skin.notice)
        };
        part = part.push(separator(skin)).push(
            row![
                icon(mark, 14.0, color),
                column![
                    one_line(file.file_name.clone(), 12.0, skin.ink).font(MEDIUM),
                    text(words).size(12).color(skin.ink2),
                ]
                .spacing(1)
                .width(Fill),
            ]
            .spacing(8)
            .align_y(Center)
            .padding([0, 14]),
        );
    }
    group(part.push(Space::new().height(2)), skin)
        .padding([12, 0])
        .width(Fill)
        .into()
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
