//! The real loop, against a fake of the portal, the session bus and libwebrtc's token store. The
//! same rules run against libwebrtc itself in `tests/portal_restore.rs`.

use super::*;
use std::collections::HashMap;

/// What the user does if the portal asks.
#[derive(Debug, Clone, Copy, PartialEq)]
enum User {
    Picks(&'static str),
    /// Picks, but no token: a portal below version 4, or a box left unticked.
    PicksUnrestorable(&'static str),
    /// A window that never draws, until the share is stopped.
    PicksIdle(&'static str),
    /// PipeWire won't start the stream.
    PicksBroken(&'static str),
    Cancels,
    /// The share is stopped with the picker still open.
    Dithers,
}

#[derive(Default)]
struct World {
    /// The app's name on the bus; a new one for each connection.
    sender: u32,
    held: bool,
    /// The portal's: token to the sender it was given to, and what it restores.
    portal: HashMap<u32, (u32, &'static str)>,
    /// libwebrtc's `RestoreTokenManager`: the first token for an id stays.
    filed: HashMap<u64, u32>,
    next: u32,
    dialogs: u32,
    shared: Vec<&'static str>,
}

type Shared = Arc<Mutex<World>>;

struct FakeCapturer {
    world: Shared,
    user: User,
    own: u64,
    selected: std::cell::Cell<Option<u64>>,
    sent: Option<u32>,
    picked: Option<&'static str>,
    restorable: bool,
    on_result: Option<OnResult>,
    /// The share is stopped by dropping it.
    stop: Option<mpsc::Sender<()>>,
    ticks: u32,
}

impl FakeCapturer {
    fn result(&mut self, result: Result<(), CaptureError>) {
        (self.on_result.as_mut().expect("started"))(result.map(|()| SourceFrame::Bgra {
            width: 1,
            height: 1,
            stride: 4,
            data: &[0; 4],
        }));
    }

    /// The portal's answer to the request `start` sent.
    fn answer(&mut self) {
        let mut world = self.world.lock().unwrap();
        let sender = world.sender;
        let restored = self
            .sent
            .and_then(|token| world.portal.remove(&token))
            .filter(|(owner, _)| *owner == sender)
            .map(|(_, what)| what);
        let what = match (restored, self.user) {
            (Some(what), _) => what,
            (None, User::Cancels | User::Dithers) => {
                world.dialogs += 1;
                return;
            }
            (
                None,
                User::Picks(what)
                | User::PicksUnrestorable(what)
                | User::PicksIdle(what)
                | User::PicksBroken(what),
            ) => {
                world.dialogs += 1;
                what
            }
        };
        self.picked = Some(what);
        if !matches!(self.user, User::PicksUnrestorable(_) | User::PicksBroken(_)) {
            self.restorable = true;
            world.next += 1;
            let token = world.next;
            world.portal.insert(token, (sender, what));
            let id = self.selected.get().unwrap_or(self.own);
            world.filed.entry(id).or_insert(token);
        } else if let Some(sent) = self.sent {
            // With no token in the answer, libwebrtc files the one it sent.
            let id = self.selected.get().unwrap_or(self.own);
            world.filed.entry(id).or_insert(sent);
        }
    }
}

impl ScreenCapturer for FakeCapturer {
    fn open_portal(&mut self) {
        self.world.lock().unwrap().held = true;
    }
    fn sources(&self) -> Vec<u64> {
        vec![self.own]
    }
    fn select(&self, id: u64) {
        self.selected.set(Some(id));
    }
    fn start(&mut self, _fps: u32, on_result: OnResult) {
        let world = self.world.lock().unwrap();
        self.sent = self
            .selected
            .get()
            .and_then(|id| world.filed.get(&id).copied());
        drop(world);
        self.on_result = Some(on_result);
    }
    fn capture_frame(&mut self) {
        self.ticks += 1;
        match self.ticks {
            // Still asking.
            1 => return self.result(Err(CaptureError::Temporary)),
            2 => self.answer(),
            _ => {}
        }
        match (self.picked, self.user) {
            (None, User::Cancels) | (Some(_), User::PicksBroken(_)) => {
                self.result(Err(CaptureError::Permanent));
            }
            (None, _) | (Some(_), User::PicksIdle(_)) => {
                self.result(Err(CaptureError::Temporary));
                self.stop = None;
            }
            (Some(what), _) => {
                if self.ticks == 2 {
                    self.world.lock().unwrap().shared.push(what);
                }
                self.result(Ok(()));
                self.stop = None;
            }
        }
    }
    fn picked(&self) -> Option<Picked> {
        self.picked.map(|_| Picked {
            restorable: self.restorable,
        })
    }
}

impl Drop for FakeCapturer {
    fn drop(&mut self) {
        let mut world = self.world.lock().unwrap();
        // The connection closes with its last user, and the next share gets a new one.
        if !world.held {
            world.sender += 1;
        }
    }
}

struct Desk {
    world: Shared,
    picks: Arc<PortalPicks>,
    ids: u64,
}

impl Desk {
    fn new() -> Self {
        Self {
            world: Shared::default(),
            picks: Arc::new(PortalPicks::new()),
            ids: 0,
        }
    }

    fn picks(&self) -> &PortalPicks {
        &self.picks
    }

    /// One share from start to finish, and why it ended by itself, if it did.
    fn share(&mut self, again: bool, user: User) -> Option<Ended> {
        self.share_with(again, user, || {})
    }

    fn share_with(
        &mut self,
        again: bool,
        user: User,
        mut on_frame: impl FnMut() + Send + 'static,
    ) -> Option<Ended> {
        self.ids += 1;
        let (stop, stopped) = mpsc::channel();
        let (ready, _started) = mpsc::channel();
        let (ended_tx, ended) = mpsc::channel();
        let capturer = FakeCapturer {
            world: self.world.clone(),
            user,
            own: self.ids,
            selected: Default::default(),
            sent: None,
            picked: None,
            restorable: false,
            on_result: None,
            stop: Some(stop),
            ticks: 0,
        };
        capture(
            capturer,
            self.picks(),
            ScreenKind::Portal { again },
            1000,
            Box::new(move |_| on_frame()),
            Box::new(move |why| ended_tx.send(why).unwrap()),
            &ready,
            stopped,
        );
        ended.try_recv().ok()
    }

    fn dialogs(&self) -> u32 {
        self.world.lock().unwrap().dialogs
    }

    fn shared(&self) -> Vec<&'static str> {
        self.world.lock().unwrap().shared.clone()
    }

    fn portal_restarts(&self) {
        self.world.lock().unwrap().portal.clear();
    }
}

use User::*;

#[test]
fn the_first_share_asks_and_the_next_ones_restore_the_choice() {
    let mut desk = Desk::new();
    assert!(!desk.picks().can_repeat());
    desk.share(false, Picks("a"));
    for _ in 0..3 {
        assert!(desk.picks().can_repeat());
        desk.share(true, Cancels);
    }
    assert_eq!((desk.dialogs(), desk.shared()), (1, vec!["a"; 4]));
}

#[test]
fn something_else_replaces_the_choice() {
    let mut desk = Desk::new();
    desk.share(false, Picks("a"));
    desk.share(false, Picks("b"));
    desk.share(true, Cancels);
    assert_eq!((desk.dialogs(), desk.shared()), (2, vec!["a", "b", "b"]));
}

#[test]
fn a_picker_that_was_closed_or_never_answered_keeps_the_choice() {
    let mut desk = Desk::new();
    desk.share(false, Picks("a"));
    assert_eq!(desk.share(false, Cancels), Some(Ended::Cancelled));
    assert_eq!(desk.share(false, Dithers), None);
    desk.share(true, Cancels);
    assert_eq!((desk.dialogs(), desk.shared()), (3, vec!["a", "a"]));
}

#[test]
fn a_new_choice_that_never_showed_anything_drops_the_old_one() {
    for user in [PicksIdle("b"), PicksBroken("b")] {
        let mut desk = Desk::new();
        desk.share(false, Picks("a"));
        desk.share(false, user);
        assert!(!desk.picks().can_repeat(), "{user:?}");
        // Even if it is asked for, "a" isn't what comes.
        desk.share(true, Picks("c"));
        assert_eq!(desk.shared(), ["a", "c"], "{user:?}");
    }
}

#[test]
fn a_new_choice_without_a_token_drops_the_old_one() {
    let mut desk = Desk::new();
    desk.share(false, Picks("a"));
    desk.share(false, PicksUnrestorable("b"));
    assert!(!desk.picks().can_repeat());
}

#[test]
fn a_repeat_the_portal_asks_about_again_offers_what_was_picked_then() {
    let mut desk = Desk::new();
    desk.share(false, Picks("a"));
    desk.portal_restarts();
    desk.share(true, Picks("b"));
    // The new token, not the dead one libwebrtc still has for the first id.
    desk.share(true, Cancels);
    assert_eq!((desk.dialogs(), desk.shared()), (2, vec!["a", "b", "b"]));
}

#[test]
fn a_repeat_that_ends_with_no_token_leaves_no_dead_offer() {
    for user in [Cancels, Dithers, PicksUnrestorable("b"), PicksIdle("b")] {
        let mut desk = Desk::new();
        desk.share(false, Picks("a"));
        desk.portal_restarts();
        desk.share(true, user);
        assert!(!desk.picks().can_repeat(), "{user:?}");
    }
}

#[test]
fn a_restore_that_shows_nothing_isnt_offered_again() {
    let mut desk = Desk::new();
    desk.share(false, Picks("a"));
    desk.share(true, PicksIdle("a"));
    assert_eq!(desk.dialogs(), 1, "it was restored");
    assert!(!desk.picks().can_repeat());
}

#[test]
fn a_portal_without_tokens_offers_nothing() {
    let mut desk = Desk::new();
    desk.share(false, PicksUnrestorable("a"));
    assert!(!desk.picks().can_repeat());
}

#[test]
fn signing_out_drops_the_choice_even_one_still_on_its_way() {
    let mut desk = Desk::new();
    desk.share(false, Picks("a"));
    desk.picks().forget();
    assert!(!desk.picks().can_repeat());
    desk.share(true, Cancels);
    assert_eq!(desk.shared(), ["a"], "the portal asked");

    // Signed out just as the first frame arrives.
    let picks = desk.picks.clone();
    desk.share_with(false, Picks("b"), move || picks.forget());
    assert_eq!(desk.shared(), ["a", "b"]);
    assert!(!desk.picks().can_repeat());
}

#[test]
fn a_portal_closed_before_any_frame_is_a_cancel() {
    assert_eq!(ended_why(true, false), Ended::Cancelled);
    // Shared, then the portal stopped: the share ended, it wasn't cancelled.
    assert!(matches!(ended_why(true, true), Ended::Lost(_)));
    // Our own picker has no system dialog to close: a gone window is lost.
    assert!(matches!(ended_why(false, false), Ended::Lost(_)));
}
