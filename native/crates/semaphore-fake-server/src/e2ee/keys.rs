//! Sending keys and their seals (backend `e2ee-keys.service.ts`'s `getMissingKeys`, `getKeys` and
//! `postSeals`, with the throttles of `e2ee-keys.controller.ts`).
//!
//! The fake takes no new key over HTTP: tests and scenarios store one with
//! [`crate::FakeServer::put_sending_key`]. Keys are as new as the order they were stored in.

use super::{
    Refusal, device_id_text, is_base64url, latest_session_device, read_stored_list, user_id_bytes,
    uuid_bytes, uuid_text,
};
use crate::{Inner, lock};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use semaphore_e2ee::{Header, List, Role};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::time::Duration;
use tokio::time::Instant;

/// `E2EE_MAX_MISSING_KEYS`.
const MAX_MISSING_KEYS: usize = 300;
/// `E2EE_MAX_KEY_REFS`.
const MAX_KEY_REFS: usize = 100;
/// `E2EE_MAX_KEY_SEALS`.
const MAX_KEY_SEALS: usize = 300;
/// A key ref and a sealed key in base64url.
const REF_LEN: usize = 43;
const SEAL_LEN: usize = 108;

/// `READ_LIMIT` of the controller.
const READ_LIMITS: &[Limit] = &[Limit::new("long", 120, 60)];
/// `WRITE_LIMIT` of the controller.
const WRITE_LIMITS: &[Limit] = &[Limit::new("short", 4, 1), Limit::new("long", 10, 60)];

pub(crate) struct Limit {
    name: &'static str,
    limit: usize,
    window: Duration,
}

impl Limit {
    const fn new(name: &'static str, limit: usize, seconds: u64) -> Self {
        Self {
            name,
            limit,
            window: Duration::from_secs(seconds),
        }
    }
}

/// The controller's throttles of the three routes.
#[derive(Clone, Copy)]
pub(crate) enum Route {
    Missing,
    Keys,
    Seals,
}

impl Route {
    fn limits(self) -> &'static [Limit] {
        match self {
            Self::Missing | Self::Keys => READ_LIMITS,
            Self::Seals => WRITE_LIMITS,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct KeyRow {
    key_ref: String,
    dm: String,
    header: Vec<u8>,
    seals: Vec<SealRow>,
}

#[derive(Clone, Debug)]
struct SealRow {
    user: String,
    device: String,
    sealed: Vec<u8>,
}

impl KeyRow {
    fn seal(&self, user: &str, device: &str) -> Option<&SealRow> {
        self.seals
            .iter()
            .find(|seal| seal.user == user && seal.device == device)
    }
}

/// The stored keys, and the calls the throttles count while they are on.
#[derive(Default)]
pub(crate) struct Keys {
    /// Oldest first.
    rows: Vec<KeyRow>,
    throttled: bool,
    calls: HashMap<(String, u8), VecDeque<Instant>>,
}

impl Keys {
    pub(crate) fn throttle(&mut self, on: bool) {
        self.throttled = on;
        self.calls.clear();
    }

    /// Store a key. `None` if the bytes aren't a header.
    pub(crate) fn put(
        &mut self,
        dm: &str,
        header: &[u8],
        seals: &[(&str, &str, &[u8])],
    ) -> Option<String> {
        let outer = Header::read_outer(header).ok()?;
        let key_ref = URL_SAFE_NO_PAD.encode(outer.key_ref().0);
        self.rows.retain(|row| row.key_ref != key_ref);
        self.rows.push(KeyRow {
            key_ref: key_ref.clone(),
            dm: dm.to_owned(),
            header: header.to_vec(),
            seals: seals
                .iter()
                .map(|(user, device, sealed)| SealRow {
                    user: (*user).to_owned(),
                    device: (*device).to_owned(),
                    sealed: sealed.to_vec(),
                })
                .collect(),
        });
        Some(key_ref)
    }

    /// Change a stored seal so that it no longer opens.
    pub(crate) fn damage_seal(&mut self, key_ref: &str, device: &str) -> bool {
        let seal = self
            .rows
            .iter_mut()
            .filter(|row| row.key_ref == key_ref)
            .flat_map(|row| &mut row.seals)
            .find(|seal| seal.device == device);
        match seal.and_then(|seal| seal.sealed.last_mut()) {
            Some(byte) => {
                *byte ^= 1;
                true
            }
            None => false,
        }
    }
}

/// While the throttles are on: `Err` with the refusing throttle's name and the seconds to wait.
pub(crate) fn throttle(
    inner: &Inner,
    user_id: &str,
    route: Route,
) -> Result<(), (&'static str, u64)> {
    let mut state = lock(&inner.e2ee);
    if !state.keys.throttled {
        return Ok(());
    }
    let now = Instant::now();
    let calls = state
        .keys
        .calls
        .entry((user_id.to_owned(), route as u8))
        .or_default();
    let longest = route.limits().iter().map(|l| l.window).max();
    while calls
        .front()
        .is_some_and(|at| Some(now.duration_since(*at)) >= longest)
    {
        calls.pop_front();
    }
    for limit in route.limits() {
        let mut inside = calls
            .iter()
            .filter(|at| now.duration_since(**at) < limit.window);
        if let Some(first) = inside.next()
            && inside.count() + 1 >= limit.limit
        {
            let left = limit.window - now.duration_since(*first);
            return Err((limit.name, left.as_secs_f64().ceil() as u64));
        }
    }
    calls.push_back(now);
    Ok(())
}

fn invalid() -> Refusal {
    Refusal::new(
        400,
        "VALIDATION_FAILED",
        "The request does not match the contract",
    )
}

/// A device id as the contract writes it: a lower-case uuid.
fn check_device(text: &str) -> Result<(), Refusal> {
    match uuid_bytes(text) {
        Some(bytes) if uuid_text(bytes) == text => Ok(()),
        _ => Err(invalid()),
    }
}

fn check_base64url(text: &str, length: usize) -> Result<(), Refusal> {
    if text.len() == length && is_base64url(text) {
        Ok(())
    } else {
        Err(invalid())
    }
}

/// The caller's DMs.
fn dm_ids(inner: &Inner, user_id: &str) -> BTreeSet<String> {
    lock(&inner.data)
        .social
        .dm_groups
        .iter()
        .filter(|group| group.members.iter().any(|m| m.user_id == user_id))
        .map(|group| group.id.clone())
        .collect()
}

/// The ids of the active entries of a stored list, recovery keys included.
fn active_ids(list: &List) -> Vec<String> {
    list.active()
        .iter()
        .map(|active| device_id_text(&active.sign))
        .collect()
}

fn header_json(row: &KeyRow) -> Value {
    json!({ "ref": row.key_ref, "header": URL_SAFE_NO_PAD.encode(&row.header) })
}

/// Newest first, keys that have a seal for one of the caller's active devices but none for
/// `device`.
pub(crate) fn missing(
    inner: &Inner,
    user_id: &str,
    query: &[(String, String)],
) -> Result<Value, Refusal> {
    let field = |name: &str| {
        query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    let device = field("device").ok_or_else(invalid)?;
    check_device(device)?;
    let before = field("before");
    if let Some(before) = before {
        check_base64url(before, REF_LEN)?;
    }
    let limit = match field("limit") {
        None => MAX_MISSING_KEYS,
        Some(text) => text
            .parse()
            .ok()
            .filter(|limit| (1..=MAX_MISSING_KEYS).contains(limit))
            .ok_or_else(invalid)?,
    };

    let user = user_id_bytes(user_id)?;
    let dms = dm_ids(inner, user_id);
    let state = lock(&inner.e2ee);
    let row = state
        .newest_row(user_id)
        .ok_or_else(|| Refusal::bad_request("No device list"))?;
    let active = active_ids(&read_stored_list(user, &row.bytes)?);
    if !active.iter().any(|id| id == device) {
        return Err(Refusal::bad_request(
            "The device is not active on the caller list",
        ));
    }
    if dms.is_empty() {
        return Ok(json!([]));
    }
    let end = match before {
        None => state.keys.rows.len(),
        Some(before) => state
            .keys
            .rows
            .iter()
            .position(|row| row.key_ref == before)
            .ok_or_else(|| Refusal::bad_request("Unknown key ref for before"))?,
    };
    let rows: Vec<Value> = state.keys.rows[..end]
        .iter()
        .rev()
        .filter(|row| dms.contains(&row.dm))
        .filter(|row| row.seal(user_id, device).is_none())
        .filter(|row| active.iter().any(|id| row.seal(user_id, id).is_some()))
        .take(limit)
        .map(header_json)
        .collect();
    Ok(Value::Array(rows))
}

/// Headers and the caller's own seals, for the refs in DMs the caller is in.
pub(crate) fn get(
    inner: &Inner,
    user_id: &str,
    query: &[(String, String)],
) -> Result<Value, Refusal> {
    let refs: Vec<&str> = query
        .iter()
        .filter(|(key, _)| key == "refs")
        .flat_map(|(_, value)| value.split(','))
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .collect();
    if refs.is_empty() || refs.len() > MAX_KEY_REFS {
        return Err(invalid());
    }
    for key_ref in &refs {
        check_base64url(key_ref, REF_LEN)?;
    }

    let dms = dm_ids(inner, user_id);
    let state = lock(&inner.e2ee);
    let mut seen = BTreeSet::new();
    let answer: Vec<Value> = refs
        .into_iter()
        .filter(|key_ref| seen.insert(*key_ref))
        .filter_map(|key_ref| {
            state
                .keys
                .rows
                .iter()
                .find(|row| row.key_ref == key_ref && dms.contains(&row.dm))
        })
        .map(|row| {
            let mut seals: Vec<&SealRow> = row.seals.iter().filter(|s| s.user == user_id).collect();
            seals.sort_by(|a, b| a.device.cmp(&b.device));
            let seals: Vec<Value> = seals
                .iter()
                .map(|seal| {
                    json!({ "device": seal.device, "sealed": URL_SAFE_NO_PAD.encode(&seal.sealed) })
                })
                .collect();
            let mut answer = header_json(row);
            answer["seals"] = Value::Array(seals);
            answer
        })
        .collect();
    Ok(Value::Array(answer))
}

/// Each ref with its seal.
type Seals<'a> = Vec<(&'a str, Vec<u8>)>;

/// `PostEeKeySealsDto`: the target and the seals.
fn seals_body(body: &Value) -> Result<(&str, Seals<'_>), Refusal> {
    let device = body["device"].as_str().ok_or_else(invalid)?;
    check_device(device)?;
    let items = body["seals"].as_array().ok_or_else(invalid)?;
    if items.is_empty() || items.len() > MAX_KEY_SEALS {
        return Err(invalid());
    }
    let mut seals = Vec::with_capacity(items.len());
    for item in items {
        let key_ref = item["keyRef"].as_str().ok_or_else(invalid)?;
        check_base64url(key_ref, REF_LEN)?;
        let sealed = item["sealed"].as_str().ok_or_else(invalid)?;
        check_base64url(sealed, SEAL_LEN)?;
        let sealed = URL_SAFE_NO_PAD.decode(sealed).map_err(|_| invalid())?;
        seals.push((key_ref, sealed));
    }
    if seals.iter().map(|(r, _)| *r).collect::<BTreeSet<_>>().len() != seals.len() {
        return Err(Refusal::bad_request("A key ref is listed twice"));
    }
    Ok((device, seals))
}

/// Store seals for another own device. A seal that is there is never overwritten.
pub(crate) fn post_seals(
    inner: &Inner,
    user_id: &str,
    session_id: &str,
    body: &Value,
) -> Result<Value, Refusal> {
    let (target, seals) = seals_body(body)?;
    let not_a_session_device =
        || Refusal::bad_request("The session device is not an active app on the caller list");

    let user = user_id_bytes(user_id)?;
    let dms = dm_ids(inner, user_id);
    let mut state = lock(&inner.e2ee);
    let session = latest_session_device(&state, user_id, session_id)
        .filter(|row| row.role == 1 && row.status == super::DeviceStatus::Listed)
        .ok_or_else(not_a_session_device)?;
    let row = state
        .newest_row(user_id)
        .ok_or_else(|| Refusal::bad_request("No device list"))?;
    let list = read_stored_list(user, &row.bytes)?;
    if !active_ids(&list).iter().any(|id| id == target) {
        return Err(Refusal::bad_request(
            "The target device is not active on the caller list",
        ));
    }
    let listed = list.active().iter().any(|active| {
        active.role == Role::App
            && device_id_text(&active.sign) == session.id
            && active.sign.as_bytes() == &session.sign_key
    });
    if !listed {
        return Err(not_a_session_device());
    }

    let answer = seals
        .into_iter()
        .map(|(key_ref, sealed)| {
            let row = state
                .keys
                .rows
                .iter_mut()
                .find(|row| row.key_ref == key_ref && dms.contains(&row.dm));
            let status = match row {
                None => "unknown",
                Some(row) if row.seal(user_id, target).is_some() => "present",
                Some(row) => {
                    row.seals.push(SealRow {
                        user: user_id.to_owned(),
                        device: target.to_owned(),
                        sealed,
                    });
                    "stored"
                }
            };
            json!({ "ref": key_ref, "status": status })
        })
        .collect();
    Ok(Value::Array(answer))
}
