//! Unit tests for `src/update.rs`. Compiled as its `tests` module through the `#[path]` there, so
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
