//! Moderation rules and the words that name a server value, shared by every client. What core
//! says a user may do to a member is `ModerationTargetView`; this picks each action's reason.

use crate::model::{ModerationActionKind, ModerationTargetView, NotAllowed};

/// The reason's soft cap, in characters. The server sets none; this keeps the log readable.
pub const REASON_MAX: usize = 512;
/// The ban dialog's temporary length until one is picked (the web's 1 day).
pub const BAN_DEFAULT_SECONDS: u32 = 86_400;
/// The timeout dialog's length until one is picked (the web's 10 minutes).
pub const TIMEOUT_DEFAULT_SECONDS: u32 = 600;

/// An action the moderation menu offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberAction {
    Kick,
    Timeout,
    RemoveTimeout,
    Ban,
    ChangeRoles,
}

/// Why `action` is off for this member, or `None` when it's on: core's reason for that action.
/// Where core gives none for an action that is off, its shared reason stands in, and failing that
/// the permission is taken to be missing. Lifting a timeout has no rank rule, so only self and a
/// missing permission stop it.
pub fn member_blocked(target: &ModerationTargetView, action: MemberAction) -> Option<NotAllowed> {
    if target.not_allowed == Some(NotAllowed::SelfTarget) {
        return Some(NotAllowed::SelfTarget);
    }
    let (allowed, own) = match action {
        MemberAction::Kick => (target.can_kick, target.kick_not_allowed),
        MemberAction::Timeout => (target.can_timeout, target.timeout_not_allowed),
        MemberAction::Ban => (target.can_ban, target.ban_not_allowed),
        MemberAction::ChangeRoles => (target.can_change_roles, target.roles_not_allowed),
        MemberAction::RemoveTimeout => (target.can_remove_timeout, None),
    };
    if allowed {
        return None;
    }
    let shared = match action {
        MemberAction::RemoveTimeout => None,
        MemberAction::ChangeRoles => target
            .not_allowed
            .filter(|reason| *reason == NotAllowed::Rank),
        _ => target.not_allowed,
    };
    Some(own.or(shared).unwrap_or(NotAllowed::Missing))
}

/// What a disabled item says under its label.
pub fn blocked_reason(reason: NotAllowed) -> &'static str {
    match reason {
        NotAllowed::Rank => "They rank the same as or above you",
        NotAllowed::SelfTarget => "You can't moderate yourself",
        NotAllowed::Missing => "You don't have permission",
    }
}

/// The web's `ACTION_CONFIG` label, for the log's chip and filter.
pub fn log_action_label(kind: ModerationActionKind) -> &'static str {
    match kind {
        ModerationActionKind::Ban => "Ban User",
        ModerationActionKind::Unban => "Unban User",
        ModerationActionKind::Kick => "Kick User",
        ModerationActionKind::Timeout => "Timeout User",
        ModerationActionKind::RemoveTimeout => "Remove Timeout",
        ModerationActionKind::DeleteMessage => "Delete Message",
        ModerationActionKind::PinMessage => "Pin Message",
        ModerationActionKind::UnpinMessage => "Unpin Message",
        ModerationActionKind::Unknown => "Other Action",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LoadState;

    fn target(
        (ban, kick, timeout, lift, roles): (bool, bool, bool, bool, bool),
        not_allowed: Option<NotAllowed>,
    ) -> ModerationTargetView {
        ModerationTargetView {
            state: LoadState::Ready,
            user_id: "u-4".into(),
            can_ban: ban,
            can_kick: kick,
            can_timeout: timeout,
            can_remove_timeout: lift,
            can_change_roles: roles,
            not_allowed,
            timed_out_until_ms: lift.then_some(1),
            ..ModerationTargetView::default()
        }
    }

    #[test]
    fn blocked_actions_carry_cores_reason() {
        use MemberAction::*;
        use NotAllowed::*;
        const ALL: [MemberAction; 5] = [Kick, Timeout, RemoveTimeout, Ban, ChangeRoles];
        let admin = target((true, true, true, true, true), None);
        let outranked = target((false, false, false, false, false), Some(Rank));
        let me = target((false, false, false, false, false), Some(SelfTarget));
        let member = target((false, false, false, false, false), Some(Missing));
        let kick_only = target((false, true, false, false, false), None);
        let lifts_outranked = target((false, false, false, true, false), Some(Rank));
        for action in ALL {
            assert_eq!(member_blocked(&admin, action), None, "{action:?}");
            assert_eq!(member_blocked(&me, action), Some(SelfTarget), "{action:?}");
            assert_eq!(member_blocked(&member, action), Some(Missing), "{action:?}");
        }
        let cases = [
            (&outranked, Kick, Some(Rank)),
            (&outranked, Ban, Some(Rank)),
            (&outranked, Timeout, Some(Rank)),
            (&outranked, ChangeRoles, Some(Rank)),
            (&outranked, RemoveTimeout, Some(Missing)),
            (&kick_only, Kick, None),
            (&kick_only, Ban, Some(Missing)),
            (&kick_only, Timeout, Some(Missing)),
            (&kick_only, ChangeRoles, Some(Missing)),
            (&lifts_outranked, RemoveTimeout, None),
        ];
        for (target, action, reason) in cases {
            assert_eq!(member_blocked(target, action), reason, "{action:?}");
        }
        assert_eq!(blocked_reason(Rank), "They rank the same as or above you");
        assert_eq!(blocked_reason(SelfTarget), "You can't moderate yourself");
        assert_eq!(blocked_reason(Missing), "You don't have permission");
    }

    #[test]
    fn per_action_reasons_win_over_the_shared_one() {
        use MemberAction::*;
        use NotAllowed::*;
        // Kick allowed; ban outranked; timeout missing; roles outranked; no shared reason.
        let mut mixed = target((false, true, false, false, false), None);
        mixed.ban_not_allowed = Some(Rank);
        mixed.timeout_not_allowed = Some(Missing);
        mixed.roles_not_allowed = Some(Rank);
        let cases = [
            (Kick, None),
            (Ban, Some(Rank)),
            (Timeout, Some(Missing)),
            (ChangeRoles, Some(Rank)),
            (RemoveTimeout, Some(Missing)),
        ];
        for (action, reason) in cases {
            assert_eq!(member_blocked(&mixed, action), reason, "{action:?}");
        }
        // A per-action reason beats the shared one; self beats everything.
        let mut outranked = target((false, false, false, false, false), Some(Rank));
        outranked.kick_not_allowed = Some(Missing);
        assert_eq!(member_blocked(&outranked, Kick), Some(Missing));
        assert_eq!(member_blocked(&outranked, Ban), Some(Rank));
        let mut me = target((false, false, false, false, false), Some(SelfTarget));
        me.ban_not_allowed = Some(Missing);
        assert_eq!(member_blocked(&me, Ban), Some(SelfTarget));
    }

    #[test]
    fn nothing_known_is_missing_and_roles_take_no_shared_missing() {
        use MemberAction::*;
        let empty = ModerationTargetView::default();
        for action in [Kick, Timeout, RemoveTimeout, Ban, ChangeRoles] {
            assert_eq!(member_blocked(&empty, action), Some(NotAllowed::Missing));
        }
        let view = ModerationTargetView {
            not_allowed: Some(NotAllowed::Missing),
            roles_not_allowed: Some(NotAllowed::Rank),
            can_remove_timeout: true,
            ..ModerationTargetView::default()
        };
        assert_eq!(member_blocked(&view, ChangeRoles), Some(NotAllowed::Rank));
        assert_eq!(member_blocked(&view, RemoveTimeout), None);
    }

    #[test]
    fn log_kinds_read_as_the_webs_labels() {
        use ModerationActionKind::*;
        assert_eq!(
            [
                Ban,
                Unban,
                Kick,
                Timeout,
                RemoveTimeout,
                DeleteMessage,
                PinMessage,
                UnpinMessage,
                Unknown
            ]
            .map(log_action_label),
            [
                "Ban User",
                "Unban User",
                "Kick User",
                "Timeout User",
                "Remove Timeout",
                "Delete Message",
                "Pin Message",
                "Unpin Message",
                "Other Action",
            ]
        );
    }
}
