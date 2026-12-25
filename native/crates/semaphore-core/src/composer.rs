//! The message box's rules about who may post, and the words for why not. Both apps use them.

use std::time::Duration;

use crate::model::ChannelPermissions;
use crate::wording::format_time_left;

/// Why the reader may not post in a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostRefusal {
    /// A community timeout with this long to run. It wins over the permissions.
    TimedOut { left: Duration },
    /// No permission, and no role to name.
    NoPermission,
    /// Only the posting roles may post.
    ReadOnly,
}

/// `useComposerAvailability`. `may_post` is the permission for this box (`post`, or `thread_reply`
/// in a thread). `None`: the box is open.
pub fn post_refusal(
    permissions: &ChannelPermissions,
    may_post: bool,
    now_ms: i64,
) -> Option<PostRefusal> {
    if let Some(until) = permissions
        .timed_out_until_ms
        .filter(|until| *until > now_ms)
    {
        let left = Duration::from_millis(until.abs_diff(now_ms));
        return Some(PostRefusal::TimedOut { left });
    }
    if may_post {
        None
    } else if permissions.posting_role_names.is_empty() {
        Some(PostRefusal::NoPermission)
    } else {
        Some(PostRefusal::ReadOnly)
    }
}

pub fn timed_out_line(left: Duration) -> String {
    format!("Timed out, {} left", format_time_left(left))
}

pub fn no_permission_line(channel: Option<&str>) -> String {
    match channel.filter(|name| !name.is_empty()) {
        Some(name) => format!("You can't send messages in #{name}"),
        None => "You can't send messages in this channel".to_owned(),
    }
}

/// With no roles to name, only that it is read-only.
pub fn read_only_line(channel: Option<&str>, posting_roles: &[String]) -> String {
    let subject = match channel.filter(|name| !name.is_empty()) {
        Some(name) => format!("#{name}"),
        None => "This channel".to_owned(),
    };
    if posting_roles.is_empty() {
        format!("{subject} is read-only.")
    } else {
        let roles = role_list(posting_roles);
        format!("{subject} is read-only. Only {roles} can post.")
    }
}

/// `formatRoleList`: "Moderator, Admin and Owner".
pub fn role_list(roles: &[String]) -> String {
    match roles {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn permissions(roles: &[&str], until: Option<i64>) -> ChannelPermissions {
        ChannelPermissions {
            posting_role_names: roles.iter().map(|role| (*role).to_owned()).collect(),
            timed_out_until_ms: until,
            ..ChannelPermissions::default()
        }
    }

    #[test]
    fn a_running_timeout_wins_then_the_permission() {
        let left = Duration::from_millis(90_000);
        assert_eq!(
            post_refusal(&permissions(&["Mods"], Some(91_000)), true, 1_000),
            Some(PostRefusal::TimedOut { left })
        );
        let over = permissions(&[], Some(1_000));
        assert_eq!(post_refusal(&over, true, 1_000), None);
        assert_eq!(
            post_refusal(&over, false, 1_000),
            Some(PostRefusal::NoPermission)
        );
        assert_eq!(
            post_refusal(&permissions(&["Mods"], None), false, 0),
            Some(PostRefusal::ReadOnly)
        );
    }

    #[test]
    fn the_sentences() {
        let roles = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(role_list(&roles(&[])), "");
        assert_eq!(role_list(&roles(&["Admins"])), "Admins");
        assert_eq!(role_list(&roles(&["A", "B"])), "A and B");
        assert_eq!(role_list(&roles(&["A", "B", "C"])), "A, B and C");
        assert_eq!(
            read_only_line(Some("news"), &roles(&["Mods"])),
            "#news is read-only. Only Mods can post."
        );
        assert_eq!(read_only_line(None, &[]), "This channel is read-only.");
        assert_eq!(
            no_permission_line(Some("")),
            "You can't send messages in this channel"
        );
        assert_eq!(
            no_permission_line(Some("general")),
            "You can't send messages in #general"
        );
        assert_eq!(timed_out_line(Duration::ZERO), "Timed out, 1 s left");
    }

    #[test]
    fn time_left_rounds_up_and_never_reads_zero() {
        let s = Duration::from_secs;
        assert_eq!(format_time_left(Duration::from_millis(1)), "1 s");
        assert_eq!(format_time_left(s(42)), "42 s");
        assert_eq!(format_time_left(s(61)), "2 min");
        assert_eq!(format_time_left(s(3600)), "1 h");
        assert_eq!(format_time_left(s(2 * 3600 + 5 * 60)), "2 h 5 min");
    }
}
