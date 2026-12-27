//! Data Sources, a section of Settings: where prices come from, which of the
//! sources are switched on, and the key of the one that needs one.

use super::Message as Window;
use super::settings::{heading, rows};
use super::skin::{self, Icon, MEDIUM, Press, Skin, field, push_button, small};
use iced::widget::{column, row, text};
use iced::{Center, Element, Fill, Task};
use std::sync::Arc;
use stocrates_core::prices::PriceFailure;
use stocrates_core::{DataSource, Failure, Paths, Settings, Sources, dates};
use stocrates_sources::{self as sources, Keys, NotTaken, Tiingo};

/// What stands under the section's title.
pub const ABOUT: &str = "Where prices come from. A source that is switched off is never asked. A \
                         key stays on this Mac and is sent only to the source it is for.";

#[derive(Debug, Clone)]
pub enum Message {
    Turn(DataSource, bool),
    /// Tiingo's key as typed so far.
    Type(String),
    /// The typed key is tried and, when it works, kept.
    Save,
    Tried(Result<(), NotTaken>),
    Forget(DataSource),
}

fn say(message: Message) -> Window {
    Window::Sources(message)
}

pub struct Page {
    paths: Paths,
    keys: Keys,
    tiingo: Option<Arc<Tiingo>>,
    sources: Sources,
    typed: String,
    trying: bool,
    /// Why the last key was not taken.
    trouble: Option<NotTaken>,
    changed: bool,
    /// A failure to write a file or a key, for the window to show.
    pub failure: Option<Failure>,
}

impl Page {
    pub fn new(settings: &Settings, paths: &Paths) -> Self {
        Self {
            paths: paths.clone(),
            keys: Keys::of(settings, paths),
            tiingo: Tiingo::new(settings, paths).ok().map(Arc::new),
            sources: Sources::load(paths),
            typed: String::new(),
            trying: false,
            trouble: None,
            changed: false,
            failure: None,
        }
    }

    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    /// Whether prices come from somewhere else now. It says so once.
    pub fn changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    fn take(&mut self, sources: Sources) {
        self.changed |= sources != self.sources;
        self.sources = sources;
    }

    pub fn update(&mut self, message: Message) -> Task<Window> {
        match message {
            Message::Turn(source, on) => {
                let mut sources = self.sources.clone();
                sources.turn(source, on);
                match sources.save(&self.paths) {
                    Ok(()) => self.take(sources),
                    Err(failure) => self.failure = Some(failure),
                }
            }
            Message::Type(typed) => {
                self.typed = typed;
                self.trouble = None;
            }
            Message::Save => {
                let Some(tiingo) = self.tiingo.clone().filter(|_| !self.trying) else {
                    return Task::none();
                };
                self.trying = true;
                self.trouble = None;
                let (keys, paths) = (self.keys.clone(), self.paths.clone());
                let typed = self.typed.clone();
                return Task::perform(
                    async move { sources::take_key(&tiingo, &keys, &paths, &typed).await },
                    |tried| say(Message::Tried(tried)),
                );
            }
            Message::Tried(tried) => {
                self.trying = false;
                match tried {
                    Ok(()) => {
                        self.typed.clear();
                        self.take(Sources::load(&self.paths));
                    }
                    Err(trouble) => self.trouble = Some(trouble),
                }
            }
            Message::Forget(source) => match sources::drop_key(&self.keys, &self.paths, source) {
                Ok(()) => self.take(Sources::load(&self.paths)),
                Err(failure) => self.failure = Some(failure),
            },
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, skin: Skin) -> Element<'a, Window> {
        let yahoo = self.sources.is_on(DataSource::Yahoo);
        let mut parts = column![].spacing(6);
        if !self.sources.any_closes() {
            parts = parts.push(rows(
                vec![
                    row![
                        skin::icon(Icon::Warning, 16.0, skin.notice),
                        text(
                            "No source gives closing prices now. Your holdings keep their last \
                             figures."
                        )
                        .size(13)
                        .color(skin.ink),
                    ]
                    .spacing(10)
                    .align_y(Center)
                    .into(),
                ],
                skin,
            ));
        }
        let of_yahoo = if yahoo {
            "Your holdings, and everything in the Watchlist. Needs no key. Yahoo does not offer \
             this to apps, so it can stop at any time."
        } else {
            "The Watchlist has no prices without it. Needs no key. Yahoo does not offer this to \
             apps, so it can stop at any time."
        };
        let of_hyperliquid = if yahoo {
            "What a share might cost now, by futures that trade day and night. The Watchlist \
             shows it and calls it simulated. Needs no key."
        } else {
            "What a share might cost now, by futures that trade day and night. It builds on \
             Yahoo's last prices, so it rests while Yahoo is off."
        };
        parts
            .push(heading("Prices", skin))
            .push(rows(
                vec![
                    self.line(DataSource::Yahoo, of_yahoo, skin),
                    self.tiingo(skin),
                ],
                skin,
            ))
            .push(heading("While the exchanges are closed", skin))
            .push(rows(
                vec![self.line(DataSource::Hyperliquid, of_hyperliquid, skin)],
                skin,
            ))
            .into()
    }

    /// A source: what it gives, and its switch.
    fn line<'a>(
        &'a self,
        source: DataSource,
        about: &'static str,
        skin: Skin,
    ) -> Element<'a, Window> {
        let turn = move |on| say(Message::Turn(source, on));
        row![
            column![
                text(source.title()).size(13).font(MEDIUM).color(skin.ink),
                small(about, skin)
            ]
            .spacing(2)
            .width(Fill),
            skin::switch(
                self.sources.is_on(source),
                self.sources.can_ask(source).then_some(turn),
                skin
            ),
        ]
        .spacing(16)
        .align_y(Center)
        .into()
    }

    /// Tiingo, with its key: the field for one, or word of the one it has.
    fn tiingo<'a>(&'a self, skin: Skin) -> Element<'a, Window> {
        let source = DataSource::Tiingo;
        let about = "Closing prices of US shares, ETFs and mutual funds, each evening. It steps \
                     in for what Yahoo does not give, and is asked alone when Yahoo is off. Needs \
                     a key of your own: the free one covers 50 holdings an hour.";
        let key = match self.sources.key_saved(source) {
            Some(at) => {
                let day = dates::short_text(dates::new_york_date(at));
                let place = if self.keys.in_keychain() {
                    " in the keychain"
                } else {
                    ""
                };
                row![
                    text(format!("Key saved{place} on {day}"))
                        .size(12)
                        .color(skin.ink)
                        .width(Fill),
                    push_button(
                        "Remove Key",
                        Press::Plain,
                        Some(say(Message::Forget(source))),
                        skin
                    ),
                ]
            }
            None => {
                let ready = !self.trying && !self.typed.trim().is_empty();
                let page = source.key_page().unwrap_or_default().to_string();
                row![
                    field(
                        "Paste your key",
                        &self.typed,
                        |typed| say(Message::Type(typed)),
                        skin
                    )
                    .secure(true)
                    .on_submit_maybe(ready.then(|| say(Message::Save)))
                    .width(Fill),
                    push_button(
                        if self.trying {
                            "Checking\u{2026}"
                        } else {
                            "Save"
                        },
                        Press::Default,
                        ready.then(|| say(Message::Save)),
                        skin
                    ),
                    push_button("Get a Key", Press::Plain, Some(Window::Page(page)), skin),
                ]
            }
        };
        let mut part = column![
            self.line(source, about, skin),
            key.spacing(8).align_y(Center)
        ]
        .spacing(10);
        if let Some(trouble) = &self.trouble {
            part = part.push(text(why(trouble)).size(11).color(skin.notice));
        }
        part.into()
    }
}

/// Why a key was not taken, and what to do about it.
fn why(trouble: &NotTaken) -> String {
    match trouble {
        NotTaken::NoKey => "This is not a key. Copy it from your account at Tiingo.".to_string(),
        NotTaken::Source(PriceFailure::KeyRefused) => {
            "Tiingo does not accept this key. Copy it again from your account there.".to_string()
        }
        NotTaken::Source(PriceFailure::Network) => {
            "Tiingo could not be reached, so the key was not saved. Check the connection and try \
             again."
                .to_string()
        }
        NotTaken::Source(_) => {
            "Tiingo's answer could not be read, so the key was not saved. Try again later."
                .to_string()
        }
        NotTaken::Unsaved(failure) => {
            format!("The key works, but it was not saved. {}", failure.sentence)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    #[test]
    fn a_key_is_typed_tried_and_then_gone_from_the_screen() {
        let root = tempfile::tempdir().unwrap();
        let (paths, settings) = (Paths::under(root.path()), Settings::default());
        let mut page = Page::new(&settings, &paths);
        let tiingo = DataSource::Tiingo;
        // Without a key there is nothing to switch on.
        let _ = page.update(Message::Turn(tiingo, true));
        assert!(!page.sources().is_on(tiingo));
        let _ = page.update(Message::Type("wrong".to_string()));
        assert_eq!(page.update(Message::Save).units(), 1);
        // While it is tried, a second press does nothing.
        assert_eq!(page.update(Message::Save).units(), 0);
        let refused = NotTaken::Source(PriceFailure::KeyRefused);
        let _ = page.update(Message::Tried(Err(refused)));
        let words = why(page.trouble.as_ref().unwrap());
        assert!(words.starts_with("Tiingo does not accept"), "{words}");
        // What was typed stays, to be put right, and typing takes the words away.
        assert_eq!(page.typed, "wrong");
        let _ = page.update(Message::Type("right".to_string()));
        assert!(page.trouble.is_none());

        // The key works: this is what the task leaves behind.
        let keys = Keys::of(&settings, &paths);
        keys.save(tiingo, "right").unwrap();
        let mut sources = Sources::load(&paths);
        sources.note_key(tiingo, OffsetDateTime::now_utc());
        sources.save(&paths).unwrap();
        let _ = page.changed();
        let _ = page.update(Message::Tried(Ok(())));
        assert!(page.typed.is_empty() && page.sources().is_on(tiingo));
        // It says once that something changed.
        assert!(page.changed() && !page.changed());

        let _ = page.update(Message::Forget(tiingo));
        assert!(page.changed() && !page.sources().is_on(tiingo));
        assert_eq!(keys.read(tiingo), None);
    }
}
