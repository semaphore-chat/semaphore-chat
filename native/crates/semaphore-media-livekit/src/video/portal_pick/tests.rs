//! Against a fake of the portal and of libwebrtc's token store. No portal, PipeWire or D-Bus.

use super::PortalPicks;
use std::collections::HashMap;

#[derive(Default)]
struct FakePortal {
    /// Portal version 4 and up hand out restore tokens.
    tokens_supported: bool,
    /// libwebrtc's `RestoreTokenManager`: source id to token; the first token for an id stays.
    tokens: HashMap<u64, u32>,
    /// The tokens the portal still honours.
    honoured: Vec<u32>,
    next_id: u64,
    dialogs: u32,
    shares: u32,
}

impl FakePortal {
    fn new() -> Self {
        Self {
            tokens_supported: true,
            ..Self::default()
        }
    }

    /// One share: `again` as the app asks it, `user` what they do if the dialog opens.
    fn share(&mut self, picks: &PortalPicks<u64>, again: bool, user: User) {
        let attempt = picks.begin(again);
        self.next_id += 1;
        let own = self.next_id;
        let token = attempt.select.and_then(|id| self.tokens.get(&id).copied());
        let restored = token.is_some_and(|t| self.honoured.contains(&t));
        if !restored {
            self.dialogs += 1;
            if user == User::Cancels {
                picks.unshared(&attempt);
                return;
            }
        }
        self.shares += 1;
        if self.tokens_supported {
            // A restored session keeps its token; a new one gets a new token.
            let token = token.filter(|_| restored).unwrap_or(self.shares);
            self.honoured.push(token);
            self.tokens
                .entry(attempt.select.unwrap_or(own))
                .or_insert(token);
        }
        let pick = attempt.select.unwrap_or(own);
        picks.shared(&attempt, Some(pick), |id| self.tokens.contains_key(id));
    }
}

#[derive(PartialEq, Clone, Copy)]
enum User {
    Picks,
    Cancels,
}

#[test]
fn the_first_share_asks_and_the_next_ones_reuse_the_choice() {
    let (mut portal, picks) = (FakePortal::new(), PortalPicks::new());
    assert!(!picks.can_repeat());
    portal.share(&picks, false, User::Picks);
    assert!(picks.can_repeat());
    portal.share(&picks, true, User::Picks);
    portal.share(&picks, true, User::Picks);
    assert_eq!((portal.dialogs, portal.shares), (1, 3));
}

#[test]
fn asking_for_something_else_opens_the_dialog_and_replaces_the_choice() {
    let (mut portal, picks) = (FakePortal::new(), PortalPicks::new());
    portal.share(&picks, false, User::Picks);
    portal.share(&picks, false, User::Picks);
    assert_eq!(portal.dialogs, 2);
    // The second choice is the one repeated.
    assert_eq!(picks.begin(true).select, Some(2));
}

#[test]
fn a_cancelled_new_choice_keeps_the_old_one() {
    let (mut portal, picks) = (FakePortal::new(), PortalPicks::new());
    portal.share(&picks, false, User::Picks);
    portal.share(&picks, false, User::Cancels);
    assert_eq!(picks.begin(true).select, Some(1));
}

#[test]
fn a_refused_token_is_dropped() {
    let (mut portal, picks) = (FakePortal::new(), PortalPicks::new());
    portal.share(&picks, false, User::Picks);
    portal.honoured.clear();
    portal.share(&picks, true, User::Cancels);
    assert_eq!(portal.dialogs, 2);
    assert!(!picks.can_repeat());
}

#[test]
fn a_portal_without_tokens_offers_nothing() {
    let (mut portal, picks) = (FakePortal::new(), PortalPicks::new());
    portal.tokens_supported = false;
    portal.share(&picks, false, User::Picks);
    assert!(!picks.can_repeat());
    portal.share(&picks, true, User::Picks);
    assert_eq!(portal.dialogs, 2);
}

#[test]
fn signing_out_drops_the_choice_even_one_still_on_its_way() {
    let (mut portal, picks) = (FakePortal::new(), PortalPicks::new());
    portal.share(&picks, false, User::Picks);
    picks.forget();
    assert!(!picks.can_repeat());
    assert_eq!(picks.begin(true).select, None);
    let late = picks.begin(false);
    picks.forget();
    picks.shared(&late, Some(9), |_| true);
    assert!(!picks.can_repeat());
}
