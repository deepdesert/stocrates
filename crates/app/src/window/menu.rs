//! The menus the system draws: the menu bar, which `icing` fills, and the menu
//! that opens under the pointer. A Mac app's menus are the system's own, and the
//! window library has no way to make them, so they are built with the `muda`
//! crate.

use super::{Message, ai, chat, skills, stocks};
use iced::Task;
use iced::futures::Stream;

pub use icing::menu::SETTINGS;

/// A line of a menu that opens under the pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// The id says what the item does and to which symbol, as `watch ABC`.
    Item { id: String, label: String },
    /// A line across between two groups of items.
    Gap,
}

/// What the item with this id asks of the window. The word after the verb is a
/// symbol, the id of an AI account or of a conversation, or a skill's name.
pub fn message_of(id: &str) -> Option<Message> {
    let Some((verb, symbol)) = id.split_once(' ') else {
        return (id == SETTINGS).then_some(Message::OpenSettings);
    };
    let symbol = symbol.to_string();
    Some(match verb {
        "account-name" => Message::Ai(ai::Message::StartName(symbol)),
        "account-again" => Message::Ai(ai::Message::Again(symbol)),
        "account-remove" => Message::Ai(ai::Message::AskRemove(symbol)),
        "chat" => Message::Chat(chat::Message::Open(symbol)),
        "chat-delete" => Message::Chat(chat::Message::AskDelete),
        "skill-show" => Message::Skills(skills::Message::Show(symbol)),
        "skill-try" => Message::Skills(skills::Message::Try(symbol)),
        "skill-copy" => Message::Skills(skills::Message::Copy(symbol)),
        "skill-edit" => Message::Skills(skills::Message::Edit(symbol)),
        "skill-reveal" => Message::Skills(skills::Message::Reveal(symbol)),
        "skill-remove" => Message::Skills(skills::Message::AskRemove(symbol)),
        "show" => Message::ShowChart(symbol),
        "watch" => Message::Stocks(stocks::Message::Add(symbol)),
        "unwatch" => Message::Stocks(stocks::Message::Remove(symbol)),
        "page" => Message::Stocks(stocks::Message::Page(symbol)),
        "copy" => Message::Stocks(stocks::Message::CopySymbol(symbol)),
        "top" => Message::Stocks(stocks::Message::Shift(symbol, i32::MIN)),
        "up" => Message::Stocks(stocks::Message::Shift(symbol, -1)),
        "down" => Message::Stocks(stocks::Message::Shift(symbol, 1)),
        _ => return None,
    })
}

/// Opens a menu under the pointer. The choice comes back as a message.
#[cfg(target_os = "macos")]
pub fn pop_up(entries: Vec<Entry>) -> Task<Message> {
    iced::window::latest().then(move |id| match id {
        Some(id) => {
            let entries = entries.clone();
            iced::window::run(id, move |window| system::show(window, &entries)).discard()
        }
        None => Task::none(),
    })
}

/// Only macOS is built. Elsewhere there is no menu.
#[cfg(not(target_os = "macos"))]
pub fn pop_up(_entries: Vec<Entry>) -> Task<Message> {
    Task::none()
}

/// Fills the menu bar once the app is running.
pub fn install_once() {
    icing::menu::install_once(icing::menu::App {
        name: "Stocrates",
        version: env!("CARGO_PKG_VERSION"),
        copyright: Some("Copyright \u{A9} 2026 Haris Khan"),
    });
}

/// The choices made in the menus, as messages to the window.
pub fn events() -> impl Stream<Item = Message> {
    icing::menu::events(message_of)
}

#[cfg(target_os = "macos")]
mod system {
    use super::Entry;
    use iced::window::raw_window_handle::RawWindowHandle;
    use muda::{ContextMenu, Menu, MenuItem, PredefinedMenuItem};
    use std::cell::RefCell;

    thread_local! {
        /// The menu opened last. It is kept until the next one opens, since
        /// the system still points at it when it says what was chosen.
        static OPENED: RefCell<Option<Menu>> = const { RefCell::new(None) };
    }

    pub(super) fn build(entries: &[Entry]) -> Result<Menu, muda::Error> {
        let menu = Menu::new();
        for entry in entries {
            match entry {
                Entry::Item { id, label } => {
                    menu.append(&MenuItem::with_id(id.as_str(), label, true, None))?;
                }
                Entry::Gap => menu.append(&PredefinedMenuItem::separator())?,
            }
        }
        Ok(menu)
    }

    /// Shows a menu at the pointer, and returns when it is closed. The window
    /// library calls this on the main thread.
    pub(super) fn show(window: &dyn iced::window::Window, entries: &[Entry]) {
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return;
        };
        let Ok(menu) = build(entries) else {
            return;
        };
        // SAFETY: the handle is of the app's own window, which is open for as
        // long as this call borrows it, so its view is a valid `NSView`.
        unsafe {
            menu.show_context_menu_for_nsview(handle.ns_view.as_ptr(), None);
        }
        OPENED.with(|opened| opened.replace(Some(menu)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_items_id_says_what_it_does_and_to_what() {
        assert!(matches!(
            message_of("settings"),
            Some(Message::OpenSettings)
        ));
        assert!(
            matches!(message_of("show ^GSPC"), Some(Message::ShowChart(symbol)) if symbol == "^GSPC")
        );
        assert!(matches!(
            message_of("watch BRK-B"),
            Some(Message::Stocks(stocks::Message::Add(symbol))) if symbol == "BRK-B"
        ));
        assert!(matches!(
            message_of("down A"),
            Some(Message::Stocks(stocks::Message::Shift(symbol, 1))) if symbol == "A"
        ));
        assert!(matches!(
            message_of("account-remove 01a2"),
            Some(Message::Ai(ai::Message::AskRemove(id))) if id == "01a2"
        ));
        // The system's own items have ids that ask nothing of the window.
        for other in ["", "quit", "fly A"] {
            assert!(message_of(other).is_none(), "{other}");
        }
    }

    #[test]
    fn every_verb_of_a_menu_asks_for_something_with_its_word() {
        let verbs = [
            "account-name",
            "account-again",
            "account-remove",
            "chat",
            "chat-delete",
            "skill-show",
            "skill-try",
            "skill-copy",
            "skill-edit",
            "skill-reveal",
            "skill-remove",
            "show",
            "watch",
            "unwatch",
            "page",
            "copy",
            "top",
            "up",
            "down",
        ];
        for verb in verbs {
            let message = message_of(&format!("{verb} a-word"));
            let message = message.unwrap_or_else(|| panic!("{verb} asks for nothing"));
            // Which chat to delete is the one on screen, whatever the word says.
            let says = format!("{message:?}").contains("a-word");
            assert_eq!(says, verb != "chat-delete", "{verb}: {message:?}");
        }
    }
}
