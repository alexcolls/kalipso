//! Unit tests for `src/footer/update.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

#[test]
fn only_a_higher_plain_version_is_newer() {
    assert!(newer("v0.6.0", "0.5.0"));
    assert!(newer("v0.5.10", "0.5.9"), "numbers, not text");
    assert!(newer("v1.0.0", "0.99.99"));
    assert!(!newer("v0.5.0", "0.5.0"));
    assert!(!newer("v0.4.9", "0.5.0"));
    assert!(!newer("v0.6.0-rc1", "0.5.0"), "pre-releases aren't offered");
    assert!(!newer("releases", "0.5.0"), "no release yet");
    assert!(!newer("", "0.5.0"));
}

#[test]
fn an_answer_in_one_tab_stands_for_the_others() {
    let config = crate::test_support::dir("update-answer").join("config.json");
    assert_eq!(last_answer(&config), None, "nothing answered yet");
    answer(&config, "v9.0.0");
    let answered = last_answer(&config).expect("answered");
    assert!(still_answered(&answered, "v9.0.0"), "a no lasts the hour");
    assert!(
        !still_answered(&answered, "v9.1.0"),
        "a newer release asks again"
    );
    let old = (
        answered.0.clone(),
        answered.1 - Duration::from_secs(60 * 60),
    );
    assert!(
        !still_answered(&old, "v9.0.0"),
        "the next hourly check asks again"
    );
}
