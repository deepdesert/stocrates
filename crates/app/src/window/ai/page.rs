//! AI Accounts, a section of Settings. Each program has a box: its accounts,
//! each with how much of its plan is used, and the one in use is marked.

use super::super::Message as Window;
use super::super::format::count;
use super::super::settings::rows;
use super::super::skin::{
    self, Icon, MEDIUM, Press, STRONG, Skin, badge, field, push_button, small, tool_button,
};
use super::{Ai, Message, Standing, Who, adds, say};
use iced::widget::{Space, column, container, row, text};
use iced::{Background, Center, Element, Fill, Theme};
use stocrates_ai::Provider;

/// The name of the field that an account's name is typed in.
pub const NAME: &str = "account-name";

/// The line under the title of the section.
pub const ABOUT: &str = "The AI features run Claude Code or Codex, the programs on this Mac, with the account you \
     choose here. Each account you add gets a folder of its own, so the login you use outside this \
     app stays as it is. You sign in on the maker's page: this app never sees your password or \
     your login. Of Antigravity it only shows the quota, because Google lets no other app get \
     its answers from there.";

impl Ai {
    pub fn page<'a>(&'a self, skin: Skin) -> Element<'a, Window> {
        let mut parts = column![].spacing(14);
        for provider in Provider::ALL {
            let mut part = column![].spacing(8);
            if let Some((of, trouble)) = &self.trouble
                && *of == provider
            {
                part = part.push(skin::notice(trouble, say(Message::Dismiss), skin));
            }
            let mut lines = vec![self.head(provider, skin)];
            if self.programs.contains_key(&provider) {
                if self
                    .signing_in
                    .as_ref()
                    .is_some_and(|s| s.provider == provider)
                {
                    lines.push(self.signing(provider, skin));
                }
                for who in self.everyone(provider) {
                    lines.push(self.line(who, skin));
                }
            }
            parts = parts.push(part.push(rows(lines, skin)));
        }
        parts.into()
    }

    /// The first line of a program's box: whose it is, how many accounts there
    /// are, and the way to add one or, without the program, to get it.
    fn head<'a>(&'a self, provider: Provider, skin: Skin) -> Element<'a, Window> {
        let here = self.programs.contains_key(&provider);
        let program = provider.program_title();
        let about = if here {
            let mut about = match self.accounts.of(provider).count() {
                _ if !provider.keeps_accounts() => "One login for the whole Mac".to_string(),
                0 if !adds(provider) => format!("The app uses the login that {program} has"),
                0 => "No account added yet".to_string(),
                n => count(n, "account", "accounts"),
            };
            if let Some(version) = self.versions.get(&provider) {
                about.push_str(&format!(", {program} {version}"));
            }
            about
        } else {
            format!("{program} is not on this Mac. Everything else in the app works without it.")
        };
        let mut line = row![
            skin::mark(provider, 18.0, here, skin),
            column![
                text(provider.title()).size(14).font(STRONG).color(if here {
                    skin.ink
                } else {
                    skin.ink2
                }),
                small(about, skin)
            ]
            .spacing(1)
            .width(Fill),
        ]
        .spacing(10)
        .align_y(Center);
        if !here {
            return line
                .push(push_button(
                    "How to Install",
                    Press::Plain,
                    Some(say(Message::Get(provider))),
                    skin,
                ))
                .push(tool_button(
                    Icon::Refresh,
                    "Look for it again",
                    Some(say(Message::LookAgain)),
                    skin,
                ))
                .into();
        }
        line = line.push(tool_button(
            Icon::Refresh,
            "Ask for the quotas again",
            Some(say(Message::Refresh(Some(provider)))),
            skin,
        ));
        if adds(provider) {
            line = line.push(push_button(
                "Add Account",
                Press::Default,
                self.signing_in
                    .is_none()
                    .then(|| say(Message::Add(provider))),
                skin,
            ));
        }
        line.into()
    }

    /// A sign-in that waits for the browser.
    fn signing<'a>(&'a self, provider: Provider, skin: Skin) -> Element<'a, Window> {
        let signing_in = self.signing_in.as_ref();
        let ready = signing_in.is_some_and(|s| s.link.is_some());
        let copied = signing_in.is_some_and(|s| s.copied);
        let again = signing_in
            .and_then(|s| s.again.as_ref())
            .and_then(|id| self.accounts.get(id));
        let (title, about) = match (again, ready) {
            (_, false) => (
                "Getting the sign-in page\u{2026}".to_string(),
                format!(
                    "{} makes a link to {}'s sign-in page.",
                    provider.program_title(),
                    provider.maker()
                ),
            ),
            (Some(account), true) => (
                format!("Sign in as {}", account.email),
                "The account is used again once you approve it in the browser.".to_string(),
            ),
            (None, true) => (
                format!("Sign in to {}", provider.title()),
                "The account is added once you approve it in the browser. For a second account, \
                 copy the link into a private window."
                    .to_string(),
            ),
        };
        container(
            row![
                column![
                    text(title).size(13).font(MEDIUM).color(skin.ink),
                    small(about, skin)
                ]
                .spacing(2)
                .width(Fill),
                push_button(
                    "Open Browser",
                    Press::Default,
                    ready.then(|| say(Message::OpenLink)),
                    skin
                ),
                push_button(
                    if copied { "Copied" } else { "Copy Link" },
                    Press::Plain,
                    ready.then(|| say(Message::CopyLink)),
                    skin
                ),
                tool_button(
                    Icon::Close,
                    "Cancel the sign-in",
                    Some(say(Message::Cancel)),
                    skin
                ),
            ]
            .spacing(8)
            .align_y(Center),
        )
        .padding([8, 10])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(skin.hover)),
            border: iced::border::rounded(8.0),
            ..container::Style::default()
        })
        .into()
    }

    /// One login: what it goes by, how much of its plan is used, and what can
    /// be done with it.
    fn line<'a>(&'a self, who: Who, skin: Skin) -> Element<'a, Window> {
        let standing = self.standing(&who);
        let in_use = self.is_in_use(&who);
        let account = who.account.as_deref().and_then(|id| self.accounts.get(id));
        let typed = self
            .naming
            .as_ref()
            .filter(|(id, _)| who.account.as_ref() == Some(id))
            .map(|(_, name)| name);
        let name: Element<'a, Window> = match typed {
            Some(typed) => field(
                account.map_or("Name", |a| a.email.as_str()),
                typed,
                |name| say(Message::Name(name)),
                skin,
            )
            .id(iced::widget::Id::new(NAME))
            .on_submit(say(Message::EndName))
            .width(240)
            .into(),
            None => {
                let mut name = row![text(self.title(&who)).size(13).font(MEDIUM).color(skin.ink)]
                    .spacing(8)
                    .align_y(Center);
                if in_use {
                    name = name.push(badge("Active", skin.accent));
                }
                name.into()
            }
        };
        let (about, tone) = match (account, standing) {
            (Some(_), Standing::SignedOut) => (
                "Sign in again to use this account.".to_string(),
                skin.notice,
            ),
            (Some(account), _) => (account.about(), skin.ink2),
            (None, _) => (self.about_outside(&who), skin.ink2),
        };
        let mut line = row![
            column![name, text(about).size(11).color(tone)]
                .spacing(2)
                .width(Fill),
            self.quota_of(&who, skin),
        ]
        .spacing(12)
        .align_y(Center);
        let action: Element<'a, Window> = match (&who.account, standing) {
            (Some(id), Standing::SignedOut) if adds(who.provider) => push_button(
                "Sign In",
                Press::Plain,
                self.signing_in
                    .is_none()
                    .then(|| say(Message::Again(id.clone()))),
                skin,
            ),
            _ if in_use => Space::new().into(),
            (_, standing) => push_button(
                "Switch",
                Press::Plain,
                (standing == Standing::SignedIn).then(|| say(Message::Choose(who.clone()))),
                skin,
            ),
        };
        line = line.push(container(action).width(76).align_x(iced::Right));
        let more: Element<'a, Window> = match who.account {
            Some(id) => tool_button(
                Icon::More,
                "Rename, sign in again or remove",
                Some(say(Message::Menu(id))),
                skin,
            ),
            None => Space::new().into(),
        };
        line.push(container(more).width(34)).into()
    }

    /// The line under the login that a program has outside the app.
    fn about_outside(&self, who: &Who) -> String {
        let provider = who.provider;
        let program = provider.program_title();
        let how = format!(
            "To change that, type \u{201C}{}\u{201D} in the Terminal app.",
            provider.login_words()
        );
        match (self.standing(who), provider.keeps_accounts()) {
            (Standing::SignedOut, true) => format!("Not signed in outside this app. {how}"),
            (Standing::SignedOut, false) => format!("Not signed in. {how}"),
            (_, true) => {
                let plan = self.plan(who).map(|plan| format!(", {plan}"));
                format!(
                    "The login {program} has outside this app{}",
                    plan.unwrap_or_default()
                )
            }
            (_, false) => format!("The login {} has on this Mac", provider.title()),
        }
    }

    /// How much of a login's plan is used, on one line.
    fn quota_of<'a>(&self, who: &Who, skin: Skin) -> Element<'a, Window> {
        let limit = self.usage(who).and_then(|usage| usage.tightest());
        let Some(limit) = limit.filter(|_| self.standing(who) == Standing::SignedIn) else {
            return container(small(self.no_quota(who), skin))
                .width(220)
                .align_x(iced::Right)
                .into();
        };
        // Some limits have a long name. The panel has room for it.
        let name = Some(limit.name.clone()).filter(|name| name.chars().count() <= 10);
        row![
            Space::new().width(Fill),
            small(name.unwrap_or_default(), skin),
            container(skin::gauge(
                self.share(limit) / 100.0,
                skin.quota_plain(limit.used),
                5.0,
                skin
            ))
            .width(84),
            container(
                text(self.share_words(limit))
                    .size(12)
                    .font(MEDIUM)
                    .color(skin.ink)
            )
            .width(66)
            .align_x(iced::Right),
        ]
        .width(220)
        .spacing(8)
        .align_y(Center)
        .into()
    }

    /// The question before an account is removed.
    pub fn question<'a>(&'a self, skin: Skin) -> Option<Element<'a, Window>> {
        let account = self.accounts.get(self.removing.as_deref()?)?;
        let provider = account.provider;
        let next = if self.is_in_use(&Who::account(provider, &account.id)) {
            format!(
                " The app then uses the login {} has outside it.",
                provider.program_title()
            )
        } else {
            String::new()
        };
        Some(
            skin::sheet(
                column![
                    text(format!("Remove this {} account?", provider.title()))
                        .size(15)
                        .font(STRONG)
                        .color(skin.ink),
                    text(account.title()).size(13).font(MEDIUM).color(skin.ink),
                    text(format!(
                        "Its folder in this app is deleted and its login is signed out. Your \
                         account at {} stays, and so does every login outside this app.{next}",
                        provider.maker()
                    ))
                    .size(12)
                    .color(skin.ink2),
                    Space::new().height(6),
                    row![
                        Space::new().width(Fill),
                        push_button("Cancel", Press::Plain, Some(say(Message::Keep)), skin),
                        push_button("Remove", Press::Danger, Some(say(Message::Remove)), skin),
                    ]
                    .spacing(8),
                ]
                .spacing(8),
                skin,
            )
            .width(420)
            .into(),
        )
    }
}
