//! A chat's on/off records: reading them, turning encryption on and off, and what is handed back
//! to a server that lost something.

use super::devices::{pair, state_of};
use super::opening::{dms, without_me};
use super::*;
use crate::common::e2ee::{chat_rules::Chat as Log, user_bytes};

use semaphore_core::model::{Conversation, E2eeAnswer, RecordPoint};
use semaphore_e2ee::rules::{Mode, State};
use semaphore_e2ee::{Change, ChatId, Record, SealSecret, write_record};

const CHAT: &str = "03030303-0303-4303-8303-030303030303";
const OTHER_CHAT: &str = "04040404-0404-4404-8404-040404040404";
const STRANGER: &str = "0d0d0d0d-0000-4000-8000-000000000004";

/// The other person, with one device.
struct Friend {
    sign: SigningKey,
    list: List,
}

impl Friend {
    fn new(server: &Server) -> Self {
        let sign = SigningKey::from_seed(&[9; 32]);
        let seal = SealSecret::from_bytes(&[8; 32]).public();
        let list = List::start(user_bytes(OTHER_USER), 1, &sign, &seal, &[]).unwrap();
        server.put_list(OTHER_USER, &list);
        Self { sign, list }
    }
}

fn chat_uuid() -> ChatId {
    ChatId::new(uuid::Uuid::parse_str(CHAT).unwrap().into_bytes())
}

/// The record `who` would sign now, after what the server has.
fn record_by(server: &Server, who: &SigningKey, user: &str, on: bool) -> Vec<u8> {
    let log = server.log(CHAT);
    let previous: Option<&Record> = log.records.last().map(|r| &r.record);
    let change = if on {
        Change::On([user_bytes(USER), user_bytes(OTHER_USER)])
    } else {
        Change::Off
    };
    write_record(who, user_bytes(user), chat_uuid(), previous, change, &[]).unwrap()
}

/// The friend turns it on or off.
fn friend_turns(server: &Server, friend: &Friend, on: bool) {
    let record = record_by(server, &friend.sign, OTHER_USER, on);
    server.add_record(CHAT, &record).expect("taken");
}

/// A running device with its chats.
struct Device {
    phone: Phone,
    driven: JoinHandle<()>,
}

impl Device {
    async fn start(server: &Arc<Server>, store: &Store, sid: &str) -> Self {
        let phone = Phone::start(server, store, sid).await;
        Self::drive(phone).await
    }

    async fn drive(phone: Phone) -> Self {
        Self::drive_with(phone, OTHER_USER).await
    }

    /// With a list of chats that has `with` in them.
    async fn drive_with(phone: Phone, with: &str) -> Self {
        phone.rig.backend.w2.answer("dms", without_me(dms(with)));
        let core = phone.rig.core.clone();
        let driven = tokio::spawn(async move { core.drive().await });
        sleep(Duration::from_secs(1)).await;
        Self { phone, driven }
    }

    async fn open(&self) {
        let chat = Conversation::DirectMessage { id: CHAT.into() };
        self.phone.rig.core.open_conversation(chat).await.unwrap();
        hours().await;
    }

    async fn turn(&self, on: bool) -> E2eeAnswer {
        self.phone.rig.core.e2ee_turn(CHAT.into(), on).await
    }

    async fn cancel(&self) -> E2eeAnswer {
        self.phone.rig.core.e2ee_cancel_turn(CHAT.into()).await
    }

    async fn write_readable(&self, record: Option<RecordPoint>) -> E2eeAnswer {
        let core = &self.phone.rig.core;
        core.e2ee_write_readable(CHAT.into(), record).await
    }

    fn changed(&self) {
        self.phone.rig.core.ingest(event(
            "dmEncryptionChanged",
            json!({ "directMessageGroupId": CHAT }),
        ));
    }

    fn state(&self) -> State {
        let file = self.phone.store.file().unwrap();
        State::load(file["state"].as_str().unwrap()).unwrap()
    }

    fn mode(&self) -> Mode {
        self.state().mode(CHAT)
    }

    fn turning(&self) -> Option<bool> {
        let state = self.state();
        state.chat(CHAT)?.turning.as_ref().map(|turning| turning.on)
    }

    fn held(&self) -> usize {
        self.state().chat(CHAT).map_or(0, |chat| chat.records.len())
    }

    fn last(&self) -> RecordPoint {
        let record = self.state().chat(CHAT).unwrap().records.last().cloned();
        let record = record.unwrap();
        RecordPoint {
            number: record.number,
            hash: record.hash,
        }
    }

    /// What was told about this chat and not yet drawn.
    fn told(&self) -> String {
        state_of(&self.phone.store)["todo"].to_string()
    }

    async fn stop(self) {
        self.driven.abort();
        self.phone.stop().await;
    }
}

struct World {
    server: Arc<Server>,
    a: Device,
    friend: Friend,
}

impl World {
    async fn new() -> Self {
        let server = server();
        let a = Device::start(&server, &Store::new(&server), SID).await;
        a.phone.phase(E2eePhase::Listed).await;
        let friend = Friend::new(&server);
        hours().await;
        Self { server, a, friend }
    }

    /// With the chat on the screen.
    async fn opened() -> Self {
        let world = Self::new().await;
        world.a.open().await;
        world
    }

    /// With the chat turned on by this device.
    async fn on() -> Self {
        let world = Self::opened().await;
        assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
        hours().await;
        assert_eq!(world.a.mode(), Mode::Encrypted);
        world
    }

    fn friend_turns(&self, on: bool) {
        friend_turns(&self.server, &self.friend, on);
    }

    fn log(&self) -> Log {
        self.server.log(CHAT)
    }

    fn stored(&self) -> usize {
        self.log().records.len()
    }
}

#[tokio::test(start_paused = true)]
async fn turning_on_and_off_signs_one_record_each() {
    let world = World::opened().await;
    assert_eq!(world.a.mode(), Mode::Readable);
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(world.stored(), 1);
    assert_eq!(world.a.held(), 1);
    assert_eq!(world.a.mode(), Mode::Encrypted);
    assert_eq!(world.a.turning(), None);

    assert_eq!(world.a.turn(false).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(world.stored(), 2);
    assert!(!world.log().encrypted());
    // Turned off by this device's own tap: nothing is asked.
    assert_eq!(world.a.mode(), Mode::Readable);
    // Nothing is on to turn off.
    assert_eq!(world.a.turn(false).await, E2eeAnswer::Stale);
    assert_eq!(world.server.count("post_records"), 2);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn the_friends_on_is_read_at_the_event_and_the_off_asks_here() {
    let world = World::new().await;
    // Not on the screen: the event alone reads it.
    world.friend_turns(true);
    world.a.changed();
    hours().await;
    assert_eq!(world.a.mode(), Mode::Encrypted);
    assert_eq!(world.server.count("records"), 1);

    world.friend_turns(false);
    world.a.changed();
    hours().await;
    assert!(matches!(world.a.mode(), Mode::Asked { .. }));
    let asked = world.a.last();
    let old = RecordPoint {
        number: 1,
        hash: world.a.state().chat(CHAT).unwrap().records[0].hash.clone(),
    };
    for shown in [Some(old), None] {
        assert_eq!(world.a.write_readable(shown).await, E2eeAnswer::Stale);
        assert!(matches!(world.a.mode(), Mode::Asked { .. }));
    }
    let before = world.server.count("records");
    assert_eq!(
        world.a.write_readable(Some(asked.clone())).await,
        E2eeAnswer::Taken
    );
    assert_eq!(world.a.mode(), Mode::Readable);
    // The choice stays through another reading, and asked again it is stale.
    world.a.changed();
    hours().await;
    assert_eq!(world.a.mode(), Mode::Readable);
    assert!(world.server.count("records") > before);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_to_an_older_question_reads_the_records_again() {
    let world = World::on().await;
    let shown = world.a.last();
    let before = world.server.count("records");
    assert_eq!(world.a.write_readable(Some(shown)).await, E2eeAnswer::Stale);
    hours().await;
    assert_eq!(world.server.count("records"), before + 1);
    assert_eq!(world.a.mode(), Mode::Encrypted);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn both_persons_turn_at_once_in_either_order() {
    // The friend's "on" comes first: mine is stale, and what is there is what was asked for.
    let world = World::opened().await;
    world.server.hold("post_records");
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    until("sent", || world.server.count("post_records") == 1).await;
    world.friend_turns(true);
    world.server.release("post_records");
    hours().await;
    assert_eq!((world.stored(), world.a.held()), (1, 1));
    assert_eq!(world.a.turning(), None);
    assert_eq!(world.a.mode(), Mode::Encrypted);

    // Both turn it off: the friend's comes first, so this person is asked.
    world.server.hold("post_records");
    assert_eq!(world.a.turn(false).await, E2eeAnswer::Taken);
    until("sent", || world.server.count("post_records") == 2).await;
    world.friend_turns(false);
    world.server.release("post_records");
    hours().await;
    assert_eq!((world.stored(), world.a.held()), (2, 2));
    assert_eq!(world.a.turning(), None);
    assert!(matches!(world.a.mode(), Mode::Asked { .. }));
    world.a.stop().await;

    // Mine first: the friend's post is the stale one.
    let world = World::opened().await;
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    hours().await;
    let late = {
        let chat = Change::On([user_bytes(USER), user_bytes(OTHER_USER)]);
        let user = user_bytes(OTHER_USER);
        write_record(&world.friend.sign, user, chat_uuid(), None, chat, &[]).unwrap()
    };
    assert!(world.server.add_record(CHAT, &late).is_err());
    assert_eq!(world.stored(), 1);
    world.a.stop().await;
}

/// Two devices of mine with the chat on the screen.
async fn two_devices() -> (Arc<Server>, Friend, Device, Device) {
    let server = server();
    let (a, b) = pair(&server).await;
    let friend = Friend::new(&server);
    let (a, b) = (Device::drive(a).await, Device::drive(b).await);
    a.open().await;
    b.open().await;
    (server, friend, a, b)
}

#[tokio::test(start_paused = true)]
async fn two_own_devices_turning_at_once_agree_in_every_order() {
    for (on, second_first) in [(true, false), (true, true), (false, false), (false, true)] {
        let case = format!("{on} {second_first}");
        let (server, friend, a, b) = two_devices().await;
        let had = usize::from(!on);
        if !on {
            friend_turns(&server, &friend, true);
            a.changed();
            b.changed();
            hours().await;
        }
        let (first, second) = if second_first { (&b, &a) } else { (&a, &b) };
        // Neither has heard of the other's record when it taps.
        assert_eq!(first.turn(on).await, E2eeAnswer::Taken, "{case}");
        hours().await;
        assert_eq!(second.turn(on).await, E2eeAnswer::Taken, "{case}");
        hours().await;
        assert_eq!(server.log(CHAT).records.len(), had + 1, "{case}");
        assert_eq!(server.log(CHAT).encrypted(), on, "{case}");
        for device in [first, second] {
            device.changed();
        }
        hours().await;
        assert_eq!(first.turning(), None, "{case}");
        assert_eq!(second.turning(), None, "{case}");
        assert_eq!((first.held(), second.held()), (had + 1, had + 1), "{case}");
        if on {
            assert_eq!(first.mode(), Mode::Encrypted, "{case}");
            assert_eq!(second.mode(), Mode::Encrypted, "{case}");
        } else {
            // Who turned it off goes on readable; the other device is asked.
            assert_eq!(first.mode(), Mode::Readable, "{case}");
            assert!(matches!(second.mode(), Mode::Asked { .. }), "{case}");
        }
        a.stop().await;
        b.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_turn_is_cancelled_before_the_server_has_it_and_not_after() {
    let world = World::opened().await;
    assert_eq!(world.a.cancel().await, E2eeAnswer::Stale);
    world.server.refuse("post_records", 503, "BUSY");
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    assert_eq!(world.a.turning(), Some(true));
    until("sent", || world.server.count("post_records") > 0).await;
    assert_eq!(world.a.cancel().await, E2eeAnswer::Taken);
    assert_eq!(world.a.turning(), None);
    world.server.allow("post_records");
    let sent = world.server.count("post_records");
    world.a.changed();
    hours().await;
    assert_eq!(world.server.count("post_records"), sent);
    assert_eq!((world.stored(), world.a.mode()), (0, Mode::Readable));

    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(world.a.cancel().await, E2eeAnswer::Stale);
    assert_eq!(world.a.mode(), Mode::Encrypted);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_post_with_no_answer_waits_out_the_pauses() {
    for status in [401, 429, 503] {
        let world = World::opened().await;
        world.server.refuse("post_records", status, "BUSY");
        assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
        hours().await;
        // The first try and one after each pause.
        assert_eq!(world.server.count("post_records"), 7, "{status}");
        assert_eq!(world.a.turning(), Some(true), "{status}");
        world.server.allow("post_records");
        // Something new: it is tried again.
        world.a.phone.nudge();
        hours().await;
        assert_eq!(world.stored(), 1, "{status}");
        world.a.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_to_the_post_finds_the_record_stored() {
    let world = World::opened().await;
    world.server.lose("post_records", 1);
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!((world.stored(), world.a.held()), (1, 1));
    assert_eq!(world.a.turning(), None);
    assert_eq!(world.a.mode(), Mode::Encrypted);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_refusal_ends_the_turn_and_says_why() {
    for (status, code, why) in [
        (409, "E2EE_SIGNER_UNKNOWN", "signer_unknown"),
        (429, "E2EE_CHANGE_LIMIT", "too_many_changes"),
        (409, "E2EE_CHANGES_FULL", "E2EE_CHANGES_FULL"),
        (409, "E2EE_PEOPLE_NOT_READY", "E2EE_PEOPLE_NOT_READY"),
    ] {
        let world = World::opened().await;
        world.server.refuse("post_records", status, code);
        assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
        hours().await;
        assert_eq!(world.server.count("post_records"), 1, "{code}");
        assert_eq!(world.a.turning(), None, "{code}");
        assert!(world.a.told().contains(why), "{code}: {}", world.a.told());
        assert!(world.a.told().contains("could_not_turn_on"), "{code}");
        world.a.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_chat_with_too_many_changes_stays_encrypted() {
    let world = World::on().await;
    world
        .server
        .refuse("post_records", 409, "E2EE_CHANGES_FULL");
    assert_eq!(world.a.turn(false).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(world.a.turning(), None);
    assert_eq!(world.a.mode(), Mode::Encrypted);
    assert!(world.a.told().contains("could_not_turn_off"));
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn records_that_are_refused_are_not_asked_for_in_a_loop() {
    let world = World::new().await;
    world.server.refuse("records", 403, "FORBIDDEN");
    world.a.open().await;
    assert_eq!(world.server.count("records"), 1);
    world.server.allow("records");
    world.a.changed();
    hours().await;
    assert_eq!(world.server.count("records"), 2);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn an_unknown_signer_has_the_lists_read_once_more() {
    let world = World::opened().await;
    // The friend gets a second device, which signs before this device hears of it.
    let second = SigningKey::from_seed(&[10; 32]);
    let seal = SealSecret::from_bytes(&[11; 32]).public();
    let mut list = world.friend.list.clone();
    let consent = second.consent(user_bytes(OTHER_USER), list.identity(), Role::App, &seal);
    let subject = Subject {
        sign: second.public(),
        seal,
        role: Role::App,
    };
    list.append_add(&world.friend.sign, subject, consent, &[])
        .unwrap();
    world.server.put_list(OTHER_USER, &list);
    let record = record_by(&world.server, &second, OTHER_USER, true);
    world.server.add_record(CHAT, &record).expect("taken");
    let lists = world.server.count("lists");
    world.a.changed();
    hours().await;
    assert_eq!(world.a.held(), 1);
    assert_eq!(world.a.mode(), Mode::Encrypted);
    assert_eq!(world.server.count("lists"), lists + 1);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_server_that_hides_or_cuts_the_records_gets_them_back_at_pauses_only() {
    for shown in [1, 0] {
        let world = World::on().await;
        world.friend_turns(false);
        world.a.changed();
        hours().await;
        world.server.lie(|lies| {
            lies.records_shown.insert(CHAT.into(), shown);
        });
        let posted = world.server.count("post_records");
        world.a.changed();
        hours().await;
        let more = world.server.count("post_records") - posted;
        // The first try and one after each pause.
        assert!((2..=7).contains(&more), "{shown}: {more}");
        assert_eq!(world.a.held(), 2, "{shown}");
        assert!(matches!(world.a.mode(), Mode::Asked { .. }), "{shown}");
        world.a.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn records_the_server_lost_are_handed_back() {
    let world = World::on().await;
    world.server.rows.lock().unwrap().chats.logs.clear();
    world.a.phone.reconnect();
    hours().await;
    assert_eq!(world.stored(), 1);
    assert_eq!(world.a.mode(), Mode::Encrypted);
    assert_eq!(world.a.told(), "[]");
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_server_that_reorders_or_repeats_records_leaves_the_chat_encrypted() {
    for places in [vec![1, 0], vec![0, 0], vec![0, 1, 1], vec![1]] {
        let world = World::on().await;
        world.friend_turns(false);
        world.server.lie(|lies| {
            lies.records_as.insert(CHAT.into(), places.clone());
        });
        world.a.changed();
        hours().await;
        assert_ne!(world.a.mode(), Mode::Readable, "{places:?}");
        // The lists were read anew once; it does not go on.
        assert!(world.server.count("records") <= 4, "{places:?}");
        world.a.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_is_signed_for_another_person() {
    let mut world = World::on().await;
    // Started again, the list of chats names somebody else.
    let store = world.a.phone.store.clone();
    world.a.stop().await;
    let phone = Phone::start(&world.server, &store, SID).await;
    world.a = Device::drive_with(phone, STRANGER).await;
    world.a.open().await;
    let posted = world.server.count("post_records");
    assert_eq!(world.a.turn(false).await, E2eeAnswer::OtherPerson);
    assert_eq!(world.a.turn(true).await, E2eeAnswer::OtherPerson);
    let shown = Some(world.a.last());
    assert_eq!(world.a.write_readable(shown).await, E2eeAnswer::OtherPerson);
    hours().await;
    assert_eq!(world.server.count("post_records"), posted);
    assert_eq!(world.a.turning(), None);
    assert_eq!(world.a.mode(), Mode::Encrypted);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn what_changed_while_offline_is_read_on_the_new_connection() {
    let world = World::opened().await;
    let records = world.server.count("records");
    world.server.refuse("records", 503, "BUSY");
    // No event: the chat is read because it was open.
    world.friend_turns(true);
    world.a.phone.rig.core.ingest(dropped());
    hours().await;
    assert_eq!(world.server.count("records"), records);
    world.a.phone.rig.core.ingest(connected());
    world.a.phone.rig.core.ingest(subscribed());
    sleep(Duration::from_secs(10)).await;
    world.server.allow("records");
    hours().await;
    assert_eq!(world.a.mode(), Mode::Encrypted);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_chat_that_is_a_group_or_unknown_is_not_asked_about() {
    let world = World::new().await;
    let other = "05050505-0505-4505-8505-050505050505";
    world.a.phone.rig.core.e2ee_open_chat(other);
    hours().await;
    assert_eq!(world.server.count("records"), 0);
    world.a.phone.rig.core.e2ee_open_chat(OTHER_CHAT);
    hours().await;
    assert_eq!(world.server.count("records"), 1);
    assert_eq!(
        world.a.phone.rig.core.e2ee_turn(other.into(), true).await,
        E2eeAnswer::Failed
    );
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn with_encryption_off_nothing_is_asked() {
    let server = server();
    *server.setting.lock().unwrap() = Some(false);
    let a = Device::start(&server, &Store::new(&server), SID).await;
    a.open().await;
    a.phone.rig.core.e2ee_open_chat(CHAT);
    a.changed();
    assert_eq!(a.turn(true).await, E2eeAnswer::Failed);
    assert_eq!(a.cancel().await, E2eeAnswer::Failed);
    assert_eq!(a.write_readable(None).await, E2eeAnswer::Failed);
    a.phone.reconnect();
    hours().await;
    assert_eq!(server.calls(), 0, "{:?}", journal(&server));
    a.stop().await;
}

/// Kills the run once `writes` more file writes are stored, while `act` is under way, and starts
/// the app again. False if the run made fewer writes.
async fn killed_after(world: &mut World, writes: u32, act: impl AsyncFnOnce(&Device)) -> bool {
    let store = world.a.phone.store.clone();
    {
        let mut disk = store.disk();
        disk.killed = false;
        disk.killed_after = Some(writes);
    }
    // A tap of a killed run ends at its time limit.
    act(&world.a).await;
    hours().await;
    let killed = std::mem::take(&mut store.disk().killed);
    store.disk().killed_after = None;
    if killed {
        world.a.driven.abort();
        world.a.phone.engine.abort();
        sleep(Duration::from_millis(10)).await;
        world.a = Device::start(&world.server, &store, SID).await;
        world.a.open().await;
    }
    killed
}

#[tokio::test(start_paused = true)]
async fn a_run_killed_after_any_write_of_a_turn_ends_with_one_record() {
    for on in [true, false] {
        let mut kills = 0;
        for writes in 1.. {
            let mut world = if on {
                World::opened().await
            } else {
                World::on().await
            };
            let had = world.stored();
            let killed = killed_after(&mut world, writes, async |a| {
                a.turn(on).await;
            })
            .await;
            assert_eq!(world.stored(), had + 1, "{on} {writes}");
            assert_eq!(world.a.turning(), None, "{on} {writes}");
            let expected = if on { Mode::Encrypted } else { Mode::Readable };
            assert_eq!(world.a.mode(), expected, "{on} {writes}");
            world.a.stop().await;
            if !killed {
                break;
            }
            kills += 1;
        }
        // The tap and the reading of the record.
        assert!(kills >= 2, "{on}: {kills}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_run_killed_after_any_write_of_a_reading_or_a_choice_ends_the_same() {
    for writes in 1.. {
        let mut world = World::on().await;
        world.friend_turns(false);
        let killed = killed_after(&mut world, writes, async |a| {
            a.changed();
        })
        .await;
        assert!(matches!(world.a.mode(), Mode::Asked { .. }), "{writes}");
        let shown = Some(world.a.last());
        assert_eq!(world.a.write_readable(shown).await, E2eeAnswer::Taken);
        world.a.stop().await;
        if !killed {
            break;
        }
    }
    let mut world = World::on().await;
    world.friend_turns(false);
    world.a.changed();
    hours().await;
    let shown = Some(world.a.last());
    let killed = killed_after(&mut world, 1, async |a| {
        a.write_readable(shown).await;
    })
    .await;
    assert!(killed);
    assert_eq!(world.a.mode(), Mode::Readable);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn entries_and_a_list_the_server_lost_are_handed_back() {
    let (server, friend, a, b) = two_devices().await;
    let mine = server.list(USER).unwrap();
    let short = {
        let user = user_bytes(USER);
        let first = mine.entry(1).unwrap().to_vec();
        List::read(user, &first).unwrap()
    };
    server.put_list(USER, &short);
    a.phone.nudge();
    hours().await;
    assert_eq!(server.list(USER).unwrap().number(), mine.number());
    assert!(server.count("add_entries") >= 2);

    server.rows.lock().unwrap().lists.remove(USER);
    a.phone.nudge();
    hours().await;
    assert_eq!(server.list(USER).unwrap().head(), mine.head());
    drop(friend);
    a.stop().await;
    b.stop().await;
}

#[path = "records_news.rs"]
mod news;
