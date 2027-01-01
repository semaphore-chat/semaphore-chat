//! The sending key routes over real HTTP, compared with `backend/src/e2ee/e2ee-keys.service.ts`
//! and its controller.

mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::*;
use semaphore_e2ee::{
    ChatId, Hash, Head, Header, List, Member, Role, SealKey, SealSecret, SessionId, SigningKey,
    Subject, UserId, device_id,
};
use semaphore_fake_server::{FakeServer, entity_uuid};
use serde_json::{Value, json};

const MISSING: &str = "/api/e2ee/keys/missing";
const KEYS: &str = "/api/e2ee/keys";
const SEALS: &str = "/api/e2ee/keys/seals";

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn uuid_bytes(text: &str) -> [u8; 16] {
    *uuid::Uuid::parse_str(text).expect("a uuid").as_bytes()
}

struct Device {
    sign: SigningKey,
    seal: SealKey,
}

impl Device {
    fn new(tag: u8) -> Self {
        Self {
            sign: SigningKey::from_seed(&[tag; 32]),
            seal: SealSecret::from_bytes(&[tag.wrapping_add(128); 32]).public(),
        }
    }

    fn id(&self) -> String {
        uuid::Uuid::from_bytes(*device_id(&self.sign.public()).as_bytes()).to_string()
    }
}

/// Me, signed in on device `a`, with device `b` and a recovery key on my list.
struct World {
    server: FakeServer,
    client: reqwest::Client,
    bearer: String,
    me: String,
    friend: String,
    dm: String,
    a: Device,
    b: Device,
    recovery: Device,
    made: u8,
}

impl World {
    async fn new() -> Self {
        let server = start("showcase").await;
        server.set_encrypted_dms(true);
        let mut world = Self {
            client: http(),
            bearer: String::new(),
            me: entity_uuid("me"),
            friend: entity_uuid("u-priya"),
            dm: entity_uuid("dm-priya"),
            a: Device::new(1),
            b: Device::new(2),
            recovery: Device::new(3),
            made: 0,
            server,
        };
        world.bearer = world.sign_in().await;
        let session = session_of(&world.bearer);
        let user = UserId::new(uuid_bytes(&world.me));
        let proof = world.a.sign.sign_session(
            user,
            SessionId::new(uuid_bytes(&session)),
            Role::App,
            &world.a.seal,
        );
        let registered = json!({
            "signKey": b64(world.a.sign.public().as_bytes()),
            "sealKey": b64(world.a.seal.as_bytes()),
            "proof": b64(&proof),
        });
        world
            .post("/api/e2ee/devices", registered)
            .await
            .expect_ok();

        let (status, now) = world.get("/api/e2ee/me").await;
        assert_eq!(status, 200, "{now}");
        let generation = now["now"].as_i64().unwrap() as u32;
        let mut list = List::start(user, generation, &world.a.sign, &world.a.seal, &[]).unwrap();
        for (device, role) in [(&world.b, Role::App), (&world.recovery, Role::Recovery)] {
            let consent = device
                .sign
                .consent(user, list.identity(), role, &device.seal);
            let subject = Subject {
                sign: device.sign.public(),
                seal: device.seal,
                role,
            };
            list.append_add(&world.a.sign, subject, consent, &[])
                .unwrap();
        }
        world
            .post("/api/e2ee/lists", json!({ "entries": b64(list.bytes()) }))
            .await
            .expect_ok();
        world
    }

    async fn sign_in(&self) -> String {
        let (status, body) = request(
            &self.client,
            reqwest::Method::POST,
            &self.server.base_url(),
            "/api/auth/login",
            Some(json!({ "username": "mike", "password": "Password123!" })),
            false,
        )
        .await;
        assert_eq!(status, 200, "{body}");
        format!("Bearer {}", body["accessToken"].as_str().unwrap())
    }

    async fn send(
        &self,
        builder: reqwest::RequestBuilder,
    ) -> (u16, reqwest::header::HeaderMap, Value) {
        let response = builder
            .header("Authorization", &self.bearer)
            .send()
            .await
            .expect("the fake answers");
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let text = response.text().await.unwrap();
        let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
        (status, headers, body)
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        let url = format!("{}{path}", self.server.base_url());
        let (status, _, body) = self.send(self.client.get(url)).await;
        (status, body)
    }

    async fn post(&self, path: &str, body: Value) -> Answer {
        let url = format!("{}{path}", self.server.base_url());
        let (status, headers, body) = self.send(self.client.post(url).json(&body)).await;
        Answer {
            status,
            headers,
            body,
        }
    }

    /// A header of a new key of the friend's for `dm`.
    fn header(&mut self, dm: &str) -> Vec<u8> {
        self.made += 1;
        let seed = self.made;
        let mut random = move |out: &mut [u8]| {
            out.fill(seed);
            out[0] = out.len() as u8;
        };
        let member = |id: &str| Member {
            user: UserId::new(uuid_bytes(id)),
            head: Head::from_bytes(&[0; 40]),
        };
        let writer = UserId::new(uuid_bytes(&self.friend));
        let (_, header) = Header::create(
            &mut random,
            &SigningKey::from_seed(&[9; 32]),
            writer,
            ChatId::new(uuid_bytes(dm)),
            (1, Hash([7; 32])),
            [member(&self.me), member(&self.friend)],
            &[],
        )
        .unwrap();
        header
    }

    /// Store a key of my DM sealed to these of my devices, and to the friend.
    fn key(&mut self, devices: &[String]) -> String {
        let dm = self.dm.clone();
        self.key_in(&dm, devices)
    }

    fn key_in(&mut self, dm: &str, devices: &[String]) -> String {
        let header = self.header(dm);
        let sealed = [5u8; 81];
        let mut seals: Vec<(&str, &str, &[u8])> = devices
            .iter()
            .map(|device| (self.me.as_str(), device.as_str(), &sealed[..]))
            .collect();
        seals.push((self.friend.as_str(), "friends-device", &sealed[..]));
        self.server.put_sending_key(dm, &header, &seals).unwrap()
    }

    async fn missing(&self, query: &str) -> Vec<String> {
        let (status, body) = self.get(&format!("{MISSING}?{query}")).await;
        assert_eq!(status, 200, "{body}");
        body.as_array()
            .unwrap()
            .iter()
            .map(|row| row["ref"].as_str().unwrap().to_owned())
            .collect()
    }
}

struct Answer {
    status: u16,
    headers: reqwest::header::HeaderMap,
    body: Value,
}

impl Answer {
    fn expect_ok(&self) {
        assert_eq!(self.status, 200, "{}", self.body);
    }
}

fn session_of(bearer: &str) -> String {
    let payload = bearer.split('.').nth(1).unwrap();
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap();
    claims["sid"].as_str().unwrap().to_owned()
}

fn seals(target: &str, refs: &[&str], fill: u8) -> Value {
    let seals: Vec<Value> = refs
        .iter()
        .map(|key_ref| json!({ "keyRef": key_ref, "sealed": b64(&[fill; 81]) }))
        .collect();
    json!({ "device": target, "seals": seals })
}

#[tokio::test]
async fn missing_keys_come_newest_first_in_pages() {
    let mut world = World::new().await;
    let (a, b) = (world.a.id(), world.b.id());
    let first = world.key(std::slice::from_ref(&a));
    let second = world.key(std::slice::from_ref(&a));
    let third = world.key(std::slice::from_ref(&a));
    // Not listed: one `b` has, one only the friend holds, one of a DM I am not in.
    world.key(&[a.clone(), b.clone()]);
    world.key(&[]);
    world.key_in(&entity_uuid("dm-elsewhere"), std::slice::from_ref(&a));

    let all = [third.clone(), second.clone(), first.clone()];
    assert_eq!(world.missing(&format!("device={b}")).await, all);
    let page = world.missing(&format!("device={b}&limit=2")).await;
    assert_eq!(page, all[..2]);
    let rest = world
        .missing(&format!("device={b}&limit=2&before={second}"))
        .await;
    assert_eq!(rest, all[2..]);

    let unknown = b64(&[1; 32]);
    let other = Device::new(8).id();
    for query in [
        format!("device={other}"),
        format!("device={b}&before={unknown}"),
        format!("device={b}&before=short"),
        format!("device={b}&limit=0"),
        format!("device={b}&limit=301"),
        String::new(),
    ] {
        let (status, body) = world.get(&format!("{MISSING}?{query}")).await;
        assert_eq!(status, 400, "{query}: {body}");
    }
}

#[tokio::test]
async fn a_page_of_missing_keys_holds_300_at_most() {
    let mut world = World::new().await;
    let a = world.a.id();
    // One header under 301 record numbers: 301 keys.
    let header = world.header(&world.dm.clone());
    for number in 0..301u32 {
        let mut header = header.clone();
        header[82..86].copy_from_slice(&(number + 1).to_be_bytes());
        let seal = [(world.me.as_str(), a.as_str(), &[5u8; 81][..])];
        world
            .server
            .put_sending_key(&world.dm, &header, &seal)
            .unwrap();
    }
    let b = world.b.id();
    let page = world.missing(&format!("device={b}")).await;
    assert_eq!(page.len(), 300);
    let rest = world
        .missing(&format!("device={b}&before={}", page[299]))
        .await;
    assert_eq!(rest.len(), 1);
}

#[tokio::test]
async fn keys_carry_the_callers_own_seals() {
    let mut world = World::new().await;
    let (a, b) = (world.a.id(), world.b.id());
    let mine = world.key(&[b.clone(), a.clone()]);
    let foreign = world.key_in(&entity_uuid("dm-elsewhere"), std::slice::from_ref(&a));
    let unknown = b64(&[1; 32]);

    let (status, body) = world
        .get(&format!(
            "{KEYS}?refs={mine},{foreign}&refs={unknown}&refs={mine}"
        ))
        .await;
    assert_eq!(status, 200, "{body}");
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{body}");
    assert_eq!(rows[0]["ref"], mine.as_str());
    let devices: Vec<&str> = rows[0]["seals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seal| seal["device"].as_str().unwrap())
        .collect();
    let mut sorted = [a.as_str(), b.as_str()];
    sorted.sort_unstable();
    assert_eq!(devices, sorted);

    // A damaged seal is served as stored.
    let sealed = rows[0]["seals"][0]["sealed"].clone();
    assert!(world.server.damage_seal(&mine, devices[0]));
    let (_, body) = world.get(&format!("{KEYS}?refs={mine}")).await;
    assert_ne!(body[0]["seals"][0]["sealed"], sealed);
    assert!(!world.server.damage_seal(&unknown, devices[0]));

    let many = vec![unknown; 101].join(",");
    for refs in [String::new(), "short".to_owned(), many] {
        let (status, body) = world.get(&format!("{KEYS}?refs={refs}")).await;
        assert_eq!(status, 400, "{body}");
    }
}

#[tokio::test]
async fn seals_are_stored_once_for_any_active_entry() {
    let mut world = World::new().await;
    let (a, b, recovery) = (world.a.id(), world.b.id(), world.recovery.id());
    let key = world.key(std::slice::from_ref(&a));
    let foreign = world.key_in(&entity_uuid("dm-elsewhere"), std::slice::from_ref(&a));
    let unknown = b64(&[1; 32]);

    for target in [&b, &recovery] {
        let answer = world
            .post(SEALS, seals(target, &[&key, &foreign, &unknown], 6))
            .await;
        answer.expect_ok();
        assert_eq!(
            answer.body,
            json!([
                { "ref": key, "status": "stored" },
                { "ref": foreign, "status": "unknown" },
                { "ref": unknown, "status": "unknown" },
            ])
        );
        assert!(world.missing(&format!("device={target}")).await.is_empty());
    }
    let again = world.post(SEALS, seals(&b, &[&key], 7)).await;
    assert_eq!(again.body, json!([{ "ref": key, "status": "present" }]));
    let (_, body) = world.get(&format!("{KEYS}?refs={key}")).await;
    let stored = body[0]["seals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seal| seal["device"] == b.as_str())
        .unwrap();
    assert_eq!(stored["sealed"], b64(&[6; 81]));

    let many: Vec<String> = (0..301u32)
        .map(|n| {
            let mut bytes = [0; 32];
            bytes[..4].copy_from_slice(&n.to_be_bytes());
            b64(&bytes)
        })
        .collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let other = Device::new(8).id();
    for body in [
        seals(&other, &[&key], 6),
        seals(&b, &[&key, &key], 6),
        seals(&b, &[], 6),
        seals(&b, &many, 6),
    ] {
        let answer = world.post(SEALS, body).await;
        assert_eq!(answer.status, 400, "{}", answer.body);
    }
    world
        .post(SEALS, seals(&b, &many[..300], 6))
        .await
        .expect_ok();

    // A session that stands on no listed device posts nothing.
    world.bearer = world.sign_in().await;
    let answer = world.post(SEALS, seals(&b, &[&key], 6)).await;
    assert_eq!(answer.status, 400, "{}", answer.body);
}

#[tokio::test]
async fn a_lost_answer_leaves_the_seal_stored() {
    let mut world = World::new().await;
    let (a, b) = (world.a.id(), world.b.id());
    let key = world.key(std::slice::from_ref(&a));
    world
        .server
        .lose_route_answers("E2eeKeysController_postSeals", 1);
    let lost = world.post(SEALS, seals(&b, &[&key], 6)).await;
    assert_eq!(lost.status, 502);
    let again = world.post(SEALS, seals(&b, &[&key], 6)).await;
    assert_eq!(again.body, json!([{ "ref": key, "status": "present" }]));
}

#[tokio::test]
async fn the_throttles_name_their_wait_in_a_header() {
    let mut world = World::new().await;
    let (a, b) = (world.a.id(), world.b.id());
    let key = world.key(std::slice::from_ref(&a));
    world.server.throttle_sending_keys(true);
    for _ in 0..4 {
        world.post(SEALS, seals(&b, &[&key], 6)).await.expect_ok();
    }
    let refused = world.post(SEALS, seals(&b, &[&key], 6)).await;
    assert_eq!(refused.status, 429, "{}", refused.body);
    assert_eq!(refused.body["errorCode"], "RATE_LIMITED");
    assert_eq!(refused.headers["retry-after-short"], "1");

    // Reads have their own, larger limit.
    for _ in 0..120 {
        world.missing(&format!("device={b}")).await;
    }
    let (status, _) = world.get(&format!("{MISSING}?device={b}")).await;
    assert_eq!(status, 429);
}
