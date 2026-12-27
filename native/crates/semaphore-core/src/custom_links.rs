//! A community's custom invite link: the shared name rules (`shared/src/customLink.ts`) and the
//! words the native apps show.

use crate::model::RegistrationMode;
use crate::wording;

pub const CUSTOM_LINK_MIN_LENGTH: usize = 3;
pub const CUSTOM_LINK_MAX_LENGTH: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CustomLinkProblem {
    Characters,
    Short,
    Long,
    Hyphens,
}

/// The first thing wrong with a lower-case name, or `None` if it may be used.
pub fn custom_link_problem(name: &str) -> Option<CustomLinkProblem> {
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Some(CustomLinkProblem::Characters);
    }
    let length = name.chars().count();
    if length < CUSTOM_LINK_MIN_LENGTH {
        return Some(CustomLinkProblem::Short);
    }
    if length > CUSTOM_LINK_MAX_LENGTH {
        return Some(CustomLinkProblem::Long);
    }
    if name.starts_with('-') || name.ends_with('-') || name.contains("--") {
        return Some(CustomLinkProblem::Hyphens);
    }
    None
}

pub fn custom_link_problem_text(problem: CustomLinkProblem) -> String {
    match problem {
        CustomLinkProblem::Characters => wording::CUSTOM_LINK_BAD_CHARACTERS.to_owned(),
        CustomLinkProblem::Short => wording::CUSTOM_LINK_TOO_SHORT.to_owned(),
        CustomLinkProblem::Long => wording::CUSTOM_LINK_TOO_LONG.to_owned(),
        CustomLinkProblem::Hyphens => wording::CUSTOM_LINK_BAD_HYPHENS.to_owned(),
    }
}

pub fn custom_link_note(mode: RegistrationMode, has_provider: bool) -> String {
    wording::custom_link_note(mode, has_provider)
}

pub fn custom_link_change_warning(old: &str) -> String {
    wording::custom_link_change_warning(old)
}

pub fn custom_link_turn_off_text(name: &str) -> String {
    wording::custom_link_turn_off_text(name)
}

pub fn custom_link_joined(uses: u32) -> String {
    wording::custom_link_joined(uses)
}

pub fn custom_link_sign_in_text(has_provider: bool) -> String {
    wording::custom_link_sign_in_text(has_provider)
}

pub fn custom_link_no_account_text(
    mode: RegistrationMode,
    provider_button: Option<&str>,
) -> String {
    wording::custom_link_no_account_text(mode, provider_button)
}
