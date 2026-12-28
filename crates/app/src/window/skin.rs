//! The look of the window: its colours, its icons and the controls that only
//! this app has. The rest of the look, which the author's other apps share, is
//! the crate `icing`.
//!
//! A colour other than the accent always means something: a rise, a fall, or
//! "check this". In the Doctor, the first two stand for what works and what
//! does not.

use super::Message;
use iced::overlay::menu;
use iced::theme::{Mode, Palette};
use iced::widget::{Space, button, container, mouse_area, pick_list, row, svg, text, text_input};
use iced::{
    Background, Border, Center, Color, Element, Fill, FillPortion, Shadow, Theme, Vector, border,
};
use icing::{Colors, Glyph, Knob, Paint, Segments, Side, drawing, drawings, rgb, rgba};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use std::ops::Deref;
use stocrates_ai::Provider;

pub use icing::font::{BODY as TEXT, FIGURE, FIGURE_MEDIUM, MEDIUM, STRONG};
pub use icing::{
    Press, cut, divider, fit, group, head, hint, icon, one_line, push_button, scroll, separator,
    side_heading, side_item, small, title, tool_button, width_of as room_for,
};

/// The colours of one appearance: those that every window has, and those that
/// say something here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skin {
    pub colors: Colors,
    /// Every second row of a table.
    pub stripe: Color,
    /// The chosen row of a table, and the text on it.
    pub select: Color,
    pub select_ink: Color,
    /// A rise and a fall, as text and as the fill of a bar. The two fills
    /// stay apart for a reader who cannot tell red from green.
    pub gain: Color,
    pub gain_mark: Color,
    pub loss: Color,
    pub loss_mark: Color,
    /// The same two as the fill of a label with white words on it.
    pub gain_fill: Color,
    pub loss_fill: Color,
    /// "Check this", as text and as the fill of a bar.
    pub notice: Color,
    pub notice_mark: Color,
    pub notice_wash: Color,
    /// What dims the window behind a sheet.
    pub scrim: Color,
}

impl Deref for Skin {
    type Target = Colors;

    fn deref(&self) -> &Colors {
        &self.colors
    }
}

impl Paint for Skin {
    fn colors(self, _theme: &Theme) -> Colors {
        self.colors
    }
}

impl Skin {
    pub const DARK: Skin = Skin {
        colors: Colors::DARK,
        stripe: rgba(0xFFFFFF, 0.03),
        select: rgb(0x0A5FD4),
        select_ink: rgb(0xFFFFFF),
        gain: rgb(0x4CC7B9),
        gain_mark: rgb(0x26A69A),
        loss: rgb(0xF47F7C),
        loss_mark: rgb(0xEF5350),
        gain_fill: rgb(0x14796F),
        loss_fill: rgb(0xC23B39),
        notice: rgb(0xE9B949),
        notice_mark: rgb(0xE9B949),
        notice_wash: rgba(0xE9B949, 0.13),
        scrim: rgba(0x000000, 0.45),
    };

    pub const LIGHT: Skin = Skin {
        colors: Colors::LIGHT,
        stripe: rgba(0x000000, 0.025),
        select: rgb(0x0A60D8),
        select_ink: rgb(0xFFFFFF),
        gain: rgb(0x087268),
        gain_mark: rgb(0x0F8F84),
        loss: rgb(0xB82A29),
        loss_mark: rgb(0xD9413F),
        gain_fill: rgb(0x14796F),
        loss_fill: rgb(0xC23B39),
        notice: rgb(0x7A5200),
        notice_mark: rgb(0xD08A0C),
        notice_wash: rgba(0xD79A1E, 0.16),
        scrim: rgba(0x000000, 0.25),
    };

    pub fn of(mode: Mode) -> Skin {
        match mode {
            Mode::Light => Skin::LIGHT,
            Mode::Dark | Mode::None => Skin::DARK,
        }
    }

    /// The theme the window library draws its own parts with.
    pub fn theme(&self) -> Theme {
        Theme::custom(
            if self.dark {
                "Stocrates dark"
            } else {
                "Stocrates light"
            },
            Palette {
                background: self.window,
                text: self.ink,
                primary: self.accent,
                success: self.gain_mark,
                warning: self.notice,
                danger: self.loss_mark,
            },
        )
    }

    /// The colour of a quota by how much of it is used, in percent: plenty
    /// left, a fifth left, or a tenth.
    pub fn quota(&self, used: f64) -> Color {
        if used >= 90.0 {
            self.loss_mark
        } else if used >= 80.0 {
            self.notice_mark
        } else {
            self.gain_mark
        }
    }

    /// The same where a quota is only mentioned, as in a list and in the bar at
    /// the foot of the window. It is grey for as long as there is plenty left,
    /// since green and red stand for a rise and a fall there.
    pub fn quota_plain(&self, used: f64) -> Color {
        if used >= 80.0 {
            self.quota(used)
        } else {
            self.ink3
        }
    }

    /// The colour of a change as text: a rise, a fall, or no change.
    pub fn tone(&self, value: Decimal) -> Color {
        if value.is_zero() {
            self.ink3
        } else if value.is_sign_negative() {
            self.loss
        } else {
            self.gain
        }
    }
}

// ----------------------------------------------------------------- icons

/// The small drawings on the controls. Each is a line drawing on a square of
/// 16 units, and takes the colour it is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Today,
    Holdings,
    Accounts,
    Slipping,
    Payouts,
    Import,
    Refresh,
    Stop,
    Copy,
    Warning,
    Close,
    Up,
    Down,
    /// Points at a row that can be opened. An open one points down.
    Right,
    Settings,
    Add,
    Remove,
    Back,
    Portfolios,
    Appearance,
    /// Where prices come from.
    Sources,
    /// An eye, for what the AI knows.
    Knows,
    StandIns,
    Star,
    StarFull,
    Search,
    More,
    Moon,
    Sunrise,
    Sunset,
    Globe,
    /// The AI accounts, and any AI program where the makers' logos are not part
    /// of the build.
    Spark,
    Insights,
    Chat,
    /// The command in a terminal.
    Terminal,
    Tick,
    Send,
    Clock,
    Pencil,
    Read,
    Skills,
    Doctor,
    /// The marks of what the Doctor found.
    Works,
    Fails,
    Unused,
    Waiting,
}

impl Glyph for Icon {
    fn bytes(self) -> &'static [u8] {
        match self {
            Icon::Today => {
                drawing!(r#"<polyline points="1.5,9 4.4,9 6.4,4 9.4,12 11.4,7.6 14.5,7.6"/>"#)
            }
            Icon::Holdings => drawing!(
                r#"<path d="M5.6 4h8.4M5.6 8h8.4M5.6 12h8.4"/><path d="M2.4 4h.1M2.4 8h.1M2.4 12h.1" stroke-width="1.9"/>"#
            ),
            Icon::Accounts => drawing!(
                r#"<path d="M2 6.4 8 3l6 3.4M3.4 7.2v4.6M6.5 7.2v4.6M9.5 7.2v4.6M12.6 7.2v4.6M2 13.4h12"/>"#
            ),
            Icon::Slipping => drawing!(
                r#"<polyline points="1.8,4.4 6.3,8.9 8.8,6.4 13.9,11.5"/><polyline points="10.3,11.6 14,11.6 14,7.9"/>"#
            ),
            Icon::Payouts => drawing!(
                r#"<rect x="1.8" y="4" width="12.4" height="8" rx="1.7"/><circle cx="8" cy="8" r="1.9"/>"#
            ),
            Icon::Import => drawing!(
                r#"<path d="M8 2.2v7.4M5.2 6.9 8 9.7l2.8-2.8M2.4 10.6v2c0 .5.4.9.9.9h9.4c.5 0 .9-.4.9-.9v-2"/>"#
            ),
            Icon::Refresh => drawings::REFRESH,
            Icon::Stop => drawings::STOP,
            Icon::Copy => drawing!(
                r#"<rect x="5.4" y="5.4" width="8.2" height="8.2" rx="1.7"/><path d="M10.6 5.4V3.7c0-.7-.5-1.2-1.2-1.2H3.7c-.7 0-1.2.5-1.2 1.2v5.7c0 .7.5 1.2 1.2 1.2h1.7"/>"#
            ),
            Icon::Warning => drawings::WARNING,
            Icon::Close => drawings::CLOSE,
            Icon::Up => drawing!(r#"<path d="M4.4 9.8 8 6.2l3.6 3.6"/>"#),
            Icon::Down => drawing!(r#"<path d="M4.4 6.2 8 9.8l3.6-3.6"/>"#),
            Icon::Right => drawing!(r#"<path d="M6.2 4.4 9.8 8l-3.6 3.6"/>"#),
            Icon::Settings => drawing!(
                r#"<circle cx="8" cy="8" r="4.2"/><circle cx="8" cy="8" r="1.6"/><path d="M8 1.9v1.9M8 12.2v1.9M1.9 8h1.9M12.2 8h1.9M3.7 3.7l1.35 1.35M10.95 10.95l1.35 1.35M3.7 12.3l1.35-1.35M10.95 5.05l1.35-1.35"/>"#
            ),
            Icon::Add => drawing!(r#"<path d="M8 3.4v9.2M3.4 8h9.2"/>"#),
            Icon::Remove => drawing!(r#"<path d="M3.4 8h9.2"/>"#),
            Icon::Back => drawing!(r#"<path d="M13 8H3.2M7.4 3.8 3.2 8l4.2 4.2"/>"#),
            Icon::Portfolios => drawing!(
                r#"<rect x="2" y="5" width="12" height="8.4" rx="1.6"/><path d="M6 5V3.9c0-.5.4-.9.9-.9h2.2c.5 0 .9.4.9.9V5M2 8.6h12"/>"#
            ),
            Icon::Star => drawing!(
                r#"<path d="M8 2.2 9.8 6l4.1.5-3 2.8.8 4.1L8 11.4l-3.7 2 .8-4.1-3-2.8L6.2 6z"/>"#
            ),
            Icon::StarFull => drawing!(
                r##"<path d="M8 2.2 9.8 6l4.1.5-3 2.8.8 4.1L8 11.4l-3.7 2 .8-4.1-3-2.8L6.2 6z" fill="#000"/>"##
            ),
            Icon::Search => {
                drawing!(r#"<circle cx="7" cy="7" r="4.4"/><path d="m10.3 10.3 3.4 3.4"/>"#)
            }
            Icon::More => {
                drawing!(r#"<path d="M3.4 8h.1M8 8h.1M12.5 8h.1" stroke-width="2.2"/>"#)
            }
            Icon::Moon => {
                drawing!(r#"<path d="M13.2 9.6A5.6 5.6 0 1 1 6.4 2.8a4.5 4.5 0 0 0 6.8 6.8z"/>"#)
            }
            Icon::Sunrise => drawing!(
                r#"<path d="M4.4 11a3.6 3.6 0 0 1 7.2 0M1.8 11h12.4M4.6 13.6h6.8M8 5.2V1.9M6.4 3.5 8 1.9l1.6 1.6M2.9 6.5l1 1M13.1 6.5l-1 1"/>"#
            ),
            Icon::Sunset => drawing!(
                r#"<path d="M4.4 11a3.6 3.6 0 0 1 7.2 0M1.8 11h12.4M4.6 13.6h6.8M8 1.9v3.3M6.4 3.6 8 5.2l1.6-1.6M2.9 6.5l1 1M13.1 6.5l-1 1"/>"#
            ),
            Icon::Globe => drawing!(
                r#"<circle cx="8" cy="8" r="5.7"/><path d="M2.3 8h11.4M8 2.3c2 1.7 2.7 3.5 2.7 5.7S10 12 8 13.7C6 12 5.3 10.2 5.3 8S6 4 8 2.3z"/>"#
            ),
            Icon::Spark => drawing!(
                r#"<path d="M7 2.6c.5 3.2 1.6 4.3 4.8 4.8C8.6 7.9 7.5 9 7 12.2 6.500 9 5.400 7.900 2.200 7.400 5.400 6.900 6.500 5.800 7 2.600z"/><path d="M12.300 10.400c.25 1.300.7 1.750 2 2-1.300.25-1.750.7-2 2-.25-1.300-.7-1.750-2-2 1.300-.25 1.750-.7 2-2z"/>"#
            ),
            Icon::Insights => drawing!(
                r#"<path d="M5.500 10.300c-1-.8-1.700-2-1.700-3.500a4.200 4.200 0 0 1 8.400 0c0 1.500-.7 2.700-1.700 3.500-.4.300-.6.700-.6 1.100H6.100c0-.4-.2-.8-.6-1.100z"/><path d="M6.600 13.700h2.800"/>"#
            ),
            Icon::Chat => drawing!(
                r#"<path d="M8 2.800c3.400 0 6 2.100 6 4.900s-2.600 4.900-6 4.900c-.8 0-1.500-.1-2.200-.3l-2.900 1.200.6-2.600C2.600 10 2 8.900 2 7.700c0-2.800 2.600-4.900 6-4.900z"/>"#
            ),
            Icon::Terminal => drawing!(
                r#"<rect x="1.900" y="2.900" width="12.200" height="10.200" rx="1.900"/><path d="m4.700 6.100 2.100 1.900-2.100 1.900M8.300 10.300h3"/>"#
            ),
            Icon::Tick => drawing!(r#"<path d="m3.400 8.500 3 3 6.200-7"/>"#),
            Icon::Send => {
                drawing!(r#"<path d="M8 13V3.200M4 7.200l4-4 4 4" stroke-width="1.700"/>"#)
            }
            Icon::Clock => {
                drawing!(r#"<circle cx="8" cy="8" r="5.700"/><path d="M8 4.700V8l2.300 1.600"/>"#)
            }
            Icon::Pencil => drawing!(
                r#"<path d="M13.300 8.700v3.400c0 .7-.5 1.200-1.200 1.200H3.900c-.7 0-1.200-.5-1.200-1.200V3.900c0-.7.500-1.200 1.200-1.200h3.400"/><path d="m6.600 9.400.4-1.900 5-5 1.500 1.500-5 5z"/>"#
            ),
            Icon::Read => drawing!(
                r#"<path d="M8 4.300c-1.500-1-3.400-1.300-5.600-1.300v9.200c2.200 0 4.100.3 5.600 1.300 1.500-1 3.400-1.300 5.600-1.300V3c-2.200 0-4.100.3-5.600 1.300zM8 4.300v9.200"/>"#
            ),
            Icon::Skills => drawing!(
                r#"<path d="M3 2.600h7.600c.9 0 1.600.7 1.600 1.600v9.200H4.600c-.9 0-1.600-.7-1.600-1.600z"/><path d="M3 11.800c0-.9.700-1.600 1.600-1.600h7.600M5.800 5.600h3.700"/>"#
            ),
            Icon::Doctor => drawing!(
                r#"<path d="M4.4 2.3H3.1v3.5a3.1 3.1 0 0 0 6.2 0V2.3H8"/><path d="M6.2 8.9v1.5a3.2 3.2 0 0 0 6.4 0V9.2"/><circle cx="12.6" cy="7.6" r="1.5"/>"#
            ),
            Icon::Works => {
                drawing!(r#"<circle cx="8" cy="8" r="6"/><path d="m5.3 8.3 1.9 1.9 3.6-4.1"/>"#)
            }
            Icon::Fails => drawing!(
                r#"<circle cx="8" cy="8" r="6"/><path d="m5.8 5.8 4.4 4.4M10.2 5.8l-4.4 4.4"/>"#
            ),
            Icon::Unused => {
                drawing!(r#"<circle cx="8" cy="8" r="6"/><path d="M5.4 8h5.2"/>"#)
            }
            Icon::Waiting => {
                drawing!(r#"<circle cx="8" cy="8" r="6" stroke-dasharray="1.5 2.27"/>"#)
            }
            Icon::StandIns => drawing!(
                r#"<path d="M3 5.4h9.6M10.2 3l2.5 2.4-2.5 2.4M13 10.6H3.4M5.8 8.2l-2.5 2.4 2.5 2.4"/>"#
            ),
            Icon::Sources => drawing!(
                r#"<ellipse cx="8" cy="4.2" rx="5.2" ry="2"/><path d="M2.8 4.2v7.6c0 1.1 2.3 2 5.2 2s5.2-.9 5.2-2V4.2M2.8 8c0 1.1 2.3 2 5.2 2s5.2-.9 5.2-2"/>"#
            ),
            Icon::Knows => drawing!(
                r#"<path d="M1.6 8C3.3 5.1 5.4 3.7 8 3.7S12.7 5.1 14.4 8C12.7 10.9 10.6 12.3 8 12.3S3.3 10.900 1.6 8Z"/><circle cx="8" cy="8" r="2"/>"#
            ),
            Icon::Appearance => drawing!(
                r##"<circle cx="8" cy="8" r="5.6"/><path d="M8 2.4a5.6 5.6 0 0 1 0 11.2z" fill="#000"/>"##
            ),
        }
    }
}

/// Stocrates himself, as on the app's icon.
pub fn portrait<'a>(size: f32) -> Element<'a, Message> {
    const HIM: &[u8] = include_bytes!("../../assets/icon.svg");
    // The drawing leaves a tenth free at each side, as an icon of a Mac does.
    let handle = svg::Handle::from_memory(HIM);
    svg(handle).width(size).height(size).into()
}

/// Whether the makers' logos are in this build. Without them their names have to
/// stand where a logo would stand alone.
pub const MARKS: bool = cfg!(makers_marks);

/// The logo of an AI program's maker, or the app's own sign for AI where the logos
/// are not part of the build (see `build.rs`). A dim one is of a program that is
/// not here.
#[cfg(makers_marks)]
pub fn mark<'a>(provider: Provider, size: f32, lit: bool, skin: Skin) -> Element<'a, Message> {
    let (drawing, color): (&'static [u8], Option<Color>) = match provider {
        Provider::Claude => (include_bytes!("../../assets/makers/claude.svg"), None),
        Provider::Codex => (
            include_bytes!("../../assets/makers/openai.svg"),
            Some(skin.ink),
        ),
        Provider::Antigravity => (include_bytes!("../../assets/makers/antigravity.svg"), None),
    };
    let color = if lit { color } else { Some(skin.ink3) };
    svg(svg::Handle::from_memory(drawing))
        .width(size)
        .height(size)
        .style(move |_theme: &Theme, _status| svg::Style { color })
        .into()
}

#[cfg(not(makers_marks))]
pub fn mark<'a>(_provider: Provider, size: f32, lit: bool, skin: Skin) -> Element<'a, Message> {
    icon(Icon::Spark, size, if lit { skin.accent } else { skin.ink3 })
}

// -------------------------------------------------------------- controls

/// Words that can be pressed, without a frame.
pub fn quiet<'a>(
    face: impl Into<Element<'a, Message>>,
    message: Message,
    skin: Skin,
) -> button::Button<'a, Message> {
    button(face).padding([3, 6]).on_press(message).style(
        move |_theme: &Theme, status: button::Status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: over.then_some(Background::Color(skin.hover)),
                text_color: skin.ink2,
                border: border::rounded(5.0),
                ..button::Style::default()
            }
        },
    )
}

/// A switch between choices in the shape of a capsule. The investor asked for
/// the switch between the two rankings of the movers to look like this.
pub fn island<'a, T: Copy + PartialEq + 'a>(
    choices: &[(T, &'a str)],
    current: T,
    message: impl Fn(T) -> Message + 'a,
    skin: Skin,
) -> Element<'a, Message> {
    let sides = choices.iter().map(|(value, name)| Side::new(*value, *name));
    icing::island(sides, &current, 14.0, message, skin)
}

/// A pop-up button: it shows the choice made, and opens a menu of the others.
pub fn popup<'a, T>(
    choices: Vec<T>,
    chosen: Option<T>,
    message: impl Fn(T) -> Message + 'a,
    skin: Skin,
) -> pick_list::PickList<'a, T, Vec<T>, T, Message>
where
    T: ToString + PartialEq + Clone + 'a,
{
    pick_list(choices, chosen, message)
        .text_size(13)
        .padding([4, 9])
        .handle(pick_list::Handle::Arrow {
            size: Some(iced::Pixels(9.0)),
        })
        .style(move |_theme: &Theme, status: pick_list::Status| {
            let over = !matches!(status, pick_list::Status::Active);
            pick_list::Style {
                text_color: skin.ink,
                placeholder_color: skin.ink3,
                handle_color: skin.ink2,
                background: Background::Color(if over {
                    Color {
                        a: skin.control.a * 1.5,
                        ..skin.control
                    }
                } else {
                    skin.control
                }),
                border: border::rounded(6.0),
            }
        })
        .menu_style(move |_theme: &Theme| menu::Style {
            background: Background::Color(if skin.dark {
                rgb(0x323234)
            } else {
                rgb(0xFFFFFF)
            }),
            border: border::rounded(7.0).color(skin.edge).width(1.0),
            text_color: skin.ink,
            selected_text_color: skin.select_ink,
            selected_background: Background::Color(skin.select),
            shadow: Shadow {
                color: rgba(0x000000, 0.28),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 14.0,
            },
        })
}

/// A field with no edge of its own, for a part that draws one around it.
pub fn bare_field<'a>(
    placeholder: &str,
    value: &str,
    message: impl Fn(String) -> Message + 'a,
    skin: Skin,
) -> text_input::TextInput<'a, Message> {
    field(placeholder, value, message, skin)
        .padding(0)
        .style(move |_theme: &Theme, _status| text_input::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: border::rounded(0.0),
            icon: skin.ink2,
            placeholder: skin.ink2,
            value: skin.ink,
            selection: Color {
                a: 0.35,
                ..skin.accent
            },
        })
}

/// A field to type one line in, in the shape the system gives one.
pub fn field<'a>(
    placeholder: &str,
    value: &str,
    message: impl Fn(String) -> Message + 'a,
    skin: Skin,
) -> text_input::TextInput<'a, Message> {
    text_input(placeholder, value)
        .on_input(message)
        .size(13)
        .padding([4, 7])
        .style(move |_theme: &Theme, status: text_input::Status| {
            let focused = matches!(status, text_input::Status::Focused { .. });
            text_input::Style {
                background: Background::Color(if skin.dark {
                    rgba(0xFFFFFF, 0.06)
                } else {
                    rgb(0xFFFFFF)
                }),
                border: if focused {
                    border::rounded(6.0).color(skin.accent).width(2.0)
                } else {
                    border::rounded(6.0).color(skin.edge).width(1.0)
                },
                icon: skin.ink2,
                placeholder: skin.ink3,
                value: skin.ink,
                selection: Color {
                    a: 0.35,
                    ..skin.accent
                },
            }
        })
}

/// A choice between a few words, as in a settings row of the system.
pub fn segmented<'a, T: Copy + PartialEq + 'a>(
    choices: &[(T, &'a str)],
    current: T,
    message: impl Fn(T) -> Message + 'a,
    skin: Skin,
) -> Element<'a, Message> {
    segmented_wide(choices, current, message, 14.0, skin)
}

/// The same with so much room at each side of the words.
pub fn segmented_wide<'a, T: Copy + PartialEq + 'a>(
    choices: &[(T, &'a str)],
    current: T,
    message: impl Fn(T) -> Message + 'a,
    side: f32,
    skin: Skin,
) -> Element<'a, Message> {
    let look = Segments {
        padding: [3.0, side],
        ..Segments::RAISED
    };
    icing::segmented(choices.iter().copied(), current, Some(message), look, skin)
}

/// The system's switch for something that is on or off. Without a message it
/// cannot be moved.
pub fn switch<'a>(
    on: bool,
    message: Option<impl Fn(bool) -> Message + 'a>,
    skin: Skin,
) -> Element<'a, Message> {
    icing::switch(on, message, Knob::White, skin)
}

/// A small label on a row, such as "Slipping".
pub fn badge<'a>(label: impl text::IntoFragment<'a>, color: Color) -> Element<'a, Message> {
    container(text(label).size(10).font(MEDIUM).color(color))
        .padding([1, 6])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(Color { a: 0.16, ..color })),
            border: border::rounded(4.0),
            ..container::Style::default()
        })
        .into()
}

fn block<'a>(color: Color, radius: border::Radius) -> container::Container<'a, Message> {
    container(Space::new()).style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(color)),
        border: Border {
            radius,
            ..Border::default()
        },
        ..container::Style::default()
    })
}

fn portion(share: f64) -> u16 {
    (share * 1000.0).round().clamp(1.0, 60_000.0) as u16
}

/// A bar for one change among several: it grows from a baseline, to the right
/// for a rise and to the left for a fall. `most_down` and `most_up` are the
/// largest fall and the largest rise among the rows shown, both as positive
/// numbers, so that every row shares one scale and one baseline.
pub fn change_bar<'a>(
    value: Decimal,
    most_down: f64,
    most_up: f64,
    skin: Skin,
) -> Element<'a, Message> {
    const THICK: f32 = 8.0;
    let v = value.to_f64().unwrap_or(0.0);
    let mut bar = row![].height(THICK).width(Fill);
    if most_down > 0.0 {
        let fall = (-v).max(0.0);
        let mut left = row![].width(FillPortion(portion(most_down)));
        if fall < most_down {
            left = left.push(Space::new().width(FillPortion(portion(most_down - fall))));
        }
        if fall > 0.0 {
            left = left.push(
                block(skin.loss_mark, border::left(3.0))
                    .width(FillPortion(portion(fall)))
                    .height(THICK),
            );
        }
        bar = bar.push(left);
    }
    bar = bar.push(block(skin.ink3, border::radius(0.0)).width(1).height(THICK));
    if most_up > 0.0 {
        let rise = v.max(0.0);
        let mut right = row![].width(FillPortion(portion(most_up)));
        if rise > 0.0 {
            right = right.push(
                block(skin.gain_mark, border::right(3.0))
                    .width(FillPortion(portion(rise)))
                    .height(THICK),
            );
        }
        if rise < most_up {
            right = right.push(Space::new().width(FillPortion(portion(most_up - rise))));
        }
        bar = bar.push(right);
    }
    bar.into()
}

/// A thin bar for a share of a whole, in grey: how large a holding is beside
/// the largest one.
pub fn share_bar<'a>(share: f64, skin: Skin) -> Element<'a, Message> {
    let share = share.clamp(0.0, 1.0);
    let mut bar = row![].height(3).width(Fill);
    if share > 0.0 {
        bar = bar.push(
            block(skin.ink3, border::radius(2.0))
                .width(FillPortion(portion(share)))
                .height(3),
        );
    }
    if share < 1.0 {
        bar = bar.push(
            block(skin.separator, border::radius(2.0))
                .width(FillPortion(portion(1.0 - share)))
                .height(3),
        );
    }
    bar.into()
}

/// The bar that fills while prices download, one step for each symbol.
pub fn progress<'a>(done: usize, total: usize, skin: Skin) -> Element<'a, Message> {
    let done = done.min(total);
    let mut line = row![].height(4).width(Fill);
    if done > 0 {
        line = line.push(
            block(skin.accent, border::radius(2.0))
                .width(FillPortion(done as u16))
                .height(4),
        );
    }
    if done < total {
        line = line.push(
            block(skin.control, border::radius(2.0))
                .width(FillPortion((total - done) as u16))
                .height(4),
        );
    }
    line.into()
}

/// A bar that is filled to a share of the whole, from 0 to 1.
pub fn gauge<'a>(share: f64, color: Color, height: f32, skin: Skin) -> Element<'a, Message> {
    let share = share.clamp(0.0, 1.0);
    let radius = border::Radius::from(height / 2.0);
    let mut parts = row![];
    if share > 0.0 {
        parts = parts.push(
            block(color, radius)
                .height(height)
                .width(FillPortion(portion(share))),
        );
    }
    if share < 1.0 {
        parts = parts.push(Space::new().width(FillPortion(portion(1.0 - share))));
    }
    container(parts.height(height))
        .width(Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(skin.control)),
            border: border::rounded(radius),
            ..container::Style::default()
        })
        .into()
}

/// What dims the window behind a sheet, and takes every click meant for it.
pub fn scrim<'a>(skin: Skin) -> Element<'a, Message> {
    iced::widget::opaque(mouse_area(
        container(Space::new())
            .width(Fill)
            .height(Fill)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(skin.scrim)),
                ..container::Style::default()
            }),
    ))
}

/// A sheet: the box in the middle of the window that asks for a decision.
pub fn sheet<'a>(
    content: impl Into<Element<'a, Message>>,
    skin: Skin,
) -> container::Container<'a, Message> {
    container(content)
        .padding(20)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(if skin.dark {
                rgb(0x2C2C2E)
            } else {
                rgb(0xF6F6F8)
            })),
            border: border::rounded(12.0).color(skin.edge).width(1.0),
            shadow: Shadow {
                color: rgba(0x000000, 0.35),
                offset: Vector::new(0.0, 12.0),
                blur_radius: 40.0,
            },
            ..container::Style::default()
        })
}

/// A panel that opens beside what was pressed.
pub fn panel<'a>(
    content: impl Into<Element<'a, Message>>,
    skin: Skin,
) -> container::Container<'a, Message> {
    sheet(content, skin).padding(0)
}

/// Why something did not happen, over the part of a page it is about.
pub fn notice<'a>(words: &'a str, dismiss: Message, skin: Skin) -> Element<'a, Message> {
    container(
        row![
            icon(Icon::Warning, 16.0, skin.notice),
            text(words).size(13).color(skin.ink).width(Fill),
            tool_button(Icon::Close, "Dismiss", Some(dismiss), skin),
        ]
        .spacing(10)
        .align_y(Center),
    )
    .padding([8, 12])
    .width(Fill)
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(skin.notice_wash)),
        border: border::rounded(8.0),
        ..container::Style::default()
    })
    .into()
}

/// Two figures that belong together, such as a percentage and the dollars it
/// stands for: the second is smaller and under the first, and both keep to the
/// right.
pub fn figures<'a>(
    first: Option<String>,
    second: Option<String>,
    color: Color,
) -> Element<'a, Message> {
    let mut lines = iced::widget::column![].spacing(1).align_x(iced::Right);
    if let Some(words) = first {
        lines = lines.push(figure(words, color));
    }
    if let Some(words) = second {
        let faint = Color {
            a: color.a * 0.8,
            ..color
        };
        lines = lines.push(text(words).size(11).font(FIGURE).color(faint));
    }
    lines.into()
}

/// A figure in a column.
pub fn figure<'a>(words: impl text::IntoFragment<'a>, color: Color) -> iced::widget::Text<'a> {
    icing::figure(words, 13.0, color)
}
