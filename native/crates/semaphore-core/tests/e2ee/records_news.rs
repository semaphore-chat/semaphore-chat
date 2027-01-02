//! A chat's records while things happen around the reading of them: news on the way, pauses, a
//! server that shows old things, and what else the engine has to do meanwhile.

use super::*;

const LATER_CHAT: &str = "06060606-0606-4606-8606-060606060606";

fn millis(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// The server does a reading of the records and keeps the answer back; `news` comes meanwhile,
/// after the friend turned it on.
async fn news_during_a_reading(news: impl Fn(&World)) {
    let world = World::opened().await;
    world.server.hold_answer("records");
    let before = world.server.count("records");
    world.a.changed();
    until("asked", || world.server.count("records") == before + 1).await;
    world.friend_turns(true);
    news(&world);
    sleep(millis(50)).await;
    world.server.release("records");
    hours().await;
    assert!(world.server.count("records") > before + 1);
    assert_eq!(world.a.mode(), Mode::Encrypted);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn an_event_during_a_reading_has_the_chat_read_again() {
    news_during_a_reading(|world| world.a.changed()).await;
}

#[tokio::test(start_paused = true)]
async fn a_new_connection_during_a_reading_has_the_chat_read_again() {
    news_during_a_reading(|world| world.a.phone.reconnect()).await;
}

#[tokio::test(start_paused = true)]
async fn a_second_tap_is_tried_after_the_pauses_ran_out() {
    let world = World::opened().await;
    world.server.refuse("post_records", 503, "BUSY");
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    hours().await;
    world.server.allow("post_records");
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(world.a.mode(), Mode::Encrypted);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_second_tap_does_not_wait_out_the_pause() {
    let world = World::opened().await;
    world.server.refuse("post_records", 503, "BUSY");
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    sleep(millis(100)).await;
    world.server.allow("post_records");
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    sleep(millis(100)).await;
    assert_eq!(world.stored(), 1);
    world.a.stop().await;
}

/// The friend's list with its first entry, its first two and all three.
fn grown(world: &World) -> (List, List, List) {
    let one = world.friend.list.clone();
    let mut list = one.clone();
    let mut add = |seed: u8| {
        let (subject, consent) = device(&list, seed);
        list.append_add(&world.friend.sign, subject, consent, &[])
            .unwrap();
        list.clone()
    };
    let two = add(21);
    let three = add(22);
    (one, two, three)
}

/// A device of the friend's that `list` can take.
fn device(list: &List, seed: u8) -> (Subject, [u8; 64]) {
    let sign = SigningKey::from_seed(&[seed; 32]);
    let seal = SealSecret::from_bytes(&[seed; 32]).public();
    let consent = sign.consent(user_bytes(OTHER_USER), list.identity(), Role::App, &seal);
    let subject = Subject {
        sign: sign.public(),
        seal,
        role: Role::App,
    };
    (subject, consent)
}

fn list_changed(world: &World, user: &str) {
    let changed = event("e2eeListChanged", json!({ "userId": user }));
    world.a.phone.rig.core.ingest(changed);
}

/// A world in which this device holds all three entries of the friend's list.
async fn knows_the_friend() -> (World, List, List, List) {
    let world = World::opened().await;
    let (one, two, three) = grown(&world);
    world.server.put_list(OTHER_USER, &three);
    list_changed(&world, OTHER_USER);
    hours().await;
    (world, one, two, three)
}

#[tokio::test(start_paused = true)]
async fn entries_the_server_lost_of_the_friends_list_are_handed_back() {
    let (world, one, _, three) = knows_the_friend().await;
    world.server.put_list(OTHER_USER, &one);
    list_changed(&world, OTHER_USER);
    hours().await;
    let served = world.server.list(OTHER_USER).unwrap();
    assert_eq!(served.head(), three.head());
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn more_entries_than_one_request_takes_are_handed_back() {
    let world = World::opened().await;
    let one = world.friend.list.clone();
    let mut long = one.clone();
    for seed in 20..130 {
        let (subject, consent) = device(&long, seed);
        long.append_add(&world.friend.sign, subject, consent, &[])
            .unwrap();
        long.append_remove(&world.friend.sign, subject, &[])
            .unwrap();
    }
    world.server.put_list(OTHER_USER, &long);
    list_changed(&world, OTHER_USER);
    hours().await;
    world.server.put_list(OTHER_USER, &one);
    list_changed(&world, OTHER_USER);
    hours().await;
    assert_eq!(world.server.count("add_entries"), 2);
    let served = world.server.list(OTHER_USER).unwrap();
    assert_eq!(served.head(), long.head());
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn an_old_list_from_the_server_is_answered_at_pauses_only() {
    let (world, one, _, _) = knows_the_friend().await;
    world.server.lie(|lies| {
        lies.lists.insert(OTHER_USER.into(), one.bytes().to_vec());
    });
    list_changed(&world, OTHER_USER);
    hours().await;
    let posts = world.server.count("add_entries");
    // The first try and one after each pause at the most.
    assert!((1..=7).contains(&posts), "{posts}");
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn old_lists_shown_in_turn_are_answered_at_pauses_only() {
    let (world, one, two, _) = knows_the_friend().await;
    world.server.lie(|lies| {
        let turns = vec![one.bytes().to_vec(), two.bytes().to_vec()];
        lies.turns.insert(OTHER_USER.into(), turns);
    });
    list_changed(&world, OTHER_USER);
    // Not hours: each round trip takes 10 ms.
    sleep(Duration::from_secs(10)).await;
    let posts = world.server.count("add_entries");
    assert!((1..=7).contains(&posts), "{posts}");
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn entries_of_an_earlier_generation_are_not_posted() {
    let (world, one, _, _) = knows_the_friend().await;
    // The friend starts over: the server keeps the old list, here without its later entries.
    let sign = SigningKey::from_seed(&[31; 32]);
    let seal = SealSecret::from_bytes(&[32; 32]).public();
    let next = List::start(user_bytes(OTHER_USER), 2, &sign, &seal, &[]).unwrap();
    world.server.put_list(OTHER_USER, &next);
    {
        let mut rows = world.server.rows.lock().unwrap();
        rows.chats.older_lists = vec![(OTHER_USER.into(), one.bytes().to_vec())];
    }
    list_changed(&world, OTHER_USER);
    hours().await;
    assert_eq!(world.server.count("add_entries"), 0);
    world.a.stop().await;
}

/// The list of chats with `OTHER_CHAT` being one with `with`.
fn second_chat_with(world: &World, with: &str) {
    let mut chats = without_me(dms(OTHER_USER));
    let theirs = without_me(dms(with));
    chats[1] = theirs[1].clone();
    world.a.phone.rig.backend.w2.answer("dms", chats);
    let made = event(
        "dmGroupCreated",
        json!({ "directMessageGroupId": OTHER_CHAT }),
    );
    world.a.phone.rig.core.ingest(made);
}

#[tokio::test(start_paused = true)]
async fn records_do_not_wait_for_what_is_owed_to_a_stranger() {
    let world = World::on().await;
    // Another chat, with a person whose list the server then shows shorter and won't take back.
    let sign = SigningKey::from_seed(&[41; 32]);
    let seal = SealSecret::from_bytes(&[42; 32]).public();
    let short = List::start(user_bytes(STRANGER), 1, &sign, &seal, &[]).unwrap();
    let mut long = short.clone();
    long.append_new_seal_key(&sign, SealSecret::from_bytes(&[43; 32]).public(), &[])
        .unwrap();
    world.server.put_list(STRANGER, &long);
    {
        let mut both = vec![USER.to_owned(), STRANGER.to_owned()];
        both.sort();
        let mut rows = world.server.rows.lock().unwrap();
        rows.chats.dms.insert(OTHER_CHAT.into(), (both, false));
    }
    second_chat_with(&world, STRANGER);
    sleep(Duration::from_secs(5)).await;
    world.a.phone.rig.core.e2ee_open_chat(OTHER_CHAT);
    hours().await;
    world.server.refuse("add_entries", 503, "BUSY");
    world.server.put_list(STRANGER, &short);
    list_changed(&world, STRANGER);
    sleep(millis(500)).await;
    assert!(world.server.count("add_entries") > 0);
    world.server.rows.lock().unwrap().chats.logs.clear();
    world.a.changed();
    sleep(millis(500)).await;
    assert_eq!(world.stored(), 1);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn taking_a_device_off_does_not_wait_for_records() {
    let (server, _friend, a, b) = two_devices().await;
    let other = b.state().own().device.clone();
    server.hold("records");
    a.changed();
    sleep(millis(50)).await;
    let began = tokio::time::Instant::now();
    a.phone.rig.core.e2ee_no(other).await;
    until("off the list", || {
        server.list(USER).unwrap().active().len() == 1
    })
    .await;
    assert!(began.elapsed() < Duration::from_secs(5));
    server.release("records");
    a.stop().await;
    b.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_call_for_a_chat_is_given_up_after_ten_seconds() {
    let world = World::opened().await;
    world.server.hold("records");
    let before = world.server.count("records");
    world.a.changed();
    sleep(Duration::from_secs(12)).await;
    assert_eq!(world.server.count("records"), before + 2);
    world.server.release("records");
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn the_chat_someone_waits_for_is_read_first() {
    let world = World::opened().await;
    // Opened last, and named after the other one.
    world.a.phone.rig.core.e2ee_open_chat(OTHER_CHAT);
    hours().await;
    let had = journal(&world.server).len();
    world.a.phone.reconnect();
    hours().await;
    let asked: Vec<String> = journal(&world.server)
        .split_off(had)
        .into_iter()
        .filter(|line| line.starts_with("sent records "))
        .collect();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[0].contains(OTHER_CHAT), "{asked:?}");
    world.a.stop().await;
}

/// The list of chats with one more in it, as a new one comes.
fn one_more_chat(world: &World) {
    let mut chats = without_me(dms(OTHER_USER));
    chats[1]["id"] = json!(LATER_CHAT);
    world.a.phone.rig.backend.w2.answer("dms", chats);
    let made = event(
        "dmGroupCreated",
        json!({ "directMessageGroupId": LATER_CHAT }),
    );
    world.a.phone.rig.core.ingest(made);
}

#[tokio::test(start_paused = true)]
async fn a_chat_the_list_of_chats_gets_a_moment_later_is_read() {
    let world = World::opened().await;
    let before = world.server.count("records");
    world.a.phone.rig.core.e2ee_open_chat(LATER_CHAT);
    hours().await;
    assert_eq!(world.server.count("records"), before);
    one_more_chat(&world);
    hours().await;
    assert_eq!(world.server.count("records"), before + 1);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_chat_that_was_in_the_list_first_is_read_once() {
    let world = World::opened().await;
    let before = world.server.count("records");
    one_more_chat(&world);
    sleep(Duration::from_secs(5)).await;
    world.a.phone.rig.core.e2ee_open_chat(LATER_CHAT);
    hours().await;
    assert_eq!(world.server.count("records"), before + 1);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_turn_after_a_record_that_is_gone_ends_and_can_be_tapped_again() {
    let world = World::on().await;
    world.friend_turns(false);
    world.a.changed();
    hours().await;
    world.server.refuse("post_records", 503, "BUSY");
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    sleep(millis(50)).await;
    world.server.rows.lock().unwrap().chats.logs.clear();
    world.friend_turns(true);
    world.server.allow("post_records");
    let before = world.server.count("records");
    world.a.changed();
    hours().await;
    assert_eq!(world.a.turning(), None);
    assert!(world.a.told().contains("could_not_turn_on"));
    assert!(world.server.count("records") <= before + 2);
    assert_eq!(world.a.turn(false).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(world.stored(), 2);
    assert_eq!(world.a.turning(), None);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_for_another_person_than_the_chat_is_held_with_is_dropped() {
    let world = World::new().await;
    world.friend_turns(true);
    world.server.hold_answer("records");
    world.a.changed();
    until("asked", || world.server.count("records") == 1).await;
    // The list of chats names somebody else, and a tap holds the chat with them.
    let chats = without_me(dms(STRANGER));
    world.a.phone.rig.backend.w2.answer("dms", chats);
    let made = event("dmGroupCreated", json!({ "directMessageGroupId": CHAT }));
    world.a.phone.rig.core.ingest(made);
    sleep(Duration::from_secs(1)).await;
    assert_eq!(world.a.turn(false).await, E2eeAnswer::Stale);
    assert_eq!(world.a.state().chat(CHAT).unwrap().with, STRANGER);
    world.server.release("records");
    hours().await;
    assert_eq!(world.a.held(), 0);
    assert!(world.server.count("records") > 1);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_session_on_no_device_registers_and_posts_again() {
    let world = World::opened().await;
    world
        .server
        .refuse("post_records", 409, "E2EE_SESSION_NOT_ON_DEVICE");
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    sleep(millis(500)).await;
    world.server.allow("post_records");
    hours().await;
    assert_eq!((world.stored(), world.a.turning()), (1, None));
    assert_eq!(world.a.mode(), Mode::Encrypted);
    world.a.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_cancel_while_the_post_is_on_its_way_is_taken_at_once() {
    for on in [true, false] {
        let world = if on {
            World::opened().await
        } else {
            World::on().await
        };
        world.server.hold("post_records");
        let had = world.server.count("post_records");
        assert_eq!(world.a.turn(on).await, E2eeAnswer::Taken);
        until("sent", || world.server.count("post_records") == had + 1).await;
        assert_eq!(world.a.cancel().await, E2eeAnswer::Taken);
        assert_eq!(world.a.turning(), None);
        world.server.release("post_records");
        hours().await;
        // The record that was on its way counts.
        assert_eq!(world.a.held(), world.stored(), "{on}");
        assert_eq!(world.server.count("post_records"), had + 1, "{on}");
        assert_ne!(world.a.mode(), Mode::Readable, "{on}");
        world.a.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_failed_reading_after_a_stale_post_is_made_again() {
    let world = World::opened().await;
    world.server.hold("post_records");
    assert_eq!(world.a.turn(true).await, E2eeAnswer::Taken);
    until("sent", || world.server.count("post_records") == 1).await;
    world.friend_turns(true);
    world.server.refuse("records", 503, "BUSY");
    world.server.release("post_records");
    sleep(Duration::from_secs(4)).await;
    world.server.allow("records");
    hours().await;
    assert_eq!((world.stored(), world.a.held()), (1, 1));
    assert_eq!(world.a.turning(), None);
    assert_eq!(world.a.mode(), Mode::Encrypted);
    world.a.stop().await;
}
