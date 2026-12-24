//! The invite rules every client shares: what an invite's chip says, the list's filters and
//! totals, reading a typed expiry, and which communities this user may invite to.

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;

use crate::cache::keys as shared;
use crate::client::Core;
use crate::commands::moderation::{W5bValue, keys};
use crate::model::{InstanceInviteRow, InviteRow, LoadState};

/// The chip on an invite row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteStatus {
    Active,
    Expired,
    MaxedOut,
    Disabled,
}

impl InviteStatus {
    /// The status after this one, in the order a filter lists them.
    fn next(self) -> Option<Self> {
        match self {
            Self::Active => Some(Self::Expired),
            Self::Expired => Some(Self::MaxedOut),
            Self::MaxedOut => Some(Self::Disabled),
            Self::Disabled => None,
        }
    }

    pub fn all() -> impl Iterator<Item = Self> {
        std::iter::successors(Some(Self::Active), |status| status.next())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::Expired => "Expired",
            Self::MaxedOut => crate::wording::USED_UP,
            Self::Disabled => "Disabled",
        }
    }
}

/// The Usage filter's choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteUsage {
    Unused,
    Partial,
    Exhausted,
}

impl InviteUsage {
    fn next(self) -> Option<Self> {
        match self {
            Self::Unused => Some(Self::Partial),
            Self::Partial => Some(Self::Exhausted),
            Self::Exhausted => None,
        }
    }

    pub fn all() -> impl Iterator<Item = Self> {
        std::iter::successors(Some(Self::Unused), |usage| usage.next())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unused => "Unused",
            Self::Partial => "Partial",
            Self::Exhausted => "Exhausted",
        }
    }
}

/// What the rules read of an invite, whichever list it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InviteFacts {
    pub uses: u32,
    pub max_uses: Option<u32>,
    pub valid_until_ms: Option<i64>,
    pub disabled: bool,
}

impl From<&InviteRow> for InviteFacts {
    fn from(row: &InviteRow) -> Self {
        Self {
            uses: row.uses,
            max_uses: row.max_uses,
            valid_until_ms: row.valid_until_ms,
            disabled: row.disabled,
        }
    }
}

impl From<&InstanceInviteRow> for InviteFacts {
    fn from(row: &InstanceInviteRow) -> Self {
        Self {
            uses: row.uses,
            max_uses: row.max_uses,
            valid_until_ms: row.valid_until_ms,
            disabled: row.disabled,
        }
    }
}

impl InviteFacts {
    fn used_up(self) -> bool {
        self.max_uses.is_some_and(|max| max > 0 && self.uses >= max)
    }

    /// `InviteManagement`: expired (strictly after `valid_until`) wins, then used up, then
    /// disabled.
    pub fn status(self, now_ms: i64) -> InviteStatus {
        if self.valid_until_ms.is_some_and(|until| now_ms > until) {
            InviteStatus::Expired
        } else if self.used_up() {
            InviteStatus::MaxedOut
        } else if self.disabled {
            InviteStatus::Disabled
        } else {
            InviteStatus::Active
        }
    }

    /// Whether the invite passes the two filters; `None` is "All".
    pub fn passes(
        self,
        status: Option<InviteStatus>,
        usage: Option<InviteUsage>,
        now_ms: i64,
    ) -> bool {
        let status_ok = status.is_none_or(|wanted| self.status(now_ms) == wanted);
        let usage_ok = match usage {
            None => true,
            Some(InviteUsage::Unused) => self.uses == 0,
            Some(InviteUsage::Partial) => self.uses > 0 && !self.used_up(),
            Some(InviteUsage::Exhausted) => self.used_up(),
        };
        status_ok && usage_ok
    }
}

/// The list's four figures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InviteTotals {
    pub total: u64,
    pub active: u64,
    pub expired: u64,
    pub uses: u64,
}

pub fn totals(invites: impl IntoIterator<Item = InviteFacts>, now_ms: i64) -> InviteTotals {
    let mut totals = InviteTotals::default();
    for invite in invites {
        totals.total += 1;
        totals.uses += u64::from(invite.uses);
        match invite.status(now_ms) {
            InviteStatus::Active => totals.active += 1,
            InviteStatus::Expired => totals.expired += 1,
            InviteStatus::MaxedOut | InviteStatus::Disabled => {}
        }
    }
    totals
}

/// A typed expiry, "2026-12-31 18:30", read in `zone`: the milliseconds, if it is after
/// `now_ms`. A date alone means the end of that day (23:59). A time the clocks skip or repeat
/// (daylight saving) takes the later instant of a gap and the earlier of a repeat.
pub fn parse_expiry(typed: &str, zone: &TimeZone, now_ms: i64) -> Result<i64, String> {
    const SHAPE: &str = "Use a date like 2026-12-31, or 2026-12-31 18:30";
    let number = |text: &str, digits: std::ops::RangeInclusive<usize>| -> Option<i16> {
        (digits.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
    };
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("Enter a date".into());
    }
    let (date, clock) = match typed.split_once([' ', 'T']) {
        Some((date, clock)) => (date, Some(clock.trim())),
        None => (typed, None),
    };
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(SHAPE.into());
    };
    let (Some(year), Some(month), Some(day)) = (
        number(year, 4..=4),
        number(month, 1..=2),
        number(day, 1..=2),
    ) else {
        return Err(SHAPE.into());
    };
    let (hour, minute) = match clock {
        None => (23, 59),
        Some(clock) => {
            let Some((hour, minute)) = clock
                .split_once(':')
                .and_then(|(hour, minute)| Some((number(hour, 1..=2)?, number(minute, 2..=2)?)))
            else {
                return Err(SHAPE.into());
            };
            (hour, minute)
        }
    };
    let date = Date::new(year, month as i8, day as i8)
        .map_err(|_| "That date doesn't exist".to_owned())?;
    let clock = Time::new(hour as i8, minute as i8, 0, 0)
        .map_err(|_| "That time doesn't exist".to_owned())?;
    let until = date
        .to_datetime(clock)
        .to_zoned(zone.clone())
        .map_err(|_| "That date is too far away".to_owned())?
        .timestamp()
        .as_millisecond();
    if until <= now_ms {
        return Err("Choose a time in the future".into());
    }
    Ok(until)
}

/// Which of the asked communities this user may not invite to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InviteTargets {
    /// `Loading` until the instance roles, and then the roles in each community, are known.
    pub state: LoadState,
    /// The server would refuse an invite naming one of these. A community whose roles couldn't
    /// be read isn't listed: the server decides.
    pub refused: Vec<String>,
}

impl Core {
    /// Creating an invite needs CREATE_INVITE in every community it names, or full instance
    /// authority (#685). With full authority nothing is asked for; otherwise only this user's
    /// roles in each community are, never a community's role list. A change arrives as
    /// `ViewKey::InstancePermissions` or `ViewKey::CommunityPermissions`.
    pub fn invite_targets(&self, community_ids: Vec<String>) -> InviteTargets {
        let answer = |state, refused| InviteTargets { state, refused };
        self.write(|state, _| {
            let authority = state.instance_authority();
            if authority.is_none() {
                let key = shared::op(shared::INSTANCE_ROLES);
                state.ensure_query(key.clone());
                return match state.load_of(&key) {
                    // Unreadable: the server decides.
                    LoadState::Failed { .. } => answer(LoadState::Ready, Vec::new()),
                    _ => answer(LoadState::Loading, Vec::new()),
                };
            }
            if authority.is_some_and(|authority| authority.full) {
                return answer(LoadState::Ready, Vec::new());
            }
            let mut load = LoadState::Ready;
            let mut refused = Vec::new();
            for id in &community_ids {
                let key = shared::scoped(keys::MY_ROLES, id);
                state.ensure_query(key.clone());
                match state.load_of(&key) {
                    LoadState::Loading => load = LoadState::Loading,
                    LoadState::Ready => {
                        let may = matches!(
                            state.w5b_value(&key),
                            Some(W5bValue::UserRoles(mine)) if mine.roles.iter().any(|role| {
                                role.actions.iter().any(|action| action.as_str() == "CREATE_INVITE")
                            })
                        );
                        if !may {
                            refused.push(id.clone());
                        }
                    }
                    LoadState::Failed { .. } => {}
                }
            }
            answer(load, refused)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::Offset;

    fn facts(uses: u32, max_uses: Option<u32>, until: Option<i64>, disabled: bool) -> InviteFacts {
        InviteFacts {
            uses,
            max_uses,
            valid_until_ms: until,
            disabled,
        }
    }

    #[test]
    fn expired_wins_then_used_up_then_disabled() {
        use InviteStatus::*;
        for (invite, want) in [
            (facts(0, None, None, false), Active),
            (facts(9, Some(0), Some(100), false), Active),
            (facts(5, Some(5), Some(99), true), Expired),
            (facts(5, Some(5), None, true), MaxedOut),
            (facts(1, Some(5), None, true), Disabled),
        ] {
            assert_eq!(invite.status(100), want, "{invite:?}");
        }
    }

    #[test]
    fn every_status_and_usage_can_be_filtered_on() {
        let rows = [
            facts(0, None, None, false),
            facts(1, Some(5), Some(1), false),
            facts(5, Some(5), None, false),
            facts(0, None, None, true),
        ];
        let shown = |status, usage| -> Vec<usize> {
            (0..rows.len())
                .filter(|&row| rows[row].passes(status, usage, 100))
                .collect()
        };
        assert_eq!(shown(None, None), [0, 1, 2, 3]);
        let by_status: Vec<_> = InviteStatus::all().map(|s| shown(Some(s), None)).collect();
        assert_eq!(by_status, [vec![0], vec![1], vec![2], vec![3]]);
        let by_usage: Vec<_> = InviteUsage::all().map(|u| shown(None, Some(u))).collect();
        assert_eq!(by_usage, [vec![0, 3], vec![1], vec![2]]);
        assert_eq!(
            totals(rows, 100),
            InviteTotals {
                total: 4,
                active: 1,
                expired: 1,
                uses: 6
            }
        );
    }

    /// 2026-12-31 23:59 UTC.
    const YEAR_END: i64 = 1_798_761_540_000;

    #[test]
    fn a_date_alone_lasts_to_the_end_of_that_day_in_the_users_zone() {
        let utc = TimeZone::UTC;
        for typed in ["2026-12-31", "  2026-12-31 23:59 ", "2026-12-31T23:59"] {
            assert_eq!(parse_expiry(typed, &utc, 0), Ok(YEAR_END), "{typed:?}");
        }
        for hours in [2, -5] {
            let zone = TimeZone::fixed(Offset::from_hours(hours).unwrap());
            assert_eq!(
                parse_expiry("2026-12-31", &zone, 0),
                Ok(YEAR_END - i64::from(hours) * 60 * 60 * 1000)
            );
        }
    }

    #[test]
    fn a_time_the_clocks_skip_is_later_and_a_repeated_one_earlier() {
        let london = TimeZone::get("Europe/London").unwrap();
        let utc = |typed| parse_expiry(typed, &TimeZone::UTC, 0).unwrap();
        // 01:00 jumps to 02:00: 01:30 is read as 02:30 summer time.
        assert_eq!(
            parse_expiry("2027-03-28 01:30", &london, 0),
            Ok(utc("2027-03-28 01:30"))
        );
        // 02:00 falls back to 01:00: the first 01:30, still summer time.
        assert_eq!(
            parse_expiry("2027-10-31 01:30", &london, 0),
            Ok(utc("2027-10-31 00:30"))
        );
    }

    #[test]
    fn an_expiry_must_be_a_real_date_in_the_future() {
        let utc = TimeZone::UTC;
        for typed in [
            "",
            "tomorrow",
            "31/12/2026",
            "2026-12",
            "26-12-31",
            "2026-12-31 7",
            "2026-12-31 18:3",
            "2026-12-31-01",
            "+2026-12-31",
            "2026-02-29",
            "2026-13-01",
            "2026-12-31 24:00",
            "2026-12-31 12:60",
        ] {
            assert!(parse_expiry(typed, &utc, 0).is_err(), "{typed:?}");
        }
        assert!(parse_expiry("2028-02-29", &utc, 0).is_ok(), "a leap day");
        // The limit is strictly after now, to the minute.
        let now = YEAR_END;
        assert_eq!(
            parse_expiry("2026-12-31 23:59", &utc, now),
            Err("Choose a time in the future".into())
        );
        assert_eq!(parse_expiry("2026-12-31 23:59", &utc, now - 1), Ok(now));
        assert!(parse_expiry("2026-12-30", &utc, now).is_err());
    }
}
