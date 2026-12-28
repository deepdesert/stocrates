//! The page of AI accounts, and the quotas in the bar.

use crate::drawn::still;
use crate::*;
use stocrates_ai::Model;
use stocrates_ai::sign_in::{Step as SignIn, Trouble};

fn does(app: &mut App<ReplayPrices>, message: ai::Message) {
    let _ = app.update(Message::Ai(message));
}

fn login_of(email: &str) -> Login {
    Login {
        signed_in: true,
        email: Some(email.to_string()),
        plan: Some("Plus".to_string()),
        ..Login::default()
    }
}

/// The app with the page of accounts open and one account added to Codex. Gives
/// the account's id.
fn with_account(folder: &Path) -> (App<ReplayPrices>, String) {
    let mut app = signed_in(folder);
    let _ = app.update(Message::Settings(Section::Ai));
    // In a build of one's own Claude has the same button, further up.
    does(&mut app, ai::Message::Add(Provider::Codex));
    assert!(shows(&app, "Getting the sign-in page\u{2026}"));
    let page = "https://example.com/login".to_string();
    does(&mut app, ai::Message::Step(1, SignIn::Link(page.clone())));
    assert!(shows(&app, "Sign in to Codex") && shows(&app, "Open Browser"));
    let copied = run(&mut app, Message::Ai(ai::Message::CopyLink));
    assert_eq!(copied.as_deref(), Some(page.as_str()));
    assert!(shows(&app, "Copied"));
    let done = SignIn::Done(login_of("second@example.com"));
    does(&mut app, ai::Message::Step(1, done));
    assert!(shows(&app, "second@example.com") && !shows(&app, "Open Browser"));
    let file = Paths::under(folder).ai_accounts_file();
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let id = saved["accounts"][0]["id"].as_str().unwrap().to_string();
    (app, id)
}

#[test]
fn an_account_is_added_named_and_taken_into_use() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, id) = with_account(root.path());
    assert!(reads(&app).contains("1 account"));
    does(&mut app, ai::Message::StartName(id.clone()));
    does(&mut app, ai::Message::Name("Work".to_string()));
    does(&mut app, ai::Message::EndName);
    assert!(shows(&app, "Work"));
    // The login outside the app was in use, and still is.
    press(&mut app, "Switch");
    let all = reads(&app);
    assert!(all.contains("Work\nActive\n"), "{all}");
    does(&mut app, ai::Message::AskRemove(id));
    let words = "The app then uses the login Codex CLI has outside it.";
    let asked = reads(&app);
    assert!(asked.contains("Remove this Codex account?"), "{asked}");
    assert!(
        asked.contains("The app then uses the login "),
        "{words}\n{asked}"
    );
}

#[test]
fn an_account_that_is_signed_out_signs_in_again_as_itself() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, id) = with_account(root.path());
    let out = Said {
        login: Login::default(),
        usage: None,
    };
    let who = Who::account(Provider::Codex, id);
    does(&mut app, ai::Message::Looked(who, Some(out)));
    assert!(shows(&app, "Sign in again to use this account."));
    press(&mut app, "Sign In");
    let link = SignIn::Link("https://example.com/again".to_string());
    does(&mut app, ai::Message::Step(2, link));
    assert!(shows(&app, "Sign in as second@example.com"));
    does(&mut app, ai::Message::Cancel);
    assert!(!shows(&app, "Sign in as second@example.com"));
    // One that comes to nothing says why, until that was read.
    press(&mut app, "Sign In");
    let before = reads(&app);
    does(
        &mut app,
        ai::Message::Step(3, SignIn::Failed(Trouble::NotOffered)),
    );
    let after = reads(&app);
    assert!(!after.contains("Getting the sign-in page") && after != before);
    does(&mut app, ai::Message::Dismiss);
    assert_ne!(reads(&app), after);
}

#[test]
fn a_program_that_is_silent_or_has_no_quota_says_so() {
    let root = tempfile::tempdir().unwrap();
    let mut app = signed_in(root.path());
    let _ = app.update(Message::Settings(Section::Ai));
    let of = |provider: Provider| Who::outside(provider);
    does(
        &mut app,
        ai::Message::Version(Provider::Codex, Some("1.2.3".to_string())),
    );
    assert!(reads(&app).contains(" 1.2.3\n"));
    let without = Said {
        login: login_of("sam@example.com"),
        usage: None,
    };
    does(
        &mut app,
        ai::Message::Looked(of(Provider::Codex), Some(without)),
    );
    let empty = Said {
        login: login_of("sam@example.com"),
        usage: Some(Usage { limits: Vec::new() }),
    };
    does(
        &mut app,
        ai::Message::Looked(of(Provider::Claude), Some(empty)),
    );
    let all = reads(&app);
    assert!(all.contains("This login has no quota"), "{all}");
    assert!(all.contains("No quota"), "{all}");
    // One that is signed out leads from the bar to this page.
    let out = Said {
        login: Login::default(),
        usage: None,
    };
    does(
        &mut app,
        ai::Message::Looked(of(Provider::Codex), Some(out)),
    );
    assert!(reads(&app).contains("Not signed in outside this app."));
}

#[test]
fn a_program_that_never_answers_is_not_waited_for() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    for provider in [Provider::Claude, Provider::Codex] {
        let silent = ai::Message::Looked(Who::outside(provider), None);
        does(&mut app, silent);
    }
    let _ = app.update(Message::Settings(Section::Ai));
    // A page that is opened asks again. Then they are silent once more.
    for provider in [Provider::Claude, Provider::Codex] {
        does(&mut app, ai::Message::Looked(Who::outside(provider), None));
    }
    assert!(reads(&app).contains(" did not answer"), "{}", reads(&app));
}

#[test]
fn a_limit_says_when_it_starts_again_in_the_programs_words() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    let mut session = limit("Session", 12.0);
    session.resets = Some("at 5 pm".to_string());
    says(&mut app, Provider::Claude, login("Ultra", vec![session]));
    press(&mut app, "12%");
    let all = reads(&app);
    assert!(all.contains("resets at 5 pm"), "{all}");
    assert!(all.contains("Updated just now"), "{all}");
}

#[test]
fn the_models_of_the_plan_can_be_chosen_for_the_chat() {
    let root = tempfile::tempdir().unwrap();
    let mut app = signed_in(root.path());
    press(&mut app, "Chat");
    let without = still(&app);
    let model = |id: &str, usual: bool, efforts: &[&str]| Model {
        id: id.to_string(),
        name: id.to_uppercase(),
        about: String::new(),
        efforts: efforts.iter().map(|e| e.to_string()).collect(),
        usual,
        earlier: false,
    };
    let models = vec![
        model("large", true, &["low", "xhigh"]),
        model("small", false, &[]),
    ];
    let who = Who::outside(Provider::Claude);
    does(&mut app, ai::Message::Models(who.clone(), Some(models)));
    // A menu for the model comes, and one for how hard it thinks.
    let large = still(&app);
    assert!(large.differs(&without) > 200);
    let pick = ai::Message::Model(Provider::Claude, Some("small".to_string()));
    does(&mut app, pick);
    // This one cannot be told how hard to think, so there is one menu.
    let small = still(&app);
    assert!(small.differs(&large) > 200 && small.differs(&without) > 100);
    does(&mut app, ai::Message::Model(Provider::Claude, None));
    assert_eq!(still(&app).differs(&large), 0);
    let hard = ai::Message::Effort(Provider::Claude, Some("xhigh".to_string()));
    does(&mut app, hard);
    assert!(still(&app).differs(&large) > 20);
    // Without word of its models there is nothing to choose.
    does(&mut app, ai::Message::Models(who, None));
    assert_eq!(still(&app).differs(&without), 0);
}
