//! Interface language. Russian and English texts sit side by side where they are used.
//! Phrases exchanged with the agents and the task flow are a protocol and stay Russian.
use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// Picks the Russian or the English text.
macro_rules! tr {
    ($ru:expr, $en:expr $(,)?) => {
        if crate::i18n::english() { $en } else { $ru }
    };
}

/// `format!` with a Russian and an English template.
macro_rules! trf {
    ($ru:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if crate::i18n::english() {
            format!($en $(, $arg)*)
        } else {
            format!($ru $(, $arg)*)
        }
    };
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

pub fn set_english(english: bool) {
    ENGLISH.store(english, Ordering::Relaxed);
}

/// Sets the language from `CCT_LANG`, the saved choice or the system locale, in this order.
pub fn init(saved: Option<&str>) {
    let variable = |name| std::env::var(name).ok();
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(variable)
        .find(|value| !value.is_empty());
    set_english(choose(
        variable("CCT_LANG").as_deref(),
        saved,
        locale.as_deref(),
    ));
}

fn choose(forced: Option<&str>, saved: Option<&str>, locale: Option<&str>) -> bool {
    [forced, saved]
        .into_iter()
        .flatten()
        .find_map(|value| match value {
            "en" => Some(true),
            "ru" => Some(false),
            _ => None,
        })
        .unwrap_or_else(|| !locale.is_some_and(|locale| locale.starts_with("ru")))
}

#[test]
fn language_follows_override_choice_and_locale() {
    for (forced, saved, locale, english) in [
        (Some("en"), Some("ru"), Some("ru_RU.UTF-8"), true),
        (Some("ru"), Some("en"), None, false),
        (Some("de"), Some("ru"), Some("en_US.UTF-8"), false),
        (None, Some("en"), Some("ru_RU.UTF-8"), true),
        (None, None, Some("ru_RU.UTF-8"), false),
        (None, None, Some("C.UTF-8"), true),
        (None, None, None, true),
    ] {
        assert_eq!(choose(forced, saved, locale), english);
    }
}
