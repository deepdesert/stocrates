//! The first test of the window library, on fixed numbers.
//!
//! It asks one question before anything is built on iced: can iced 0.14 show
//! what the daily table needs? It tries a table that scrolls, a Copy button,
//! the pill-shaped switch between the two rankings of the movers, text that
//! can be selected but not edited, and one bar chart on the canvas.
//!
//! Every name and number here is made up.
//!
//! Run it with `cargo run -p stocrates --example one_screen_test`.
//! With `--screenshot <file.png>` it saves a picture of its own window after a
//! moment and closes, so the result can be checked without a person watching.

use iced::widget::{button, canvas, column, container, row, scrollable, table, text, text_editor};
use iced::{
    Color, Element, Fill, Point, Rectangle, Renderer, Right, Size, Subscription, Task, Theme,
    border, mouse, window,
};
use std::path::PathBuf;
use std::time::Duration;

fn main() -> iced::Result {
    iced::application(Test::new, Test::update, Test::view)
        .title("Stocrates: one-screen test")
        .subscription(Test::subscription)
        .window_size((1100.0, 860.0))
        .run()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ranking {
    Added,
    Percent,
}

#[derive(Debug, Clone)]
enum Message {
    Rank(Ranking),
    Copy,
    Edit(text_editor::Action),
    Tick,
    Window(Option<window::Id>),
    Shot(window::Screenshot),
}

#[derive(Debug, Clone)]
struct Holding {
    symbol: String,
    name: String,
    weight: f64,
    today: f64,
    added: f64,
    change_5d: f64,
    change_20d: f64,
    down_days: u32,
}

struct Test {
    ranking: Ranking,
    holdings: Vec<Holding>,
    notes: text_editor::Content,
    copied: bool,
    screenshot: Option<PathBuf>,
    ticks: u32,
}

impl Test {
    fn new() -> Self {
        let mut args = std::env::args().skip(1);
        let mut screenshot = None;
        while let Some(arg) = args.next() {
            if arg == "--screenshot" {
                screenshot = args.next().map(PathBuf::from);
            }
        }
        // Forty made-up holdings, so that the table has to scroll.
        let holdings = (0..40)
            .map(|i| {
                let f = i as f64;
                Holding {
                    symbol: format!("SAMPLE{:02}", i + 1),
                    name: format!("Sample holding number {}", i + 1),
                    weight: 100.0 / 40.0 + (20.0 - f) * 0.05,
                    today: ((f * 37.0) % 9.0 - 4.0) * 0.41,
                    added: ((f * 37.0) % 9.0 - 4.0) * 0.011,
                    change_5d: ((f * 13.0) % 11.0 - 5.0) * 0.9,
                    change_20d: ((f * 7.0) % 17.0 - 6.0) * 1.3,
                    down_days: (i % 5) as u32,
                }
            })
            .collect();
        Self {
            ranking: Ranking::Added,
            holdings,
            notes: text_editor::Content::with_text(
                "This text can be selected and copied, and it cannot be changed.\n\
                 An insight would be shown this way: SAMPLE07 fell for three closes in a row.",
            ),
            copied: false,
            screenshot,
            ticks: 0,
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        if self.screenshot.is_some() {
            iced::time::every(Duration::from_millis(700)).map(|_| Message::Tick)
        } else {
            Subscription::none()
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Rank(ranking) => {
                self.ranking = ranking;
                Task::none()
            }
            Message::Copy => {
                self.copied = true;
                iced::clipboard::write(self.as_text())
            }
            Message::Edit(action) => {
                // Selecting and moving the cursor are allowed. Editing is not.
                if !action.is_edit() {
                    self.notes.perform(action);
                }
                Task::none()
            }
            Message::Tick => {
                self.ticks += 1;
                match self.ticks {
                    // Show the second ranking in the picture, to prove the switch works.
                    1 => Task::done(Message::Rank(Ranking::Percent)),
                    2 => window::latest().map(Message::Window),
                    _ => Task::none(),
                }
            }
            Message::Window(Some(id)) => window::screenshot(id).map(Message::Shot),
            Message::Window(None) => iced::exit(),
            Message::Shot(shot) => {
                if let Some(path) = &self.screenshot {
                    save_png(path, &shot);
                }
                iced::exit()
            }
        }
    }

    fn as_text(&self) -> String {
        let mut out = String::from("Symbol\tName\tWeight\tToday\t5 days\t20 days\tDown days\n");
        for h in &self.holdings {
            out.push_str(&format!(
                "{}\t{}\t{:.2}%\t{:+.2}%\t{:+.2}%\t{:+.2}%\t{}\n",
                h.symbol, h.name, h.weight, h.today, h.change_5d, h.change_20d, h.down_days
            ));
        }
        out
    }

    fn view(&self) -> Element<'_, Message> {
        let mut movers = self.holdings.clone();
        match self.ranking {
            Ranking::Added => movers.sort_by(|a, b| b.added.abs().total_cmp(&a.added.abs())),
            Ranking::Percent => movers.sort_by(|a, b| b.today.abs().total_cmp(&a.today.abs())),
        }
        movers.truncate(5);

        let movers_table = table(
            [
                table::column(text("Symbol"), |h: Holding| text(h.symbol)),
                table::column(text("Name"), |h: Holding| text(h.name)),
                table::column(text("Today"), |h: Holding| signed(h.today, "%")).align_x(Right),
                table::column(text("Added to the total"), |h: Holding| {
                    signed(h.added, " pts")
                })
                .align_x(Right),
                table::column(text("Weight"), |h: Holding| {
                    text(format!("{:.2}%", h.weight))
                })
                .align_x(Right),
            ],
            movers,
        );

        let holdings_table = table(
            [
                table::column(text("Symbol"), |h: Holding| text(h.symbol)),
                table::column(text("Name"), |h: Holding| text(h.name)),
                table::column(text("Weight"), |h: Holding| {
                    text(format!("{:.2}%", h.weight))
                })
                .align_x(Right),
                table::column(text("Today"), |h: Holding| signed(h.today, "%")).align_x(Right),
                table::column(text("5 days"), |h: Holding| signed(h.change_5d, "%")).align_x(Right),
                table::column(text("20 days"), |h: Holding| signed(h.change_20d, "%"))
                    .align_x(Right),
                table::column(text("Down days"), |h: Holding| {
                    text(h.down_days.to_string())
                })
                .align_x(Right),
            ],
            self.holdings.iter().cloned(),
        );

        let copy = button(text(if self.copied {
            "Copied"
        } else {
            "Copy the table"
        }))
        .on_press(Message::Copy);

        column![
            container(pill(self.ranking)).center_x(Fill),
            container(movers_table).center_x(Fill),
            row![text("All holdings (made-up numbers)").size(18), copy].spacing(16),
            scrollable(holdings_table).height(260),
            text("Text that can be selected:"),
            text_editor(&self.notes).on_action(Message::Edit).height(70),
            text("A bar chart on the canvas (weight beside target):"),
            canvas(Bars).width(Fill).height(150),
        ]
        .spacing(12)
        .padding(20)
        .into()
    }
}

/// A percent or a number of points, green when up and red when down.
fn signed<'a>(value: f64, unit: &str) -> iced::widget::Text<'a> {
    let color = if value > 0.0 {
        Color::from_rgb8(0x0a, 0x7a, 0x2f)
    } else if value < 0.0 {
        Color::from_rgb8(0xb3, 0x26, 0x1e)
    } else {
        Color::from_rgb8(0x55, 0x55, 0x55)
    };
    let digits = if unit == " pts" { 3 } else { 2 };
    text(format!("{value:+.digits$}{unit}")).color(color)
}

/// The pill-shaped switch: two buttons in a container with
/// fully rounded corners, and the chosen side filled.
fn pill<'a>(current: Ranking) -> Element<'a, Message> {
    let side = |label: &'a str, ranking: Ranking| {
        let on = current == ranking;
        button(text(label).size(13))
            .padding([7, 16])
            .on_press(Message::Rank(ranking))
            .style(move |_theme: &Theme, _status| button::Style {
                background: Some(if on { Color::WHITE } else { Color::TRANSPARENT }.into()),
                text_color: if on {
                    Color::from_rgb8(0x11, 0x11, 0x11)
                } else {
                    Color::from_rgb8(0xbb, 0xbb, 0xbb)
                },
                border: border::rounded(999.0),
                ..button::Style::default()
            })
    };
    container(row![
        side("What moved the portfolio", Ranking::Added),
        side("Biggest moves", Ranking::Percent),
    ])
    .padding(4)
    .style(|_theme: &Theme| container::Style {
        background: Some(Color::from_rgb8(0x1c, 0x1c, 0x1e).into()),
        border: border::rounded(999.0),
        ..container::Style::default()
    })
    .into()
}

/// One pair of bars per made-up class: its weight and its target.
struct Bars;

impl<Message> canvas::Program<Message> for Bars {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let classes = [
            ("One", 55.0, 60.0),
            ("Two", 22.0, 20.0),
            ("Three", 18.0, 15.0),
            ("Four", 5.0, 5.0),
        ];
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let slot = bounds.width / classes.len() as f32;
        let floor = bounds.height - 22.0;
        for (i, (label, weight, target)) in classes.iter().enumerate() {
            let x = i as f32 * slot + slot * 0.2;
            let bar = slot * 0.25;
            let h_weight = floor * weight / 70.0;
            let h_target = floor * target / 70.0;
            frame.fill_rectangle(
                Point::new(x, floor - h_weight),
                Size::new(bar, h_weight),
                Color::from_rgb8(0x2f, 0x6f, 0xde),
            );
            frame.fill_rectangle(
                Point::new(x + bar + 4.0, floor - h_target),
                Size::new(bar, h_target),
                Color::from_rgb8(0xb0, 0xb0, 0xb0),
            );
            frame.fill_text(canvas::Text {
                content: format!("{label}: {weight}% against {target}%"),
                position: Point::new(x, floor + 4.0),
                color: Color::from_rgb8(0x33, 0x33, 0x33),
                size: 12.0.into(),
                ..canvas::Text::default()
            });
        }
        vec![frame.into_geometry()]
    }
}

fn save_png(path: &PathBuf, shot: &window::Screenshot) {
    let Ok(file) = std::fs::File::create(path) else {
        return;
    };
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(file),
        shot.size.width,
        shot.size.height,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if let Ok(mut writer) = encoder.write_header() {
        let _ = writer.write_image_data(&shot.rgba);
    }
}
