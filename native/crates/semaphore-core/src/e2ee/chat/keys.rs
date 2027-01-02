//! Sending keys: the cache, what is checked of a key the server gives, and the device lists and
//! headers that takes. Nothing here does input or output.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use semaphore_e2ee::rules::{Head, HeaderFact, Seals, State};
use semaphore_e2ee::{
    ChatId, DeviceId, Header, HeaderContext, HeaderOuter, List, Outcome, SealSecret, SendingKey,
    UserId, from_base64url, open_seal,
};
use semaphore_wire::types as wire;

use super::opened::Closed;

/// The most keys kept; the oldest go first and are asked for again when a row needs them.
const MAX_KEYS: usize = 500;
/// The most lists kept of one person.
const MAX_LISTS: usize = 32;
/// The most headers kept for a list that has their writer's head.
const MAX_PARKED: usize = 200;

/// What is known of one sending key, in one chat.
#[derive(Clone)]
pub(crate) enum KeyState {
    Open(Arc<(Header, SendingKey)>),
    Closed(Closed),
}

/// Keys by chat and ref. A key is looked at for the chat a row of it came in: what another
/// chat's row made of the same ref says nothing here.
#[derive(Default)]
pub(crate) struct KeyCache {
    held: HashMap<(String, String), KeyState>,
    order: VecDeque<(String, String)>,
}

impl KeyCache {
    pub(crate) fn get(&self, name: &(String, String)) -> Option<&KeyState> {
        self.held.get(name)
    }

    pub(crate) fn insert(&mut self, name: (String, String), key: KeyState) {
        if self.held.insert(name.clone(), key).is_none() {
            self.order.push_back(name);
        }
        while self.order.len() > MAX_KEYS {
            if let Some(oldest) = self.order.pop_front() {
                self.held.remove(&oldest);
            }
        }
    }

    pub(crate) fn remove(&mut self, name: &(String, String)) {
        if self.held.remove(name).is_some() {
            self.order.retain(|held| held != name);
        }
    }

    /// Forgets every key that is waited for, and gives their names.
    pub(crate) fn take_waiting(&mut self) -> Vec<(String, String)> {
        let waiting: Vec<_> = self
            .held
            .iter()
            .filter(|(_, key)| matches!(key, KeyState::Closed(Closed::Waiting)))
            .map(|(name, _)| name.clone())
            .collect();
        for name in &waiting {
            self.remove(name);
        }
        waiting
    }
}

/// The device lists read in this run, by person. Only those the rules accept are used.
#[derive(Default)]
pub(crate) struct Book(HashMap<String, Vec<List>>);

impl Book {
    /// Keeps what was read beside what is there: a shorter form of a list held says nothing new.
    /// Past the limit, what `accepts` refuses goes first, then the oldest generations.
    pub(crate) fn add(&mut self, user: &str, read: &[List], accepts: impl Fn(&List) -> bool) {
        let held = self.0.entry(user.to_owned()).or_default();
        for list in read {
            let within = |short: &List, long: &List| {
                short.generation() == long.generation()
                    && long.hash_at(short.number()) == Some(short.head().hash)
            };
            if held.iter().any(|ours| within(list, ours)) {
                continue;
            }
            held.retain(|ours| !within(ours, list));
            held.push(list.clone());
        }
        let over = held.len().saturating_sub(MAX_LISTS);
        if over > 0 {
            held.sort_by_key(|list| (accepts(list), list.generation()));
            held.drain(..over);
        }
    }

    /// Every list read of `user`, also those not accepted.
    pub(crate) fn all(&self, user: &str) -> &[List] {
        self.0.get(user).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn accepted<'a>(
        &'a self,
        state: &'a State,
        user: &str,
    ) -> impl Iterator<Item = &'a List> {
        let lists = self.0.get(user).into_iter().flatten();
        lists.filter(|list| state.accepts(list))
    }

    /// Whether an accepted list of `user` has the entry `head`: a comparison of hashes, nothing
    /// is read.
    fn has_head(&self, state: &State, user: &str, head: semaphore_e2ee::Head) -> bool {
        self.0.get(user).into_iter().flatten().any(|list| {
            list.generation() == head.generation
                && list.hash_at(head.number) == Some(head.hash)
                && state.accepts(list)
        })
    }

    pub(crate) fn users(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }

    /// The newest entry of every accepted list, in one order.
    pub(crate) fn heads(&self, state: &State) -> Vec<(String, Head)> {
        let mut heads: Vec<(String, Head)> = self
            .0
            .iter()
            .flat_map(|(user, lists)| {
                let accepted = lists.iter().filter(|list| state.accepts(list));
                accepted.map(|list| (user.clone(), Head::from(list.head())))
            })
            .collect();
        heads.sort_by(|a, b| {
            (&a.0, a.1.generation, &a.1.hash).cmp(&(&b.0, b.1.generation, &b.1.hash))
        });
        heads
    }
}

pub(crate) fn user_id(text: &str) -> Option<UserId> {
    uuid::Uuid::parse_str(text)
        .ok()
        .map(|id| UserId::new(id.into_bytes()))
}

pub(crate) fn chat_id(text: &str) -> Option<ChatId> {
    uuid::Uuid::parse_str(text)
        .ok()
        .map(|id| ChatId::new(id.into_bytes()))
}

fn device_id(text: &str) -> Option<DeviceId> {
    uuid::Uuid::parse_str(text)
        .ok()
        .map(|id| DeviceId::new(id.into_bytes()))
}

pub(crate) fn user_text(user: UserId) -> String {
    uuid::Uuid::from_bytes(*user.as_bytes()).to_string()
}

/// A header whose writer's own head is on no list here. The rules have heard its record; the
/// heads it names count once a list has that entry.
pub(crate) struct Parked {
    chat: ChatId,
    me: UserId,
    with: UserId,
    bytes: Vec<u8>,
    outer: HeaderOuter,
}

impl Parked {
    pub(crate) fn writer(&self) -> String {
        user_text(self.outer.user())
    }

    /// The name of its key: the chat and the ref.
    pub(crate) fn name(&self) -> (String, String) {
        let chat = uuid::Uuid::from_bytes(*self.chat.as_bytes()).to_string();
        let key_ref = semaphore_e2ee::base64url(self.outer.key_ref().as_bytes());
        (chat, key_ref)
    }

    /// Reads it again if an accepted list of its writer now has the head it names.
    pub(crate) fn again(&self, state: &State, book: &Book) -> Again {
        let writer = self.writer();
        let named = self.outer.members().iter();
        let Some(head) = named
            .filter(|member| member.user == self.outer.user())
            .map(|member| member.head)
            .next()
        else {
            return Again::Refused;
        };
        if !book.has_head(state, &writer, head) {
            return Again::Wait;
        }
        let lists: Vec<&List> = book.accepted(state, &writer).collect();
        let context = HeaderContext {
            key_ref: self.outer.key_ref(),
            chat: self.chat,
            people: [self.me, self.with],
            me: self.me,
            lists: &lists,
        };
        match Header::read_with_unknown_head(&self.bytes, &context) {
            Ok(header) if header.head_unknown() => Again::Wait,
            Ok(header) => Again::Heard(HeaderFact::of(&header, self.with)),
            Err(error) if error.outcome() == Outcome::Waiting => Again::Wait,
            Err(_) => Again::Refused,
        }
    }
}

pub(crate) enum Again {
    /// No list has the head yet.
    Wait,
    /// To be given to the rules, and then let go.
    Heard(HeaderFact),
    Refused,
}

/// The parked headers, oldest first.
#[derive(Default)]
pub(crate) struct ParkedHeaders(VecDeque<Arc<Parked>>);

impl ParkedHeaders {
    pub(crate) fn add(&mut self, parked: Parked) {
        if self.holds(&parked) {
            return;
        }
        self.0.push_back(Arc::new(parked));
        if self.0.len() > MAX_PARKED {
            self.0.pop_front();
        }
    }

    /// Whether these very bytes are kept already: the rules have heard them then.
    pub(crate) fn holds(&self, parked: &Parked) -> bool {
        self.0.iter().any(|held| held.bytes == parked.bytes)
    }

    pub(crate) fn all(&self) -> Vec<Arc<Parked>> {
        self.0.iter().cloned().collect()
    }

    pub(crate) fn remove(&mut self, parked: &Arc<Parked>) {
        self.0.retain(|held| !Arc::ptr_eq(held, parked));
    }
}

/// A key as the server gives it, and what it is checked against.
pub(crate) struct Served<'a> {
    pub state: &'a State,
    pub book: &'a Book,
    pub chat: ChatId,
    pub me: UserId,
    /// The other person of the chat.
    pub with: UserId,
    pub key_ref: &'a str,
    pub row: &'a wire::EeKeyDto,
    /// My devices and their seal keys, the present one first.
    pub mine: &'a [(String, SealSecret)],
}

/// What the readers made of it.
pub(crate) struct ReadKey {
    /// For the rules: a header whose signature was checked.
    pub header: Option<HeaderFact>,
    /// The header, to be kept for a list that has its writer's head.
    pub parked: Option<Parked>,
    /// The writer, when a newer list of theirs may say more.
    pub lacks_list: Option<String>,
    pub seals: Seals,
    pub key: Option<(Header, SendingKey)>,
    /// The seal for the present device, if it does not open.
    pub bad_seal: Option<String>,
}

impl ReadKey {
    fn found(author_known: bool, sealed: bool, too_new: bool, damaged: bool) -> Self {
        Self {
            header: None,
            parked: None,
            lacks_list: None,
            seals: Seals {
                author_known,
                sealed,
                too_new,
                damaged,
            },
            key: None,
            bad_seal: None,
        }
    }

    fn refused(outcome: Outcome) -> Self {
        match outcome {
            Outcome::TooNew => Self::found(true, true, true, false),
            _ => Self::found(true, true, false, true),
        }
    }
}

/// The header checked, then the seal made for one of my devices.
pub(crate) fn read_key(served: &Served<'_>) -> ReadKey {
    let Some(bytes) = from_base64url(&served.row.header) else {
        return ReadKey::refused(Outcome::Damaged);
    };
    let outer = match Header::read_outer(&bytes) {
        Ok(outer) => outer,
        Err(error) => return ReadKey::refused(error.outcome()),
    };
    let (me, with) = (served.me, served.with);
    let reference = semaphore_e2ee::base64url(outer.key_ref().as_bytes());
    if reference != served.key_ref
        || outer.chat() != served.chat
        || !outer
            .members()
            .iter()
            .all(|m| m.user == me || m.user == with)
        || ![me, with].contains(&outer.user())
    {
        return ReadKey::refused(Outcome::Damaged);
    }
    let writer = user_text(outer.user());
    let mut lists: Vec<&List> = served.book.accepted(served.state, &user_text(me)).collect();
    lists.extend(served.book.accepted(served.state, &user_text(with)));
    let context = HeaderContext {
        key_ref: outer.key_ref(),
        chat: served.chat,
        people: [me, with],
        me,
        lists: &lists,
    };
    let header = match Header::read_with_unknown_head(&bytes, &context) {
        Ok(header) => header,
        Err(error) if error.outcome() == Outcome::Waiting => {
            let mut read = ReadKey::found(false, false, false, false);
            read.lacks_list = Some(writer);
            return read;
        }
        Err(error) => return ReadKey::refused(error.outcome()),
    };
    let fact = HeaderFact::of(&header, with);
    // Such a header opens nothing.
    if header.head_unknown() {
        let mut read = ReadKey::found(false, false, false, false);
        read.header = Some(fact);
        read.lacks_list = Some(writer);
        read.parked = Some(Parked {
            chat: served.chat,
            me,
            with,
            bytes: bytes.to_vec(),
            outer,
        });
        return read;
    }
    let mut read = ReadKey::found(true, false, false, false);
    read.header = Some(fact);
    for (at, (device, secret)) in served.mine.iter().enumerate() {
        let seal = served.row.seals.iter().find(|seal| seal.device == *device);
        let Some((seal, id)) = seal.zip(device_id(device)) else {
            continue;
        };
        let Some(sealed) = from_base64url(&seal.sealed) else {
            continue;
        };
        match open_seal(&sealed, &header, id, secret) {
            Ok(key) => {
                read.seals.sealed = true;
                // A seal that opens settles it, whatever another one was made with.
                read.seals.too_new = false;
                read.key = Some((header, key));
                break;
            }
            Err(error) if error.outcome() == Outcome::TooNew => read.seals.too_new = true,
            // Only for the present device: an earlier one's seal is not made again.
            Err(_) if at == 0 => read.bad_seal = Some(seal.sealed.to_string()),
            Err(_) => {}
        }
    }
    read
}

#[cfg(test)]
mod tests {
    use semaphore_e2ee::rules::{Event, ListFact};
    use semaphore_e2ee::{Hash, Member, Role, SealSecret, SigningKey, Subject, seal_outer};

    use super::*;

    fn device_text(n: u8) -> String {
        uuid::Uuid::from_bytes([n; 16]).to_string()
    }

    fn name(n: usize) -> (String, String) {
        ("chat".into(), n.to_string())
    }

    #[test]
    fn the_oldest_keys_go_first_past_the_limit() {
        let mut keys = KeyCache::default();
        for n in 0..=MAX_KEYS {
            keys.insert(name(n), KeyState::Closed(Closed::Waiting));
        }
        keys.insert(name(1), KeyState::Closed(Closed::Damaged));
        assert!(keys.get(&name(0)).is_none());
        assert!(keys.get(&name(1)).is_some() && keys.get(&name(MAX_KEYS)).is_some());
        // Only the waited-for ones are forgotten, to be asked for again.
        assert_eq!(keys.take_waiting().len(), MAX_KEYS - 1);
        assert!(keys.get(&name(1)).is_some() && keys.get(&name(2)).is_none());
        assert_eq!(keys.order.len(), keys.held.len());
    }

    #[test]
    fn past_the_limit_the_book_lets_the_unaccepted_and_oldest_lists_go() {
        let (user, sign) = (UserId::new([1; 16]), SigningKey::from_seed(&[2; 32]));
        let seal = SealSecret::from_bytes(&[3; 32]).public();
        let list = |generation| List::start(user, generation, &sign, &seal, &[]).unwrap();
        let mut book = Book::default();
        // Newest first, as a server might give them; the very newest is not accepted.
        let read: Vec<List> = (1..=MAX_LISTS as u32 + 2).rev().map(list).collect();
        let newest = MAX_LISTS as u32 + 2;
        book.add("them", &read, |list| list.generation() != newest);
        let mut kept: Vec<u32> = book.0["them"].iter().map(List::generation).collect();
        kept.sort_unstable();
        assert_eq!(kept, (2..newest).collect::<Vec<_>>());
    }

    /// The present device's seal is of a format not known here, an earlier device's opens.
    #[test]
    fn a_seal_that_opens_wins_over_one_that_is_too_new() {
        let (me, them) = (UserId::new([1; 16]), UserId::new([2; 16]));
        let chat = ChatId::new([3; 16]);
        let (mine, theirs) = (
            SigningKey::from_seed(&[4; 32]),
            SigningKey::from_seed(&[5; 32]),
        );
        let earlier = SealSecret::from_bytes(&[6; 32]);
        let other = SealSecret::from_bytes(&[7; 32]).public();
        let my_list = List::start(me, 1, &mine, &earlier.public(), &[]).unwrap();
        let their_list = List::start(them, 1, &theirs, &other, &[]).unwrap();
        let old = semaphore_e2ee::device_id(&my_list.active()[0].sign);
        let mut random = |out: &mut [u8]| out.fill(9);
        let members = [
            Member {
                user: me,
                head: my_list.head(),
            },
            Member {
                user: them,
                head: their_list.head(),
            },
        ];
        let record = (1, Hash([8; 32]));
        let (key, header) =
            Header::create(&mut random, &theirs, them, chat, record, members, &[]).unwrap();
        let outer = Header::read_outer(&header).unwrap();
        let sealed = seal_outer(&mut random, &outer, &key, &my_list, old).unwrap();
        let mut newer = sealed.to_vec();
        newer[0] += 1;

        let mut state = State::new(user_text(me), device_text(9), String::new());
        for (user, list) in [(me, &my_list), (them, &their_list)] {
            let event = Event::Lists {
                user: user_text(user),
                lists: vec![ListFact::of(list)],
                now: 1,
                clock: 1,
            };
            state = state
                .apply(event)
                .save(|_, _, _| Ok::<(), ()>(()))
                .ok()
                .unwrap()
                .0;
        }
        let mut book = Book::default();
        book.add(&user_text(me), std::slice::from_ref(&my_list), |_| true);
        book.add(&user_text(them), std::slice::from_ref(&their_list), |_| {
            true
        });
        let old = uuid::Uuid::from_bytes(*old.as_bytes()).to_string();
        let seal = |device: &str, sealed: &[u8]| serde_json::json!({ "device": device, "sealed": semaphore_e2ee::base64url(sealed) });
        let reference = semaphore_e2ee::base64url(outer.key_ref().as_bytes());
        let row = serde_json::from_value(serde_json::json!({
            "ref": reference,
            "header": semaphore_e2ee::base64url(&header),
            "seals": [seal(&device_text(9), &newer), seal(&old, &sealed)],
        }))
        .unwrap();
        let held = [
            (device_text(9), SealSecret::from_bytes(&[10; 32])),
            (old, SealSecret::from_bytes(&[6; 32])),
        ];
        let read = read_key(&Served {
            state: &state,
            book: &book,
            chat,
            me,
            with: them,
            key_ref: &reference,
            row: &row,
            mine: &held,
        });
        assert!(read.key.is_some() && read.seals.sealed && !read.seals.too_new);
    }

    #[test]
    fn the_book_keeps_the_longest_form_and_both_sides_of_a_fork() {
        let (user, sign) = (UserId::new([1; 16]), SigningKey::from_seed(&[2; 32]));
        let seal = SealSecret::from_bytes(&[3; 32]).public();
        let short = List::start(user, 1, &sign, &seal, &[]).unwrap();
        let with = |seed| {
            let other = SigningKey::from_seed(&[seed; 32]);
            let mut long = short.clone();
            let seal = SealSecret::from_bytes(&[seed; 32]).public();
            let subject = Subject {
                sign: other.public(),
                seal,
                role: Role::App,
            };
            let consent = other.consent(user, long.identity(), Role::App, &seal);
            long.append_add(&sign, subject, consent, &[]).unwrap();
            long
        };
        let (long, fork) = (with(4), with(5));
        let mut book = Book::default();
        book.add("them", std::slice::from_ref(&short), |_| true);
        book.add("them", std::slice::from_ref(&long), |_| true);
        book.add("them", std::slice::from_ref(&short), |_| true);
        assert!(book.0["them"] == [long.clone()]);
        book.add("them", std::slice::from_ref(&fork), |_| true);
        assert!(book.0["them"] == [long, fork]);
    }
}
