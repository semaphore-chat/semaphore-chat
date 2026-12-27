//! Rules switched off one at a time, so the runs show that each is noticed. Test builds only:
//! `E2EE_SWITCH=<name>` (`scripts/rules-switches.sh`).

#[cfg(test)]
pub(super) fn off(name: &str) -> bool {
    static OFF: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    OFF.get_or_init(|| std::env::var("E2EE_SWITCH").unwrap_or_default()) == name
}

#[cfg(not(test))]
#[inline(always)]
pub(super) fn off(_: &str) -> bool {
    false
}
