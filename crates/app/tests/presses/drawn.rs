//! The window as it is drawn: the colors and the shapes that no word on it tells.

use crate::watchlist::{choose, does, watching};
use crate::*;
use iced::theme::{Mode, Theme};
use iced::{Color, Font, Size, mouse};
use iced_test::core::renderer::{Headless, Style};
use iced_test::core::{Event, clipboard};
use iced_test::renderer::Renderer;
use iced_test::runtime::{UserInterface, user_interface::Cache};
use std::collections::BTreeSet;
use stocrates::window::skin::Skin;
use stocrates::window::stocks::Source;
use stocrates_core::market::Range;

/// The width of the window here, and its height.
const SIZE: (f32, f32) = (1280.0, 900.0);

pub struct Picture(Vec<u8>);

/// The window on its way to a picture: the pointer can be moved over it.
struct Easel<'a> {
    window: UserInterface<'a, Message, Theme, Renderer>,
    renderer: Renderer,
    pointer: mouse::Cursor,
}

impl Easel<'_> {
    fn happens(&mut self, event: mouse::Event) {
        let _ = self.window.update(
            &[Event::Mouse(event)],
            self.pointer,
            &mut self.renderer,
            &mut clipboard::Null,
            &mut Vec::new(),
        );
    }

    fn point_at(&mut self, position: Point) {
        self.pointer = mouse::Cursor::Available(position);
        self.happens(mouse::Event::CursorMoved { position });
    }
}

/// Draws the window after something was done with it, one dot for each point.
fn draw(app: &App<ReplayPrices>, act: impl FnOnce(&mut Easel<'_>)) -> Picture {
    let new = Renderer::new(Font::default(), 16.0.into(), None);
    let mut renderer = iced_test::futures::futures::executor::block_on(new).unwrap();
    let size = Size::new(SIZE.0, SIZE.1);
    let window = UserInterface::build(app.view(), size, Cache::default(), &mut renderer);
    let mut easel = Easel {
        window,
        renderer,
        pointer: mouse::Cursor::Unavailable,
    };
    act(&mut easel);
    let now = iced::time::Instant::now();
    let redraw = Event::Window(iced::window::Event::RedrawRequested(now));
    let _ = easel.window.update(
        &[redraw],
        easel.pointer,
        &mut easel.renderer,
        &mut clipboard::Null,
        &mut Vec::new(),
    );
    let theme = app.theme();
    let base = iced::theme::Base::base(&theme);
    let style = Style {
        text_color: base.text_color,
    };
    let pointer = easel.pointer;
    easel
        .window
        .draw(&mut easel.renderer, &theme, &style, pointer);
    let dots = Size::new(SIZE.0 as u32, SIZE.1 as u32);
    Picture(easel.renderer.screenshot(dots, 1.0, base.background_color))
}

pub fn still(app: &App<ReplayPrices>) -> Picture {
    draw(app, |_| {})
}

impl Picture {
    fn dots(&self) -> &[[u8; 4]] {
        self.0.as_chunks().0
    }

    fn at(&self, x: f32, y: f32) -> [u8; 3] {
        let from = (y as usize * SIZE.0 as usize + x as usize) * 4;
        [self.0[from], self.0[from + 1], self.0[from + 2]]
    }

    /// How much of a part of the window has this color, in points.
    pub fn has(&self, part: Rectangle, color: Color) -> usize {
        let wanted = color.into_rgba8();
        let near = |a: u8, b: u8| a.abs_diff(b) <= 6;
        let mut count = 0;
        for y in part.y as usize..(part.y + part.height) as usize {
            for x in part.x as usize..(part.x + part.width) as usize {
                let found = self.at(x as f32, y as f32);
                count += usize::from((0..3).all(|i| near(found[i], wanted[i])));
            }
        }
        count
    }

    /// How many dots of another picture are not as they are here.
    pub fn differs(&self, other: &Picture) -> usize {
        let both = self.dots().iter().zip(other.dots());
        both.filter(|(a, b)| a != b).count()
    }

    /// How many colors there are, among every seventh dot.
    fn colors(&self) -> usize {
        let all: BTreeSet<&[u8; 4]> = self.dots().iter().step_by(7).collect();
        all.len()
    }
}

/// The part of the window with the chart: under the ranges, over the figures,
/// and without the prices at its right.
fn chart(app: &App<ReplayPrices>) -> Rectangle {
    let (top, bottom) = (place(app, "1D"), place(app, "Open"));
    Rectangle {
        x: top.x,
        y: top.y + 30.0,
        width: SIZE.0 - 90.0 - top.x,
        height: bottom.y - top.y - 60.0,
    }
}

#[test]
fn a_day_that_rises_is_drawn_in_green_and_one_that_falls_in_red() {
    let root = tempfile::tempdir().unwrap();
    let list = ["SMPC", "SMPM"];
    let mut app = watching(root.path(), SampleMarket::default(), &list);
    let part = chart(&app);
    let (green, red) = (Skin::DARK.gain_mark, Skin::DARK.loss_mark);
    let rises = still(&app);
    assert!(rises.has(part, green) > 100 && rises.has(part, red) == 0);
    choose(&mut app, "SMPM");
    let falls = still(&app);
    assert!(falls.has(part, red) > 100 && falls.has(part, green) == 0);
    // The small charts of the list have the same two colors, one each.
    let row = |name: &str| {
        let words = place(&app, name);
        Rectangle {
            x: 380.0,
            y: words.y - 20.0,
            width: 60.0,
            height: 40.0,
        }
    };
    let (up, down) = (
        row("Sample Chip Makers C\u{2026}"),
        row("Sample Memory and St\u{2026}"),
    );
    assert!(falls.has(up, green) > 10 && falls.has(up, red) == 0);
    assert!(falls.has(down, red) > 10 && falls.has(down, green) == 0);
}

#[test]
fn every_range_has_a_line_in_the_light_window_too() {
    let root = tempfile::tempdir().unwrap();
    let mut app = watching(root.path(), SampleMarket::default(), &["SMPC"]);
    let _ = app.update(Message::Appearance(Mode::Light));
    let part = chart(&app);
    for range in Range::ALL {
        does(&mut app, stocks::Message::Range(range));
        let picture = still(&app);
        let line = picture.has(part, Skin::LIGHT.gain_mark);
        assert!(line > 100, "{range:?}: {line}");
        assert_eq!(picture.has(part, Skin::LIGHT.loss_mark), 0, "{range:?}");
    }
    // The hours outside the regular ones are drawn beside them.
    does(&mut app, stocks::Message::Range(Range::Day));
    does(&mut app, stocks::Message::AllHours(false));
    let regular = still(&app).has(part, Skin::LIGHT.gain_mark);
    does(&mut app, stocks::Message::AllHours(true));
    let all = still(&app).has(part, Skin::LIGHT.gain_mark);
    assert!(all < regular, "{all} {regular}");
    // The last 24 hours of a market that never closes. It stands under the last
    // close here.
    does(&mut app, stocks::Message::Source(Source::Hyperliquid));
    let night = still(&app);
    assert!(night.has(part, Skin::LIGHT.loss_mark) > 100);
    assert_eq!(night.has(part, Skin::LIGHT.gain_mark), 0);
}

#[test]
fn the_pointer_finds_a_price_and_measures_while_it_is_pressed() {
    let root = tempfile::tempdir().unwrap();
    let mut app = watching(root.path(), SampleMarket::default(), &["SMPC"]);
    does(&mut app, stocks::Message::Range(Range::Year));
    let part = chart(&app);
    // What the pointer finds stands in a label over the chart.
    let label = Color::from_rgb8(0x3A, 0x3A, 0x3D);
    let head = Rectangle {
        y: part.y - 8.0,
        height: 40.0,
        ..part
    };
    let move_to = |view: &mut Easel<'_>, along: f32| {
        view.point_at(Point::new(part.x + part.width * along, part.center_y()));
    };
    let button = mouse::Button::Left;
    assert_eq!(still(&app).has(head, label), 0);
    let found = draw(&app, |view| move_to(view, 0.3));
    let one = found.has(head, label);
    assert!(one > 500, "{one}");
    // The label is where the pointer is.
    let left = Rectangle {
        width: part.width * 0.55,
        ..head
    };
    assert_eq!(found.has(left, label), one);
    // While the button is down, it says how much lies between the two, which
    // takes more words, and what lies between is tinted.
    let measured = draw(&app, |view| {
        move_to(view, 0.3);
        view.happens(mouse::Event::ButtonPressed(button));
        move_to(view, 0.8);
    });
    assert!(measured.has(head, label) > one * 3 / 2);
    let under = part.y + part.height * 0.12;
    let (inside, outside) = (part.x + part.width * 0.45, part.x + part.width * 0.1);
    assert_ne!(measured.at(inside, under), measured.at(outside, under));
    // Released, it is one price again. Outside the chart there is none.
    let released = draw(&app, |view| {
        move_to(view, 0.3);
        view.happens(mouse::Event::ButtonPressed(button));
        move_to(view, 0.8);
        view.happens(mouse::Event::ButtonReleased(button));
    });
    assert!(released.has(head, label) < one * 3 / 2);
    let away = draw(&app, |view| {
        move_to(view, 0.3);
        view.happens(mouse::Event::CursorLeft);
    });
    assert_eq!(away.has(head, label), 0);
}

#[test]
fn the_pin_of_the_pictures_holds_the_pointer_still() {
    let root = tempfile::tempdir().unwrap();
    let mut app = watching(root.path(), SampleMarket::default(), &["SMPC"]);
    app.fix_appearance(Mode::Light);
    let part = chart(&app);
    let label = Color::from_rgb8(0xE6, 0xE6, 0xEA);
    let head = Rectangle {
        y: part.y - 8.0,
        height: 40.0,
        ..part
    };
    let before = still(&app).has(head, label);
    app.pin_chart(0.3, None);
    let one = still(&app).has(head, label);
    app.pin_chart(0.3, Some(0.7));
    let two = still(&app).has(head, label);
    assert!(before < one && one < two, "{before} {one} {two}");
}

#[test]
fn every_part_of_the_window_is_drawn_in_both_looks() {
    let root = tempfile::tempdir().unwrap();
    let (folder, files) = olympus();
    let files: Vec<&str> = files.iter().map(|f| f.to_str().unwrap()).collect();
    let (mut app, _) = app_at(root.path(), &files, folder.join("prices"), olympus_day);
    says(&mut app, Provider::Claude, claude());
    says(&mut app, Provider::Codex, codex());
    let _ = app.update(Message::Turn("ARGN".to_string()));
    let _ = app.update(Message::Select(Some("ICRS".to_string())));
    let panes = [
        Pane::Today,
        Pane::Holdings(Filter::All),
        Pane::Accounts,
        Pane::Insights,
        Pane::Chat,
        Pane::Watchlist,
    ];
    let sections = [
        Section::Portfolios,
        Section::Accounts,
        Section::StandIns,
        Section::Ai,
        Section::Knows,
        Section::Skills,
        Section::Sources,
        Section::Appearance,
        Section::Doctor,
    ];
    let mut messages: Vec<Message> = panes.map(Message::Show).to_vec();
    messages.extend(sections.map(Message::Settings));
    // Over everything lie the hint for files that are held over the window, and
    // the sheet with those that were dropped.
    messages.push(Message::FilesHovered);
    messages.push(Message::FileDropped(folder.join("answer.jsonl")));
    for message in messages {
        let words = format!("{message:?}");
        let _ = app.update(message);
        for (mode, skin) in [(Mode::Dark, Skin::DARK), (Mode::Light, Skin::LIGHT)] {
            let _ = app.update(Message::Appearance(mode));
            let picture = still(&app);
            assert!(picture.colors() > 60, "{words} {mode:?}");
            // Nothing of the one look is left in the other: the corner of the
            // window under the sidebar has the color of the look.
            let corner = picture.at(3.0, SIZE.1 - 40.0);
            let light = corner.iter().all(|part| *part > 150);
            assert_eq!(light, mode == Mode::Light, "{words}: {corner:?} {skin:?}");
        }
    }
}

#[test]
fn a_button_lights_up_under_the_pointer() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    let spots = [
        (Pane::Today, "Accounts"),
        (Pane::Holdings(Filter::All), "SAMPLED"),
        (Pane::Insights, "Look Through It"),
        (Pane::Chat, "What moved my portfolio today, and why?"),
    ];
    for (pane, words) in spots {
        let _ = app.update(Message::Show(pane));
        let spot = place(&app, words);
        // Beside the words, inside the button.
        let (x, y) = (spot.x - 5.0, spot.center_y());
        let plain = still(&app).at(x, y);
        let lit = draw(&app, |view| view.point_at(Point::new(x, y)));
        assert_ne!(lit.at(x, y), plain, "{words}");
    }
}
