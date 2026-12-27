use super::*;
use crate::model::E2eeRole;

const NOW_MS: u64 = 1_800_000_000_000;

fn waiting(id: &str, name: Option<&str>) -> E2eeWaiting {
    E2eeWaiting {
        id: id.into(),
        session_id: Some(format!("s-{id}")),
        name: name.map(str::to_owned),
        signed_in_at_ms: name.map(|_| NOW_MS - 5 * 60_000),
        ask: E2eeAsk::Ask,
        shown: format!("consent-{id}"),
    }
}

fn device(id: &str) -> E2eeDevice {
    E2eeDevice {
        id: id.into(),
        session_id: Some(format!("s-{id}")),
        name: "Phone".into(),
        last_used_at_ms: None,
        role: E2eeRole::App,
        this_device: false,
        added_by: "me".into(),
        removing: false,
        note: None,
    }
}

/// What there is to see, changed by a test and shown to the machine.
struct World {
    waiting: Vec<E2eeWaiting>,
    devices: Vec<E2eeDevice>,
    live: Option<Vec<String>>,
    starting: bool,
    offline: bool,
    adding: Vec<String>,
    named: Vec<String>,
    reads: u64,
    now: Instant,
    now_ms: u64,
}

impl World {
    fn new(waiting: Vec<E2eeWaiting>) -> Self {
        let live = waiting
            .iter()
            .filter_map(|w| w.session_id.clone())
            .collect();
        Self {
            waiting,
            devices: Vec::new(),
            live: Some(live),
            starting: false,
            offline: false,
            adding: Vec::new(),
            named: Vec::new(),
            reads: 0,
            now: Instant::now(),
            now_ms: NOW_MS,
        }
    }

    fn see(&self, questions: &mut Questions) -> (Option<E2eeQuestion>, Option<Instant>) {
        questions.update(&Seen {
            starting: self.starting,
            waiting: &self.waiting,
            devices: &self.devices,
            live: self
                .live
                .as_ref()
                .map(|live| live.iter().map(String::as_str).collect()),
            offline: self.offline,
            adding: self.adding.iter().map(String::as_str).collect(),
            named: self.named.iter().map(String::as_str).collect(),
            reads: self.reads,
            now: self.now,
            now_ms: self.now_ms,
        })
    }

    fn question(&self, questions: &mut Questions) -> E2eeQuestion {
        self.see(questions).0.expect("a question")
    }

    fn after(&mut self, secs: u64) {
        self.now += Duration::from_secs(secs);
    }
}

fn answer(questions: &mut Questions, id: &str, what: E2eeBusy, result: E2eeAnswer, now: Instant) {
    questions.answering(id, what);
    said(questions, id, what, result, now);
}

fn said(questions: &mut Questions, id: &str, what: E2eeBusy, result: E2eeAnswer, now: Instant) {
    questions.answered(id, what, result, Some(format!("s-{id}")), 0, now);
}

fn close(questions: &mut Questions) {
    let device = questions.open.as_ref().expect("open").entry.id.clone();
    assert!(questions.close(&device, questions.revision));
}

#[test]
fn it_asks_about_the_first_waiting_device() {
    let world = World::new(vec![
        waiting("a", Some("Laptop")),
        waiting("b", Some("iPhone")),
    ]);
    let mut questions = Questions::default();
    let asked = world.question(&mut questions);
    assert_eq!(asked.device, "a");
    assert_eq!(asked.title, words::QUESTION_TITLE);
    assert_eq!(asked.name, "Laptop");
    assert_eq!(asked.signed_in.as_deref(), Some("Signed in 5 minutes ago"));
    assert!(!asked.phone);
    assert_eq!(asked.yes.as_deref(), Some(words::YES_BUTTON));
    assert_eq!(asked.no.as_deref(), Some(words::NO_BUTTON));
    assert_eq!(asked.warning.as_deref(), Some(words::YES_WARNING));
    assert_eq!((asked.done, asked.note, asked.error), (None, None, None));
    assert_eq!(
        questions.shown("a", asked.revision).as_deref(),
        Some("consent-a")
    );
    assert_eq!(questions.shown("b", asked.revision), None);
    assert_eq!(questions.shown("a", asked.revision + 1), None);
}

#[test]
fn a_name_is_waited_for_two_seconds() {
    let mut world = World::new(vec![waiting("a", None)]);
    let mut questions = Questions::default();
    let (none, due) = world.see(&mut questions);
    assert_eq!(none, None);
    assert_eq!(due, Some(world.now + NAME_WAIT));
    world.after(1);
    assert_eq!(world.see(&mut questions).0, None);
    world.after(1);
    let asked = world.question(&mut questions);
    assert_eq!(asked.name, words::NEW_DEVICE);
    assert_eq!(asked.signed_in, None);
    // The name comes after all: what is asked has changed.
    world.waiting[0].name = Some("Android Phone".into());
    let named = world.question(&mut questions);
    assert_eq!(named.name, "Android Phone");
    assert!(named.phone);
    assert!(named.revision > asked.revision);
    assert_eq!(questions.shown("a", asked.revision), None);
}

#[test]
fn the_revision_stands_while_nothing_asked_changes() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    let mut questions = Questions::default();
    let first = world.question(&mut questions).revision;
    world.waiting[0].signed_in_at_ms = Some(NOW_MS);
    assert_eq!(world.question(&mut questions).revision, first);
    let changes: [fn(&mut E2eeWaiting); 3] = [
        |w| w.shown = "other".into(),
        |w| w.session_id = Some("s-new".into()),
        |w| w.ask = E2eeAsk::Doubt,
    ];
    let mut last = first;
    for change in changes {
        change(&mut world.waiting[0]);
        let now = world.question(&mut questions).revision;
        assert!(now > last);
        last = now;
    }
}

#[test]
fn without_a_yes_it_says_why() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    let mut questions = Questions::default();
    for (ask, devices, note) in [
        (E2eeAsk::Doubt, 0, words::DOUBT),
        (E2eeAsk::Full, 10, words::FULL),
        // The list itself is full.
        (E2eeAsk::Full, 2, words::FAILED),
    ] {
        world.waiting[0].ask = ask;
        world.devices = (0..devices).map(|at| device(&format!("d{at}"))).collect();
        let asked = world.question(&mut questions);
        assert_eq!((asked.yes, asked.warning), (None, None));
        assert_eq!(asked.note.as_deref(), Some(note));
        assert!(asked.no.is_some());
        assert_eq!(questions.shown("a", asked.revision), None);
    }
}

#[test]
fn a_closed_question_stays_closed_until_asked_for() {
    let mut world = World::new(vec![
        waiting("a", Some("Laptop")),
        waiting("b", Some("Other")),
    ]);
    let mut questions = Questions::default();
    assert_eq!(world.question(&mut questions).device, "a");
    close(&mut questions);
    assert_eq!(world.question(&mut questions).device, "b");
    close(&mut questions);
    assert_eq!(world.see(&mut questions).0, None);
    // Also in another run of the engine.
    questions.new_run();
    assert_eq!(world.see(&mut questions).0, None);
    questions.ask("b");
    assert_eq!(world.question(&mut questions).device, "b");
    // Asked for in Settings, it takes the place of the open one.
    questions.ask("a");
    assert_eq!(world.question(&mut questions).device, "a");
    close(&mut questions);
    // Asked for and not closed since, the other comes back.
    assert_eq!(world.question(&mut questions).device, "b");
    close(&mut questions);
    assert_eq!(world.see(&mut questions).0, None);
    // A new session of the same device is asked about again.
    world.waiting[0].session_id = Some("s-again".into());
    assert_eq!(world.question(&mut questions).device, "a");
}

#[test]
fn a_yes_closes_once_the_device_is_on_the_list() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    let mut questions = Questions::default();
    let asked = world.question(&mut questions);
    questions.answering("a", E2eeBusy::Yes);
    let busy = world.question(&mut questions);
    assert_eq!(busy.busy, Some(E2eeBusy::Yes));
    assert_eq!(
        questions.shown("a", asked.revision),
        None,
        "no second press"
    );
    said(
        &mut questions,
        "a",
        E2eeBusy::Yes,
        E2eeAnswer::Taken,
        world.now,
    );
    // Answered: it no longer waits, and is not listed yet.
    world.waiting.clear();
    world.adding = vec!["a".into()];
    let (still, due) = world.see(&mut questions);
    assert_eq!(still.unwrap().busy, Some(E2eeBusy::Yes));
    assert_eq!(due, Some(world.now + SETTLE));
    assert!(questions.ready().is_empty());
    world.devices = vec![device("a")];
    assert_eq!(world.see(&mut questions).0, None);
    assert_eq!(questions.ready(), [("a".to_owned(), "Laptop".to_owned())]);
    assert!(questions.dismiss_ready("a"));
    assert!(!questions.dismiss_ready("a"));
}

#[test]
fn a_yes_that_does_not_show_in_time_says_so() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    let mut questions = Questions::default();
    world.question(&mut questions);
    answer(
        &mut questions,
        "a",
        E2eeBusy::Yes,
        E2eeAnswer::Underway,
        world.now,
    );
    world.waiting.clear();
    world.after(9);
    assert_eq!(world.question(&mut questions).error, None);
    world.after(1);
    let failed = world.question(&mut questions);
    assert_eq!(failed.error.as_deref(), Some(words::FAILED));
    assert_eq!(failed.busy, None);
    // The error stays until the question is closed or the device is listed.
    assert!(world.see(&mut questions).0.is_some());
    world.devices = vec![device("a")];
    assert_eq!(world.see(&mut questions).0, None);
}

#[test]
fn each_refusal_of_a_yes_has_its_line() {
    let world = World::new(vec![waiting("a", Some("Laptop"))]);
    for (result, line) in [
        (E2eeAnswer::Doubt, words::DOUBT),
        (E2eeAnswer::Full, words::FULL),
        (E2eeAnswer::Stale, words::FAILED),
        (E2eeAnswer::Failed, words::FAILED),
    ] {
        let mut questions = Questions::default();
        world.question(&mut questions);
        answer(&mut questions, "a", E2eeBusy::Yes, result, world.now);
        let asked = world.question(&mut questions);
        assert_eq!(asked.error.as_deref(), Some(line), "{result:?}");
        assert_eq!(asked.busy, None);
        assert!(asked.yes.is_some());
    }
}

#[test]
fn it_goes_away_when_answered_elsewhere_but_not_while_starting() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    let mut questions = Questions::default();
    world.question(&mut questions);
    world.waiting.clear();
    world.starting = true;
    assert!(world.see(&mut questions).0.is_some());
    world.starting = false;
    assert_eq!(world.see(&mut questions).0, None);
    assert!(questions.ready().is_empty(), "no yes was tapped here");
}

#[test]
fn a_no_is_signed_out_once_the_session_is_gone() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    let mut questions = Questions::default();
    world.question(&mut questions);
    answer(
        &mut questions,
        "a",
        E2eeBusy::No,
        E2eeAnswer::Taken,
        world.now,
    );
    world.waiting.clear();
    assert_eq!(world.question(&mut questions).busy, Some(E2eeBusy::No));
    world.live = Some(Vec::new());
    let done = world.question(&mut questions);
    assert_eq!(done.step, E2eeStep::SignedOut);
    assert_eq!(done.title, words::DENIED_TITLE);
    // Nothing is claimed before the list has been read again.
    assert_eq!(done.note, None);
    world.reads = 1;
    let done = world.question(&mut questions);
    assert_eq!(done.note.as_deref(), Some(words::DENIED_BODY));
    world.named = vec!["a".into()];
    assert_eq!(world.question(&mut questions).note, None);
    world.named.clear();
    assert_eq!(done.done.as_deref(), Some(words::DONE));
    assert_eq!((done.yes, done.no, done.busy), (None, None, None));
}

#[test]
fn a_no_that_cannot_be_seen_done_says_later() {
    for offline in [true, false] {
        let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
        world.offline = offline;
        let mut questions = Questions::default();
        world.question(&mut questions);
        answer(
            &mut questions,
            "a",
            E2eeBusy::No,
            E2eeAnswer::Taken,
            world.now,
        );
        if !offline {
            world.after(9);
            assert_eq!(world.question(&mut questions).step, E2eeStep::Ask);
            world.after(1);
        }
        let later = world.question(&mut questions);
        assert_eq!(later.step, E2eeStep::SignedOutLater, "{offline}");
        let note = if offline {
            words::SIGNED_OUT_LATER
        } else {
            words::SIGNING_OUT
        };
        assert_eq!(later.note.as_deref(), Some(note));
        assert_eq!((later.yes, later.no), (None, None));
        world.live = Some(Vec::new());
        assert_eq!(world.question(&mut questions).step, E2eeStep::SignedOut);
    }
}

#[test]
fn a_no_belongs_to_the_device_and_the_sign_in() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    let mut questions = Questions::default();
    // Also from Settings, with no question open.
    said(
        &mut questions,
        "a",
        E2eeBusy::No,
        E2eeAnswer::Taken,
        world.now,
    );
    assert_eq!(world.see(&mut questions).0, None);
    questions.new_run();
    assert_eq!(world.see(&mut questions).0, None);
    questions.ask("a");
    let asked = world.question(&mut questions);
    assert_eq!((asked.yes, asked.warning), (None, None));
    assert_eq!(questions.shown("a", asked.revision), None);
    close(&mut questions);
    // Signed in again, it is asked about again.
    world.waiting[0].session_id = Some("s-again".into());
    world.live = Some(vec!["s-again".into()]);
    assert!(world.question(&mut questions).yes.is_some());
    // A no that was refused is no no.
    let mut questions = Questions::default();
    world.question(&mut questions);
    answer(
        &mut questions,
        "a",
        E2eeBusy::No,
        E2eeAnswer::Failed,
        world.now,
    );
    assert!(world.question(&mut questions).yes.is_some());
}

#[test]
fn a_new_sign_in_does_not_take_over_a_question_answered_no() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    let mut questions = Questions::default();
    world.question(&mut questions);
    answer(
        &mut questions,
        "a",
        E2eeBusy::No,
        E2eeAnswer::SessionOnly,
        world.now,
    );
    world.live = Some(vec!["s-again".into()]);
    assert_eq!(world.question(&mut questions).step, E2eeStep::SignedOut);
    world.waiting[0].session_id = Some("s-again".into());
    assert_eq!(world.question(&mut questions).step, E2eeStep::SignedOut);
    close(&mut questions);
    assert!(world.question(&mut questions).yes.is_some());
}

#[test]
fn only_the_question_that_is_shown_is_closed() {
    let world = World::new(vec![
        waiting("a", Some("Laptop")),
        waiting("b", Some("Other")),
    ]);
    let mut questions = Questions::default();
    let asked = world.question(&mut questions);
    assert!(!questions.close("b", asked.revision));
    assert!(!questions.close("a", asked.revision + 1));
    assert!(questions.close("a", asked.revision));
    assert_eq!(world.question(&mut questions).device, "b");
    // A second press on the first one.
    assert!(!questions.close("a", asked.revision));
    assert_eq!(world.question(&mut questions).device, "b");
}

#[test]
fn a_yes_still_being_tried_says_so_and_is_ready_also_after_closing() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    let mut questions = Questions::default();
    world.question(&mut questions);
    answer(
        &mut questions,
        "a",
        E2eeBusy::Yes,
        E2eeAnswer::Taken,
        world.now,
    );
    world.waiting.clear();
    world.adding = vec!["a".into()];
    assert_eq!(world.question(&mut questions).note, None);
    world.after(10);
    let (trying, due) = world.see(&mut questions);
    let trying = trying.unwrap();
    assert_eq!(trying.note.as_deref(), Some(words::STILL_TRYING));
    assert_eq!(trying.error, None);
    // Nothing is due by time: a due in the past would spin.
    assert!(due.is_none_or(|due| due > world.now));
    close(&mut questions);
    world.adding.clear();
    world.devices = vec![device("a")];
    world.see(&mut questions);
    assert_eq!(questions.ready(), [("a".to_owned(), "Laptop".to_owned())]);
}

#[test]
fn how_long_ago_it_signed_in_is_looked_at_again_each_minute() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    world.waiting[0].signed_in_at_ms = Some(NOW_MS - 20_000);
    let mut questions = Questions::default();
    let (asked, due) = world.see(&mut questions);
    assert_eq!(
        asked.unwrap().signed_in.as_deref(),
        Some(words::SIGNED_IN_NOW)
    );
    assert_eq!(due, Some(world.now + Duration::from_secs(40)));
    world.now_ms += 40_000;
    world.after(40);
    let (asked, due) = world.see(&mut questions);
    assert_ne!(
        asked.unwrap().signed_in.as_deref(),
        Some(words::SIGNED_IN_NOW)
    );
    assert_eq!(due, Some(world.now + Duration::from_secs(60)));
}

#[test]
fn what_one_account_was_told_does_not_reach_the_next() {
    let mut world = World::new(vec![waiting("a", Some("Laptop"))]);
    let mut questions = Questions::default();
    world.question(&mut questions);
    answer(
        &mut questions,
        "a",
        E2eeBusy::Yes,
        E2eeAnswer::Taken,
        world.now,
    );
    world.devices = vec![device("a")];
    world.waiting.clear();
    world.see(&mut questions);
    assert_eq!(questions.ready().len(), 1);
    questions.new_run();
    assert!(questions.ready().is_empty());
    assert_eq!(world.see(&mut questions).0, None);
}
