//! What the rules know of a checked list and record is what the format types say.

use semaphore_e2ee::rules::{ListFact, RecordFact, Switching};
use semaphore_e2ee::{
    Change, ChatId, Kind, List, Record, RecordContext, Role, SealSecret, SigningKey, Subject,
    UserId, write_record,
};

fn key(n: u8) -> (SigningKey, SealSecret) {
    (
        SigningKey::from_seed(&[n; 32]),
        SealSecret::from_bytes(&[n; 32]),
    )
}

#[test]
fn a_list_and_a_record_as_the_rules_see_them() {
    let user = UserId([1; 16]);
    let other = UserId([2; 16]);
    let (first, first_seal) = key(3);
    let (second, second_seal) = key(4);
    let mut list = List::start(user, 7, &first, &first_seal.public(), &[]).unwrap();
    let before = ListFact::of(&list);
    let subject = Subject {
        sign: second.public(),
        seal: second_seal.public(),
        role: Role::App,
    };
    let consent = second.consent(user, list.identity(), Role::App, &second_seal.public());
    list.append_add(&first, subject, consent, &[]).unwrap();

    let chat = ChatId([9; 16]);
    let bytes = write_record(&second, user, chat, None, Change::On([user, other]), &[]).unwrap();
    let record = Record::read(
        &bytes,
        &RecordContext {
            chat,
            people: [user, other],
            previous: None,
            lists: &[&list],
        },
    )
    .unwrap();
    let fact = RecordFact::of(&record, user, &list, "stored".into());
    assert_eq!((fact.number, fact.kind), (1, Switching::On));
    assert!(fact.mine && fact.counts);
    assert!(!RecordFact::of(&record, other, &list, String::new()).mine);

    let added = ListFact::of(&list);
    assert_eq!(added.generation, 7);
    assert_eq!(
        added.entries.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [Kind::First, Kind::Add]
    );
    assert!(added.contains(&before.head()));
    assert_eq!(added.head(), list.head().into());
    let device = serde_json::to_value(second.id()).unwrap();
    assert!(added.find_active(device.as_str().unwrap()).is_some());
    assert!(before.find_active(device.as_str().unwrap()).is_none());

    list.append_remove(&first, subject, &[]).unwrap();
    let removed = ListFact::of(&list);
    assert!(removed.find_active(device.as_str().unwrap()).is_none());
    assert!(removed.names(device.as_str().unwrap()));
    assert_eq!(removed.active_at(2).len(), 2);
}
