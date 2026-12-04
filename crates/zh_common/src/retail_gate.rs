//! What a test does when the retail game data it needs is not installed.
//!
//! By default the test says so on stderr and returns, so a checkout without the game still runs
//! `cargo test`. With `ZH_REQUIRE_RETAIL=1` the same place fails instead, so a local gate cannot
//! pass by skipping every whole-game check. CI has no retail data and must not set it.
//!
//! Every retail skip goes through [`require_or_skip`] or the [`retail_skip!`] macro;
//! `scripts/check_retail_skips.py` fails on a bare `eprintln!("skipped...")` followed by `return`.

/// The environment variable that turns a retail skip into a failure.
pub const REQUIRE_RETAIL_VAR: &str = "ZH_REQUIRE_RETAIL";

/// Whether `value` (the variable's value, if set) asks for retail data to be required.
/// Unset, empty and `0` do not.
pub fn requires_retail(value: Option<&str>) -> bool {
    matches!(value, Some(v) if !v.is_empty() && v != "0")
}

/// Called where a test finds the retail data missing. Panics when `ZH_REQUIRE_RETAIL` is set;
/// otherwise prints `skipped: <what>` and returns, and the caller returns.
pub fn require_or_skip(what: &str) {
    let value = std::env::var(REQUIRE_RETAIL_VAR).ok();
    if requires_retail(value.as_deref()) {
        panic!("{REQUIRE_RETAIL_VAR} is set, but {what}");
    }
    eprintln!("skipped: {what}");
}

/// `retail_skip!("the game is not installed")`: [`require_or_skip`] with format arguments.
#[macro_export]
macro_rules! retail_skip {
    ($($arg:tt)*) => {
        $crate::retail_gate::require_or_skip(&format!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_non_zero_value_requires_retail() {
        assert!(!requires_retail(None));
        assert!(!requires_retail(Some("")));
        assert!(!requires_retail(Some("0")));
        assert!(requires_retail(Some("1")));
        assert!(requires_retail(Some("yes")));
    }
}
