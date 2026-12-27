import { randomBytes, randomUUID } from 'crypto';
import * as request from 'supertest';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { AuthService } from '@/auth/auth.service';
import { SessionRevocationService } from '@/auth/session-revocation.service';
import { E2eeService } from '@/e2ee/e2ee.service';
import { E2eeKeysService } from '@/e2ee/e2ee-keys.service';
import { E2EE_MAX_ALL_LISTS_BYTES } from '@/e2ee/e2ee.constants';
import { WebsocketService } from '@/websocket/websocket.service';
import {
  createE2eApp,
  E2eApp,
  getSetCookies,
  loginUser,
  LoginResult,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { FakeOidcProvider } from './helpers/fake-oidc-provider';
import { lockHarness } from './helpers/lock-harness';
import {
  b64,
  createDevice,
  createSeal,
  TestListBuilder,
  type TestDevice,
} from './helpers/e2ee-list';

const password = 'Password123!';

describe('Encrypted DMs: devices and lists (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let owner: LoginResult;
  let alice: LoginResult;
  let bob: LoginResult;
  let stranger: LoginResult;
  let aliceId: string;
  let bobId: string;

  let strangerId: string;
  let fakeProvider: FakeOidcProvider;

  const environment = { ...process.env };
  const fake = () => fakeProvider;
  const { hold } = lockHarness(() => db);

  const http = () => request(app.getHttpServer());
  const bearer = (who: LoginResult) => `Bearer ${who.accessToken}`;
  const as = (who: LoginResult) => ({
    get: (url: string) => http().get(url).set('Authorization', bearer(who)),
    post: (url: string, body: object = {}) =>
      http().post(url).set('Authorization', bearer(who)).send(body),
  });

  const enableEncryptedDms = async () => {
    await http()
      .patch('/api/instance/settings')
      .set('Authorization', bearer(owner))
      .send({ encryptedDms: true })
      .expect(200);
  };

  const postList = (
    who: LoginResult,
    list: { bytes: Uint8Array },
    extra: object = {},
  ) =>
    as(who).post('/api/e2ee/lists', {
      entries: b64(list.bytes),
      ...extra,
    });

  const postEntries = (
    who: LoginResult,
    targetId: string,
    generation: number,
    from: number,
    entries: Uint8Array[],
  ) =>
    as(who).post(`/api/e2ee/lists/${targetId}/entries`, {
      generation,
      from,
      entries: entries.map((entry) => b64(entry)),
    });

  const claimsOf = (who: LoginResult) =>
    JSON.parse(
      Buffer.from(who.accessToken.split('.')[1], 'base64url').toString('utf8'),
    ) as { sub: string; sid: string };

  const registerDevice = (
    who: LoginResult,
    device: TestDevice,
    extra: { role?: 1 | 2; consent?: string } = {},
  ) => {
    const { sub, sid } = claimsOf(who);
    return as(who).post('/api/e2ee/devices', {
      signKey: device.signKeyB64,
      sealKey: device.sealKeyB64,
      proof: b64(device.proofFor(sub, sid, extra.role ?? 1)),
      ...extra,
    });
  };

  interface MeBody {
    lists: Array<{
      userId: string;
      generation: number;
      number: number;
      entries: string;
      head: string;
      identity: string;
    }>;
    devices: Array<{
      id: string;
      role: number;
      status: string;
      consent: string | null;
      sessionId: string | null;
      lastUsedAt: string | null;
    }>;
    now: number;
    sealed: boolean;
  }

  const getMe = async (who: LoginResult): Promise<MeBody> => {
    const res = await as(who).get('/api/e2ee/me').expect(200);
    return res.body as MeBody;
  };

  const sessionIdOf = (who: LoginResult): string => {
    const part = who.accessToken.split('.')[1];
    const claims = JSON.parse(
      Buffer.from(part, 'base64url').toString('utf8'),
    ) as { sid?: string };
    if (!claims.sid) throw new Error('token has no sid');
    return claims.sid;
  };

  const newAliceSession = async () => {
    const session = await loginUser(app, 'alice', password);
    return session;
  };

  beforeAll(async () => {
    process.env.OIDC_ALLOW_INSECURE_HTTP = 'true';
    delete process.env.PUBLIC_APP_URL;
    fakeProvider = await FakeOidcProvider.start();
    app = await createE2eApp();
    db = app.get(DatabaseService);
  });

  afterAll(async () => {
    process.env = environment;
    await app.close();
    await fake().stop();
  });

  afterEach(() => jest.restoreAllMocks());

  beforeEach(async () => {
    await resetDatabase(app);
    await seedInstanceInvite(app);
    await registerUser(app, { username: 'owner', password });
    aliceId = (await registerUser(app, { username: 'alice', password })).id;
    bobId = (await registerUser(app, { username: 'bob', password })).id;
    strangerId = (await registerUser(app, { username: 'stranger', password }))
      .id;
    owner = await loginUser(app, 'owner', password);
    alice = await loginUser(app, 'alice', password);
    bob = await loginUser(app, 'bob', password);
    stranger = await loginUser(app, 'stranger', password);
  });

  it('answers E2EE_OFF on every route while off, then exposes it when on', async () => {
    const publicOff = await http()
      .get('/api/instance/settings/public')
      .expect(200);
    const publicOffBody = publicOff.body as { encryptedDms: boolean };
    expect(publicOffBody.encryptedDms).toBe(false);

    for (const call of [
      as(alice).get('/api/e2ee/me'),
      as(alice).post('/api/e2ee/devices', {}),
      as(alice).post('/api/e2ee/lists', {}),
      as(alice).get(`/api/e2ee/lists?userIds=${aliceId}`),
      as(alice).post(`/api/e2ee/lists/${aliceId}/entries`, {}),
    ]) {
      const res = await call;
      expect(res.status).toBe(403);
      expect(res.body).toMatchObject({ errorCode: ErrorCode.E2EE_OFF });
    }

    await enableEncryptedDms();
    const publicOn = await http()
      .get('/api/instance/settings/public')
      .expect(200);
    const publicOnBody = publicOn.body as { encryptedDms: boolean };
    expect(publicOnBody.encryptedDms).toBe(true);
    const me = await getMe(alice);
    expect(me.lists).toEqual([]);
    expect(me.devices).toEqual([]);
    expect(me.sealed).toBe(false);
    expect(Math.abs(me.now - Math.floor(Date.now() / 1000))).toBeLessThan(10);
  });

  it('turned off again, keeps every route for someone with a list and no one else', async () => {
    await enableEncryptedDms();
    await as(alice)
      .post('/api/direct-messages', { userIds: [bobId], isGroup: false })
      .expect(201);
    const generation = Math.floor(Date.now() / 1000);
    const device = createDevice();
    const second = createDevice();
    const builder = new TestListBuilder(aliceId, generation).first(device);
    await registerDevice(alice, device).expect(200);
    await postList(alice, builder.build()).expect(200);
    await http()
      .patch('/api/instance/settings')
      .set('Authorization', bearer(owner))
      .send({ encryptedDms: false })
      .expect(200);

    await as(alice).get('/api/e2ee/me').expect(200);
    await as(alice).get(`/api/e2ee/lists?userIds=${aliceId}`).expect(200);
    await registerDevice(alice, device).expect(200);
    builder.add(device, second);
    await postEntries(alice, aliceId, generation, 2, [
      builder.entries[1],
    ]).expect(200);
    await postList(alice, builder.build()).expect(200);
    builder.remove(device, second);
    await postEntries(alice, aliceId, generation, 3, [
      builder.entries[2],
    ]).expect(200);

    for (const call of [
      as(bob).get('/api/e2ee/me'),
      registerDevice(bob, createDevice()),
      postList(
        bob,
        new TestListBuilder(bobId, generation).first(createDevice()).build(),
      ),
      as(bob).get(`/api/e2ee/lists?userIds=${aliceId}`),
      postEntries(bob, aliceId, generation, 3, [builder.entries[2]]),
    ]) {
      const res = await call;
      expect(res.status).toBe(403);
      expect(res.body).toMatchObject({ errorCode: ErrorCode.E2EE_OFF });
    }
  });

  it('stores a first list, shows own lists and devices, and refreshes the same keys', async () => {
    await enableEncryptedDms();
    const device = createDevice();
    const waiting = await registerDevice(alice, device).expect(200);
    const waitingBody = waiting.body as { status: string };
    expect(waitingBody.status).toBe('waiting');

    const generation = Math.floor(Date.now() / 1000);
    const list = new TestListBuilder(aliceId, generation).first(device).build();
    const created = await postList(alice, list).expect(200);
    expect(created.body).toMatchObject({
      userId: aliceId,
      generation,
      number: 1,
      head: b64(list.head),
    });

    const me = await getMe(alice);
    expect(me.lists).toEqual([
      {
        userId: aliceId,
        generation,
        number: 1,
        entries: b64(list.bytes),
        head: b64(list.head),
        identity: b64(list.identity),
      },
    ]);
    expect(me.devices).toHaveLength(1);
    expect(me.devices[0]).toMatchObject({
      id: device.id,
      role: 1,
      status: 'listed',
      sessionId: sessionIdOf(alice),
    });
    expect(typeof me.devices[0].lastUsedAt).toBe('string');

    const second = await newAliceSession();
    const refreshed = await registerDevice(second, device).expect(200);
    const refreshedBody = refreshed.body as { status: string };
    expect(refreshedBody.status).toBe('listed');
    const after = await getMe(second);
    expect(after.devices[0].sessionId).toBe(sessionIdOf(second));
  });

  it('two first lists at once: one wins and the other gets 409 with the winning head', async () => {
    await enableEncryptedDms();
    const second = await newAliceSession();
    const deviceA = createDevice();
    const deviceB = createDevice();
    const generation = Math.floor(Date.now() / 1000);
    const listA = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .build();
    const listB = new TestListBuilder(aliceId, generation)
      .first(deviceB)
      .build();

    const [first, other] = await Promise.all([
      postList(alice, listA),
      postList(second, listB),
    ]);
    const winner = first.status === 200 ? first : other;
    const loser = first.status === 200 ? other : first;
    expect([first.status, other.status].sort()).toEqual([200, 409]);
    const winnerBody = winner.body as { head: string };
    expect(loser.body).toMatchObject({
      errorCode: ErrorCode.CONFLICT,
      userId: aliceId,
      generation,
      number: 1,
      head: winnerBody.head,
    });
    expect(await db.e2eeDeviceList.count({ where: { userId: aliceId } })).toBe(
      1,
    );
  });

  it('two adds at once: one wins and the other forks with the stored head', async () => {
    await enableEncryptedDms();
    const generation = Math.floor(Date.now() / 1000);
    const deviceA = createDevice();
    const deviceB = createDevice();
    const deviceC = createDevice();
    const base = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .build();
    await postList(alice, base).expect(200);

    const withB = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .build();
    const withC = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceC)
      .build();
    const second = await newAliceSession();

    const [first, other] = await Promise.all([
      postEntries(alice, aliceId, generation, 2, [withB.entries[1]]),
      postEntries(second, aliceId, generation, 2, [withC.entries[1]]),
    ]);
    const winner = first.status === 200 ? first : other;
    const loser = first.status === 200 ? other : first;
    expect([first.status, other.status].sort()).toEqual([200, 409]);
    const winnerBody = winner.body as { head: string };
    expect(loser.body).toMatchObject({
      errorCode: ErrorCode.CONFLICT,
      generation,
      number: 2,
      head: winnerBody.head,
    });
    const me = await getMe(alice);
    expect(me.lists[0].number).toBe(2);
  });

  it('a stranger cannot read or write, and gets the same answers as for an unknown user', async () => {
    await enableEncryptedDms();
    const generation = Math.floor(Date.now() / 1000);
    const deviceA = createDevice();
    const deviceB = createDevice();
    const list = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .build();
    await postList(alice, list).expect(200);

    const continuation = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .build();

    const readKnown = await as(stranger)
      .get(`/api/e2ee/lists?userIds=${aliceId}`)
      .expect(200);
    const readUnknown = await as(stranger)
      .get(`/api/e2ee/lists?userIds=${randomUUID()}`)
      .expect(200);
    expect(readKnown.body).toEqual([]);
    expect(readKnown.body).toEqual(readUnknown.body);

    const writeKnown = await postEntries(stranger, aliceId, generation, 2, [
      continuation.entries[1],
    ]);
    const writeUnknown = await postEntries(
      stranger,
      randomUUID(),
      generation,
      2,
      [continuation.entries[1]],
    );
    expect(writeKnown.status).toBe(404);
    expect(writeUnknown.status).toBe(404);
    expect(writeKnown.body).toEqual(writeUnknown.body);
    expect(await db.e2eeDeviceList.count({ where: { userId: aliceId } })).toBe(
      1,
    );
    expect((await getMe(alice)).lists[0].number).toBe(1);
  });

  it('a friend can hand back entries, but cannot push a higher generation', async () => {
    await enableEncryptedDms();
    await as(alice)
      .post('/api/direct-messages', { userIds: [bobId], isGroup: false })
      .expect(201);
    const generation = Math.floor(Date.now() / 1000);
    const deviceA = createDevice();
    const deviceB = createDevice();
    const deviceC = createDevice();
    const base = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .build();
    await postList(alice, base).expect(200);
    const full = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .add(deviceA, deviceC)
      .build();

    const handed = await postEntries(bob, aliceId, generation, 2, [
      full.entries[1],
      full.entries[2],
    ]).expect(200);
    expect(handed.body).toMatchObject({
      userId: aliceId,
      generation,
      number: 3,
      head: b64(full.head),
    });

    const read = await as(bob)
      .get(`/api/e2ee/lists?userIds=${aliceId}`)
      .expect(200);
    const readBody = read.body as Array<{ number: number }>;
    expect(readBody).toHaveLength(1);
    expect(readBody[0].number).toBe(3);

    // Entries that fit the stored list, under another generation: only the
    // generation check can refuse them
    const more = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .add(deviceA, deviceC)
      .remove(deviceA, deviceC)
      .build();
    const mislabeled = await postEntries(bob, aliceId, generation + 1, 4, [
      more.entries[3],
    ]);
    expect(mislabeled.status).toBe(409);
    expect((await getMe(alice)).lists[0].number).toBe(3);

    const deviceD = createDevice();
    const newer = new TestListBuilder(aliceId, generation + 1)
      .first(deviceD)
      .build();
    const refused = await postEntries(bob, aliceId, generation + 1, 1, [
      newer.entries[0],
    ]);
    expect(refused.status).toBe(409);
    expect(refused.body).toMatchObject({
      errorCode: ErrorCode.CONFLICT,
      generation,
      number: 3,
      head: b64(full.head),
    });
    expect((await getMe(alice)).lists[0].number).toBe(3);
  });

  it('handles shorter, forked and longer entries', async () => {
    await enableEncryptedDms();
    const generation = Math.floor(Date.now() / 1000);
    const deviceA = createDevice();
    const deviceB = createDevice();
    const deviceC = createDevice();
    const two = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .build();
    await postList(alice, two).expect(200);

    const shorter = await postEntries(alice, aliceId, generation, 1, [
      two.entries[0],
    ]).expect(200);
    expect(shorter.body).toMatchObject({ number: 2, head: b64(two.head) });

    const forkedAtKnown = await postEntries(alice, aliceId, generation, 2, [
      new TestListBuilder(aliceId, generation)
        .first(deviceA)
        .add(deviceA, deviceC)
        .build().entries[1],
    ]);
    expect(forkedAtKnown.status).toBe(409);
    expect(forkedAtKnown.body).toMatchObject({
      errorCode: ErrorCode.CONFLICT,
      number: 2,
      head: b64(two.head),
    });

    const forkAtNext = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceC)
      .add(deviceA, deviceB)
      .build();
    const forkedNext = await postEntries(alice, aliceId, generation, 3, [
      forkAtNext.entries[2],
    ]);
    expect(forkedNext.status).toBe(409);
    expect(forkedNext.body).toMatchObject({
      errorCode: ErrorCode.CONFLICT,
      number: 2,
      head: b64(two.head),
    });

    const longer = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .add(deviceA, deviceC)
      .build();
    const grown = await postEntries(alice, aliceId, generation, 3, [
      longer.entries[2],
    ]).expect(200);
    expect(grown.body).toMatchObject({ number: 3, head: b64(longer.head) });
    expect((await getMe(alice)).lists[0].number).toBe(3);
  });

  it('handles whole lists that are shorter, forked or longer', async () => {
    await enableEncryptedDms();
    const generation = Math.floor(Date.now() / 1000);
    const deviceA = createDevice();
    const deviceB = createDevice();
    const deviceC = createDevice();
    const two = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .build();
    await postList(alice, two).expect(200);

    const shorter = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .build();
    const shortRes = await postList(alice, shorter).expect(200);
    expect(shortRes.body).toMatchObject({
      number: 2,
      head: b64(two.head),
    });

    const same = await postList(alice, two).expect(200);
    expect(same.body).toMatchObject({ number: 2, head: b64(two.head) });

    const forked = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceC)
      .build();
    const forkRes = await postList(alice, forked);
    expect(forkRes.status).toBe(409);
    expect(forkRes.body).toMatchObject({
      errorCode: ErrorCode.CONFLICT,
      generation,
      number: 2,
      head: b64(two.head),
    });

    const longer = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .add(deviceA, deviceC)
      .build();
    const longRes = await postList(alice, longer).expect(200);
    expect(longRes.body).toMatchObject({
      number: 3,
      head: b64(longer.head),
    });
    expect((await getMe(alice)).lists[0].number).toBe(3);
  });

  it('accepts the same entries twice as success with the current head', async () => {
    await enableEncryptedDms();
    const generation = Math.floor(Date.now() / 1000);
    const deviceA = createDevice();
    const deviceB = createDevice();
    const base = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .build();
    await postList(alice, base).expect(200);
    const full = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .build();

    const first = await postEntries(alice, aliceId, generation, 2, [
      full.entries[1],
    ]).expect(200);
    const second = await postEntries(alice, aliceId, generation, 2, [
      full.entries[1],
    ]).expect(200);
    expect(second.body).toEqual(first.body);
    expect((await getMe(alice)).lists[0].number).toBe(2);
  });

  it('a higher generation needs proof: none, wrong password, then the right one', async () => {
    await enableEncryptedDms();
    const second = await newAliceSession();
    const generation = Math.floor(Date.now() / 1000);
    const deviceA = createDevice();
    const base = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .build();
    await postList(alice, base).expect(200);

    const deviceB = createDevice();
    const newer = new TestListBuilder(aliceId, generation + 1)
      .first(deviceB)
      .build();
    const without = await postList(alice, newer);
    expect(without.status).toBe(400);
    const wrong = await postList(alice, newer, { password: 'wrong-password' });
    expect(wrong.status).toBe(403);
    const right = await postList(alice, newer, { password }).expect(200);
    expect(right.body).toMatchObject({
      generation: generation + 1,
      number: 1,
      head: b64(newer.head),
    });

    const me = await getMe(alice);
    expect(me.lists.map((list) => list.generation)).toEqual([
      generation,
      generation + 1,
    ]);
    expect(me.devices.find((device) => device.id === deviceA.id)?.status).toBe(
      'replaced',
    );
    expect(me.devices.find((device) => device.id === deviceB.id)?.status).toBe(
      'listed',
    );
    await as(second).get('/api/users/profile').expect(401);
    await as(alice).get('/api/users/profile').expect(200);
  });

  it('refuses a generation more than a day ahead of the server clock', async () => {
    await enableEncryptedDms();
    const device = createDevice();
    const ahead = Math.floor(Date.now() / 1000) + 24 * 60 * 60 + 120;
    const list = new TestListBuilder(aliceId, ahead).first(device).build();
    const res = await postList(alice, list);
    expect(res.status).toBe(400);
    expect(await db.e2eeDeviceList.count({ where: { userId: aliceId } })).toBe(
      0,
    );

    const top = new TestListBuilder(aliceId, 0xffffffff).first(device).build();
    expect((await postList(alice, top)).status).toBe(400);
  });

  it('keeps generation and number above 2^31 exact', async () => {
    await enableEncryptedDms();
    const generation = 2 ** 31;
    const deviceA = createDevice();
    const deviceB = createDevice();
    const list = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .build();
    await db.e2eeDeviceList.create({
      data: {
        userId: aliceId,
        generation: BigInt(generation),
        entries: Uint8Array.from(list.bytes),
        number: BigInt(list.number),
        head: Uint8Array.from(list.head),
        identity: Uint8Array.from(list.identity),
      },
    });

    const continued = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .build();
    const added = await postEntries(alice, aliceId, generation, 2, [
      continued.entries[1],
    ]).expect(200);
    expect(added.body).toMatchObject({
      generation,
      number: 2,
      head: b64(continued.head),
    });

    const highest = 0xffffffff;
    const deviceC = createDevice();
    const top = new TestListBuilder(aliceId, highest).first(deviceC).build();
    await db.e2eeDeviceList.create({
      data: {
        userId: aliceId,
        generation: BigInt(highest),
        entries: Uint8Array.from(top.bytes),
        number: BigInt(top.number),
        head: Uint8Array.from(top.head),
        identity: Uint8Array.from(top.identity),
      },
    });

    const me = await getMe(alice);
    expect(me.lists.find((row) => row.generation === generation)).toMatchObject(
      { number: 2 },
    );
    expect(me.lists.find((row) => row.generation === highest)).toMatchObject({
      number: 1,
      head: b64(top.head),
    });

    const overflow = await postEntries(alice, aliceId, 0x100000000, 1, [
      top.entries[0],
    ]);
    expect(overflow.status).toBe(400);
  });

  it('checks consent against the current list identity before storing it', async () => {
    await enableEncryptedDms();
    const generation = Math.floor(Date.now() / 1000);
    const deviceA = createDevice();
    const deviceB = createDevice();
    const list = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .build();
    await postList(alice, list).expect(200);

    const wrongConsent = deviceB.consentFor(
      aliceId,
      new Uint8Array(32).fill(7),
      1,
    );
    const bad = await registerDevice(alice, deviceB, {
      consent: b64(wrongConsent),
    });
    expect(bad.status).toBe(400);
    expect((await getMe(alice)).devices).toHaveLength(1);

    const goodConsent = deviceB.consentFor(aliceId, list.identity, 1);
    const waiting = await registerDevice(alice, deviceB, {
      consent: b64(goodConsent),
    }).expect(200);
    expect(waiting.body).toMatchObject({ status: 'waiting' });

    const stored = await db.e2eeDevice.findFirstOrThrow({
      where: { id: deviceB.id },
    });
    expect(stored.status).toBe('WAITING');
    expect(stored.consent).not.toBeNull();

    // Another session of the same person reads it, to add the device
    const me = await getMe(await newAliceSession());
    const row = me.devices.find((device) => device.id === deviceB.id)!;
    const user = e2ee.userIdFromUuid(aliceId)!;
    const body = e2ee.concat(
      user,
      list.identity,
      new Uint8Array([1, 1]),
      deviceB.signKey,
      deviceB.sealKey,
    );
    const checked = await e2ee.verifySignature(
      deviceB.signKey,
      'join',
      body,
      e2ee.base64UrlToBytes(row.consent!)!,
    );
    expect(checked.ok).toBe(true);
  });

  it('refuses the eleventh app device', async () => {
    await enableEncryptedDms();
    const generation = Math.floor(Date.now() / 1000);
    const devices = Array.from({ length: 11 }, () => createDevice());
    const builder = new TestListBuilder(aliceId, generation);
    builder.first(devices[0]);
    for (let i = 1; i < 10; i++) {
      builder.add(devices[0], devices[i]);
    }
    const ten = builder.build();
    await postList(alice, ten).expect(200);

    const eleventh = devices[10];
    const consent = eleventh.consentFor(aliceId, ten.identity, 1);
    const waiting = await registerDevice(alice, eleventh, {
      consent: b64(consent),
    }).expect(200);
    const waitingBody = waiting.body as { status: string };
    expect(waitingBody.status).toBe('waiting');

    builder.add(devices[0], eleventh);
    const over = builder.build();
    const res = await postEntries(alice, aliceId, generation, 11, [
      over.entries[10],
    ]);
    expect(res.status).toBe(400);
    expect((await getMe(alice)).lists[0].number).toBe(10);
  });

  it('removing a device ends its session, like signing it out', async () => {
    await enableEncryptedDms();
    const generation = Math.floor(Date.now() / 1000);
    const deviceA = createDevice();
    const deviceB = createDevice();
    const list = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .build();
    await postList(alice, list).expect(200);

    const second = await newAliceSession();
    const consent = deviceB.consentFor(aliceId, list.identity, 1);
    await registerDevice(second, deviceB, {
      consent: b64(consent),
    }).expect(200);

    const added = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .build();
    await postEntries(alice, aliceId, generation, 2, [added.entries[1]]).expect(
      200,
    );
    expect(
      (await getMe(second)).devices.find((d) => d.id === deviceB.id),
    ).toMatchObject({ status: 'listed', sessionId: sessionIdOf(second) });

    const removed = new TestListBuilder(aliceId, generation)
      .first(deviceA)
      .add(deviceA, deviceB)
      .remove(deviceA, deviceB)
      .build();
    await postEntries(alice, aliceId, generation, 3, [
      removed.entries[2],
    ]).expect(200);

    await as(second).get('/api/users/profile').expect(401);
    expect(
      await db.refreshToken.count({
        where: { userId: aliceId, familyId: sessionIdOf(second) },
      }),
    ).toBe(0);
    const me = await getMe(alice);
    expect(me.devices.find((d) => d.id === deviceB.id)?.status).toBe('removed');
  });

  it('registers only with the device’s own signature for this session', async () => {
    await enableEncryptedDms();
    const device = createDevice();
    const keys = { signKey: device.signKeyB64, sealKey: device.sealKeyB64 };
    const sid = sessionIdOf(alice);

    await as(alice).post('/api/e2ee/devices', keys).expect(400);
    const other = await newAliceSession();
    // Seen in another session, or made by another key, it is worth nothing
    await as(other)
      .post('/api/e2ee/devices', {
        ...keys,
        proof: b64(device.proofFor(aliceId, sid)),
      })
      .expect(400);
    await as(alice)
      .post('/api/e2ee/devices', {
        ...keys,
        proof: b64(createDevice().proofFor(aliceId, sid)),
      })
      .expect(400);
    await as(alice)
      .post('/api/e2ee/devices', {
        ...keys,
        proof: b64(device.proofFor(aliceId, sid, 2)),
      })
      .expect(400);
    expect(await db.e2eeDevice.count()).toBe(0);
    await registerDevice(alice, device).expect(200);
  });

  it('account deletion removes its devices but keeps its list', async () => {
    await enableEncryptedDms();
    const device = createDevice();
    const generation = Math.floor(Date.now() / 1000);
    const list = new TestListBuilder(aliceId, generation).first(device).build();
    await registerDevice(alice, device).expect(200);
    await postList(alice, list).expect(200);
    expect(await db.e2eeDeviceList.count({ where: { userId: aliceId } })).toBe(
      1,
    );
    expect(await db.e2eeDevice.count({ where: { userId: aliceId } })).toBe(1);

    await http()
      .delete(`/api/users/admin/${aliceId}`)
      .set('Authorization', bearer(owner))
      .expect(200);

    expect(await db.e2eeDeviceList.count({ where: { userId: aliceId } })).toBe(
      1,
    );
    expect(await db.e2eeDevice.count({ where: { userId: aliceId } })).toBe(0);
  });

  it('returns the list bytes that read as the stored list', async () => {
    await enableEncryptedDms();
    const device = createDevice();
    const generation = Math.floor(Date.now() / 1000);
    const list = new TestListBuilder(aliceId, generation).first(device).build();
    await postList(alice, list).expect(200);
    const me = await getMe(alice);
    const user = e2ee.userIdFromUuid(aliceId);
    expect(user).not.toBeNull();
    const read = await e2ee.readList(
      user!,
      e2ee.base64UrlToBytes(me.lists[0].entries)!,
    );
    expect('outcome' in read).toBe(false);
  });

  const tokensOf = (who: LoginResult) =>
    db.refreshToken.count({
      where: { userId: claimsOf(who).sub, familyId: claimsOf(who).sid },
    });
  const alive = async (who: LoginResult) =>
    (await as(who).get('/api/users/profile')).status;
  const now = () => Math.floor(Date.now() / 1000);
  const dmWithBob = () =>
    as(alice)
      .post('/api/direct-messages', { userIds: [bobId], isGroup: false })
      .expect(201);

  /** A list of device A; device B, registered in a session of its own, added. */
  const twoDevices = async () => {
    await enableEncryptedDms();
    const generation = now();
    const a = createDevice();
    const b = createDevice();
    const builder = new TestListBuilder(aliceId, generation).first(a);
    await registerDevice(alice, a).expect(200);
    await postList(alice, builder.build()).expect(200);
    const second = await newAliceSession();
    await registerDevice(second, b, {
      consent: b64(b.consentFor(aliceId, builder.build().identity)),
    }).expect(200);
    builder.add(a, b);
    await postEntries(alice, aliceId, generation, 2, [
      builder.entries[1],
    ]).expect(200);
    return { generation, a, b, builder, second };
  };

  describe('ending sessions', () => {
    const startOver = async () => {
      await enableEncryptedDms();
      const generation = now();
      await postList(
        alice,
        new TestListBuilder(aliceId, generation).first(createDevice()).build(),
      ).expect(200);
      return new TestListBuilder(aliceId, generation + 1)
        .first(createDevice())
        .build();
    };

    it('has ended them when the step after the change fails', async () => {
      const newer = await startOver();
      const other = await newAliceSession();
      jest
        .spyOn(app.get(SessionRevocationService), 'revokeSessions')
        .mockRejectedValueOnce(new Error('redis down'));

      await postList(alice, newer, { password }).expect(200);

      expect(await tokensOf(other)).toBe(0);
      expect(await tokensOf(alice)).toBe(1);
    });

    it('ends them when telling people about the list fails', async () => {
      const newer = await startOver();
      const other = await newAliceSession();
      // A private step: named through a type of its own
      const service: object = app.get(E2eeService);
      jest
        .spyOn(
          service as { notifyListChanged: () => Promise<void> },
          'notifyListChanged',
        )
        .mockRejectedValueOnce(new Error('database blip'));

      await postList(alice, newer, { password }).expect(200);

      expect(await tokensOf(other)).toBe(0);
      expect(await alive(other)).toBe(401);
    });

    it('ends a removed device’s session when sending events fails', async () => {
      const { generation, a, b, builder, second } = await twoDevices();
      builder.remove(a, b);
      const websocket = app.get(WebsocketService);
      for (const method of ['sendToRoom', 'sendToRooms'] as const) {
        jest.spyOn(websocket, method).mockImplementation(() => {
          throw new Error('adapter down');
        });
      }

      await postEntries(alice, aliceId, generation, 3, [
        builder.entries[2],
      ]).expect(200);
      jest.restoreAllMocks();

      expect(await tokensOf(second)).toBe(0);
      expect(await alive(second)).toBe(401);
    });

    it('changes nothing when the sessions cannot be ended with the list', async () => {
      const newer = await startOver();
      const other = await newAliceSession();
      jest
        .spyOn(app.get(AuthService), 'revokeAllOtherSessionsInTransaction')
        .mockRejectedValueOnce(new Error('database blip'));

      await postList(alice, newer, { password }).expect(500);
      expect(await db.e2eeDeviceList.count()).toBe(1);
      expect(await tokensOf(other)).toBe(1);

      await postList(alice, newer, { password }).expect(200);
      expect(await tokensOf(other)).toBe(0);
    });

    it('ends every session when the caller’s own has no live token', async () => {
      const newer = await startOver();
      const other = await newAliceSession();
      await db.refreshToken.deleteMany({
        where: { familyId: sessionIdOf(alice) },
      });

      await postList(alice, newer, { password }).expect(200);

      expect(await tokensOf(other)).toBe(0);
      expect(await alive(other)).toBe(401);
    });

    it('lets one session stand on one device row, so a stale one ends nothing', async () => {
      await enableEncryptedDms();
      const generation = now();
      const a = createDevice();
      const old = createDevice();
      const fresh = createDevice();
      const unlisted = createDevice();
      const builder = new TestListBuilder(aliceId, generation).first(a);
      await postList(alice, builder.build()).expect(200);
      const { identity } = builder.build();
      const laptop = await newAliceSession();
      const consent = (device: TestDevice) => ({
        consent: b64(device.consentFor(aliceId, identity)),
      });

      await registerDevice(laptop, old, consent(old)).expect(200);
      builder.add(a, old);
      await postEntries(alice, aliceId, generation, 2, [
        builder.entries[1],
      ]).expect(200);
      await registerDevice(laptop, unlisted, consent(unlisted)).expect(200);
      await registerDevice(laptop, fresh, consent(fresh)).expect(200);
      builder.add(a, fresh);
      await postEntries(alice, aliceId, generation, 3, [
        builder.entries[2],
      ]).expect(200);

      const rows = (await getMe(alice)).devices;
      expect(rows.map((row) => row.id)).not.toContain(unlisted.id);
      expect(rows.find((row) => row.id === old.id)?.sessionId).toBeNull();

      builder.remove(a, old);
      const removed = await postEntries(alice, aliceId, generation, 4, [
        builder.entries[3],
      ]).expect(200);
      expect(removed.body).toMatchObject({ sessionUnknown: [old.id] });
      expect(await alive(laptop)).toBe(200);
    });

    it('ends the session when a friend hands back the removal', async () => {
      await dmWithBob();
      const { generation, a, b, builder, second } = await twoDevices();
      builder.remove(a, b);

      const handed = await postEntries(bob, aliceId, generation, 3, [
        builder.entries[2],
      ]).expect(200);

      expect(handed.body).not.toHaveProperty('sessionUnknown');
      expect(await alive(second)).toBe(401);
      expect(await alive(bob)).toBe(200);
    });
  });

  describe('older device lists', () => {
    const { waitBlocked } = lockHarness(() => db);

    /** A newest list of one device, registered in alice's session. */
    const listedNewest = async () => {
      await enableEncryptedDms();
      const generation = now();
      const device = createDevice();
      const newest = new TestListBuilder(aliceId, generation)
        .first(device)
        .build();
      await postList(alice, newest).expect(200);
      await registerDevice(alice, device).expect(200);
      return { generation, device, newest };
    };

    const olderList = (generation: number) =>
      new TestListBuilder(aliceId, generation).first(createDevice()).build();

    /** Rows that only count towards the limits; nothing reads them. */
    const fillerRows = (generations: number[], bytes = 1) =>
      db.e2eeDeviceList.createMany({
        data: generations.map((generation) => ({
          userId: aliceId,
          generation: BigInt(generation),
          entries: new Uint8Array(bytes),
          number: 0n,
          head: new Uint8Array(40),
          identity: new Uint8Array(32),
        })),
      });

    const listRows = async () =>
      (
        await db.e2eeDeviceList.findMany({
          where: { userId: aliceId },
          orderBy: { generation: 'asc' },
        })
      ).map((row) => [Number(row.generation), Number(row.number)]);

    /** Send a request now; supertest waits for `then` otherwise. */
    const send = (test: request.Test) => test.then((response) => response);

    const devicesSessionsNotes = async () => ({
      devices: await db.e2eeDevice.findMany({
        where: { userId: aliceId },
        orderBy: { id: 'asc' },
      }),
      sessions: await db.refreshToken.findMany({
        where: { userId: aliceId },
        orderBy: { id: 'asc' },
      }),
      notes: await db.e2eeHandover.findMany({
        where: { userId: aliceId },
        orderBy: { deviceId: 'asc' },
      }),
    });

    it('stores an older list without touching devices, sessions or notes, and shows both in order', async () => {
      await enableEncryptedDms();
      await dmWithBob();
      const generation = now();
      const newestDevice = createDevice();
      const newest = new TestListBuilder(aliceId, generation)
        .first(newestDevice)
        .build();
      await postList(alice, newest).expect(200);
      await registerDevice(alice, newestDevice).expect(200);

      const oldDevice = createDevice();
      const builder = new TestListBuilder(aliceId, generation - 1)
        .first(newestDevice)
        .add(newestDevice, oldDevice)
        .remove(newestDevice, oldDevice);
      const first = builder.build();
      await db.e2eeHandover.create({
        data: {
          userId: aliceId,
          deviceId: oldDevice.id,
          note: Uint8Array.from([1, 2, 3]),
        },
      });
      const before = await devicesSessionsNotes();

      const stored = await postList(alice, first).expect(200);

      const answer = {
        userId: aliceId,
        generation,
        number: 1,
        head: b64(newest.head),
        sessionUnknown: [],
      };
      expect(stored.body).toEqual(answer);
      expect(await devicesSessionsNotes()).toEqual(before);

      const older = builder.remove(newestDevice, newestDevice).build();
      const grown = await postList(alice, older).expect(200);

      expect(grown.body).toEqual(answer);
      expect(await devicesSessionsNotes()).toEqual(before);
      expect(await alive(alice)).toBe(200);

      const me = await getMe(alice);
      expect(me.lists).toEqual([
        {
          userId: aliceId,
          generation: generation - 1,
          number: older.number,
          entries: b64(older.bytes),
          head: b64(older.head),
          identity: b64(older.identity),
        },
        {
          userId: aliceId,
          generation,
          number: newest.number,
          entries: b64(newest.bytes),
          head: b64(newest.head),
          identity: b64(newest.identity),
        },
      ]);
      const friend = await as(bob)
        .get(`/api/e2ee/lists?userIds=${aliceId}`)
        .expect(200);
      expect(
        (friend.body as Array<{ generation: number; head: string }>).map(
          (row) => [row.generation, row.head],
        ),
      ).toEqual([
        [generation - 1, b64(older.head)],
        [generation, b64(newest.head)],
      ]);
    });

    it('answers a repeat or beginning with the newest head, extends a longer one, and refuses a fork', async () => {
      await enableEncryptedDms();
      const generation = now();
      const newestDevice = createDevice();
      const newest = new TestListBuilder(aliceId, generation)
        .first(newestDevice)
        .build();
      await postList(alice, newest).expect(200);
      await registerDevice(alice, newestDevice).expect(200);
      const oldA = createDevice();
      const oldB = createDevice();
      const oldC = createDevice();
      const oldBase = new TestListBuilder(aliceId, generation - 1)
        .first(oldA)
        .add(oldA, oldB)
        .build();
      await postList(alice, oldBase).expect(200);
      const expected = {
        userId: aliceId,
        generation,
        number: 1,
        head: b64(newest.head),
        sessionUnknown: [],
      };

      const repeat = await postList(alice, oldBase).expect(200);
      expect(repeat.body).toEqual(expected);

      const beginning = new TestListBuilder(aliceId, generation - 1)
        .first(oldA)
        .build();
      const short = await postList(alice, beginning).expect(200);
      expect(short.body).toEqual(expected);

      const longer = new TestListBuilder(aliceId, generation - 1)
        .first(oldA)
        .add(oldA, oldB)
        .add(oldA, oldC)
        .build();
      const grown = await postList(alice, longer).expect(200);
      expect(grown.body).toEqual(expected);

      const forked = new TestListBuilder(aliceId, generation - 1)
        .first(oldA)
        .add(oldA, createDevice())
        .build();
      const fork = await postList(alice, forked);
      expect(fork.status).toBe(409);
      expect(fork.body).toMatchObject({
        errorCode: ErrorCode.CONFLICT,
        userId: aliceId,
        generation: generation - 1,
        number: 3,
        head: b64(longer.head),
      });

      const me = await getMe(alice);
      expect(me.lists.map((row) => row.generation)).toEqual([
        generation - 1,
        generation,
      ]);
      expect(me.lists[0]).toMatchObject({
        generation: generation - 1,
        number: 3,
        entries: b64(longer.bytes),
        head: b64(longer.head),
      });
      expect(me.lists[1]).toMatchObject({
        generation,
        number: 1,
        head: b64(newest.head),
      });
      const devices = await db.e2eeDevice.findMany({
        where: { userId: aliceId },
      });
      expect(devices).toHaveLength(1);
      expect(devices[0]).toMatchObject({
        id: newestDevice.id,
        role: 1,
        status: 'LISTED',
      });
    });

    it('accepts an older list as the fiftieth and refuses the next with E2EE_LISTS_FULL', async () => {
      const { generation, newest } = await listedNewest();
      await fillerRows(
        Array.from({ length: 48 }, (_, index) => generation - 3 - index),
      );

      const fiftieth = new TestListBuilder(aliceId, generation - 1)
        .first(createDevice())
        .build();
      const accepted = await postList(alice, fiftieth).expect(200);
      expect(accepted.body).toMatchObject({
        userId: aliceId,
        generation,
        number: 1,
        head: b64(newest.head),
        sessionUnknown: [],
      });
      expect(
        await db.e2eeDeviceList.count({ where: { userId: aliceId } }),
      ).toBe(50);

      const refused = new TestListBuilder(aliceId, generation - 2)
        .first(createDevice())
        .build();
      const full = await postList(alice, refused);
      expect(full.status).toBe(409);
      expect(full.body).toMatchObject({
        errorCode: ErrorCode.E2EE_LISTS_FULL,
      });
      expect(
        await db.e2eeDeviceList.count({ where: { userId: aliceId } }),
      ).toBe(50);

      // Starting over is not held back by the lists kept
      const next = new TestListBuilder(aliceId, generation + 1)
        .first(createDevice())
        .build();
      await postList(alice, next, { password }).expect(200);
    });

    it('stores the longer of one older list posted twice behind a held person row', async () => {
      const { generation, newest } = await listedNewest();
      const builder = new TestListBuilder(aliceId, generation - 1);
      const a = createDevice();
      const short = builder.first(a).build();
      const long = builder.add(a, createDevice()).build();
      const lock = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "User" WHERE "id" = ${aliceId} FOR UPDATE`,
      );
      await lock.locked;
      const sent: Array<Promise<request.Response>> = [];
      try {
        sent.push(send(postList(alice, short)));
        await waitBlocked(1);
        sent.push(send(postList(alice, long)));
        await waitBlocked(2);
      } finally {
        await lock.release();
      }

      for (const response of await Promise.all(sent)) {
        expect(response.status).toBe(200);
        expect(response.body).toMatchObject({ head: b64(newest.head) });
      }
      expect(await listRows()).toEqual([
        [generation - 1, 2],
        [generation, 1],
      ]);
    });

    it('keeps to fifty lists when two arrive behind a held newest list', async () => {
      const { generation } = await listedNewest();
      await fillerRows(
        Array.from({ length: 48 }, (_, index) => generation - 3 - index),
      );
      const lock = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "E2eeDeviceList"
            WHERE "userId" = ${aliceId} AND "generation" = ${generation}
            FOR UPDATE`,
      );
      await lock.locked;
      const sent: Array<Promise<request.Response>> = [];
      try {
        sent.push(send(postList(alice, olderList(generation - 1))));
        await waitBlocked(1);
        sent.push(send(postList(alice, olderList(generation - 2))));
        await waitBlocked(2);
      } finally {
        await lock.release();
      }

      const [first, second] = await Promise.all(sent);
      expect(first.status).toBe(200);
      expect(second.status).toBe(409);
      expect(second.body).toMatchObject({
        errorCode: ErrorCode.E2EE_LISTS_FULL,
      });
      expect(
        await db.e2eeDeviceList.count({ where: { userId: aliceId } }),
      ).toBe(50);
    });

    it('makes a stored older list longer while fifty are stored', async () => {
      const { generation } = await listedNewest();
      const builder = new TestListBuilder(aliceId, generation - 1);
      const a = createDevice();
      await postList(alice, builder.first(a).build()).expect(200);
      await fillerRows(
        Array.from({ length: 48 }, (_, index) => generation - 3 - index),
      );

      await postList(alice, builder.add(a, createDevice()).build()).expect(200);

      expect(await listRows()).toContainEqual([generation - 1, 2]);
    });

    describe('the bytes of all lists together', () => {
      const limit = E2EE_MAX_ALL_LISTS_BYTES;
      const resizeFiller = (generation: number, bytes: number) =>
        db.e2eeDeviceList.update({
          where: {
            userId_generation: {
              userId: aliceId,
              generation: BigInt(generation),
            },
          },
          data: { entries: new Uint8Array(bytes) },
        });

      it('takes a new older list up to the limit and refuses one byte past it', async () => {
        const { generation, newest } = await listedNewest();
        const older = olderList(generation - 1);
        const room = limit - newest.bytes.length - older.bytes.length;
        await fillerRows([generation - 100], room + 1);

        const full = await postList(alice, older);

        expect(full.status).toBe(409);
        expect(full.body).toMatchObject({
          errorCode: ErrorCode.E2EE_LISTS_FULL,
        });
        expect(await listRows()).toHaveLength(2);

        await resizeFiller(generation - 100, room);
        await postList(alice, older).expect(200);
        expect(await listRows()).toHaveLength(3);

        // Starting over is not held back by the bytes kept
        await postList(alice, olderList(generation + 1), { password }).expect(
          200,
        );
      });

      it('makes a stored list longer up to the limit and refuses one byte past it', async () => {
        const { generation, newest } = await listedNewest();
        const builder = new TestListBuilder(aliceId, generation - 1);
        const a = createDevice();
        const short = builder.first(a).build();
        const long = builder.add(a, createDevice()).build();
        await postList(alice, short).expect(200);
        const room = limit - newest.bytes.length - long.bytes.length;
        await fillerRows([generation - 100], room + 1);

        const full = await postList(alice, long);

        expect(full.status).toBe(409);
        expect(full.body).toMatchObject({
          errorCode: ErrorCode.E2EE_LISTS_FULL,
        });
        expect(await listRows()).toContainEqual([generation - 1, 1]);
        // A repeat adds nothing, so it still answers
        await postList(alice, short).expect(200);

        await resizeFiller(generation - 100, room);
        await postList(alice, long).expect(200);
        expect(await listRows()).toContainEqual([generation - 1, 2]);
      });
    });

    describe('from a session without a listed app device', () => {
      const setRow = (id: string, data: object) =>
        db.e2eeDevice.update({
          where: { userId_id: { userId: aliceId, id } },
          data,
        });

      it.each<[string, (device: TestDevice) => Promise<LoginResult>]>([
        [
          'no device',
          async (device) => {
            await db.e2eeDevice.deleteMany({ where: { id: device.id } });
            return alice;
          },
        ],
        [
          'a waiting device',
          async (device) => {
            await setRow(device.id, { status: 'WAITING' });
            return alice;
          },
        ],
        [
          'a removed device',
          async (device) => {
            await setRow(device.id, { status: 'REMOVED' });
            return alice;
          },
        ],
        ['a device listed for another session', () => newAliceSession()],
        [
          'a recovery key',
          async (device) => {
            await setRow(device.id, { role: 2 });
            return alice;
          },
        ],
        [
          'only another person’s device on this session id',
          async (device) => {
            const row = await db.e2eeDevice.findFirstOrThrow({
              where: { id: device.id },
            });
            await db.e2eeDevice.delete({
              where: { userId_id: { userId: aliceId, id: device.id } },
            });
            await db.e2eeDevice.create({
              data: { ...row, userId: bobId },
            });
            return alice;
          },
        ],
      ])('refuses one with %s', async (_name, arrange) => {
        const { generation, device, newest } = await listedNewest();
        const who = await arrange(device);

        const res = await postList(who, olderList(generation - 1));

        expect(res.status).toBe(409);
        expect(res.body).toMatchObject({
          errorCode: ErrorCode.CONFLICT,
          userId: aliceId,
          generation,
          number: 1,
          head: b64(newest.head),
        });
        expect(await listRows()).toEqual([[generation, 1]]);
      });
    });

    it('refuses a start over that another one overtook', async () => {
      const { generation } = await listedNewest();
      const second = await newAliceSession();
      const third = await newAliceSession();
      const overtaken = olderList(generation + 1);
      const winner = olderList(generation + 2);
      const lock = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "User" WHERE "id" = ${aliceId} FOR UPDATE`,
      );
      await lock.locked;
      const sent: Array<Promise<request.Response>> = [];
      try {
        sent.push(send(postList(third, winner, { password })));
        await waitBlocked(1);
        sent.push(send(postList(second, overtaken, { password })));
        await waitBlocked(2);
      } finally {
        await lock.release();
      }

      const [won, lost] = await Promise.all(sent);
      expect(won.status).toBe(200);
      expect(lost.status).toBe(409);
      expect(lost.body).toMatchObject({
        errorCode: ErrorCode.CONFLICT,
        generation: generation + 2,
        head: b64(winner.head),
      });
      expect(await listRows()).toEqual([
        [generation, 1],
        [generation + 2, 1],
      ]);
    });

    it('says something is sealed only for a key sealed to a device on the newest list', async () => {
      await dmWithBob();
      const { generation, device } = await listedNewest();
      const dm = await db.directMessageGroup.findFirstOrThrow();
      const keyRef = Uint8Array.from(randomBytes(32));
      await db.e2eeSendingKey.create({
        data: {
          keyRef,
          directMessageGroupId: dm.id,
          userId: aliceId,
          deviceId: device.id,
          header: Uint8Array.from([1]),
          recordNumber: 0n,
        },
      });
      const sealTo = (deviceId: string) =>
        db.e2eeSealedKey.create({
          data: {
            keyRef,
            userId: aliceId,
            deviceId,
            sealed: Uint8Array.from(createSeal()),
          },
        });
      expect((await getMe(alice)).sealed).toBe(false);

      // Removed from the newest list
      const removed = createDevice();
      const phone = await newAliceSession();
      await registerDevice(phone, removed, {
        consent: b64(
          removed.consentFor(
            aliceId,
            new TestListBuilder(aliceId, generation).first(device).build()
              .identity,
          ),
        ),
      }).expect(200);
      await db.e2eeDevice.update({
        where: { userId_id: { userId: aliceId, id: removed.id } },
        data: { status: 'REMOVED' },
      });
      await sealTo(removed.id);
      expect((await getMe(alice)).sealed).toBe(false);

      await sealTo(device.id);
      expect((await getMe(alice)).sealed).toBe(true);

      // Started over: what is sealed to the earlier list's device counts no more
      const next = createDevice();
      await postList(
        alice,
        new TestListBuilder(aliceId, generation + 1).first(next).build(),
        { password },
      ).expect(200);
      expect((await getMe(alice)).sealed).toBe(false);
    });

    it('lets the nightly clean-up count removals on an older list a listed device stored', async () => {
      await dmWithBob();
      const { generation, device } = await listedNewest();
      const recovery = createDevice();
      const older = new TestListBuilder(aliceId, generation - 1)
        .first(device)
        .add(device, recovery, 2)
        .remove(device, recovery)
        .remove(device, device)
        .build();
      const dm = await db.directMessageGroup.findFirstOrThrow();
      const keyRef = Uint8Array.from(randomBytes(32));
      await db.e2eeSendingKey.create({
        data: {
          keyRef,
          directMessageGroupId: dm.id,
          userId: aliceId,
          deviceId: device.id,
          header: Uint8Array.from([1]),
          recordNumber: 0n,
        },
      });
      await db.e2eeSealedKey.createMany({
        data: [device.id, recovery.id].map((deviceId) => ({
          keyRef,
          userId: aliceId,
          deviceId,
          sealed: Uint8Array.from(createSeal()),
        })),
      });

      await postList(alice, older).expect(200);
      await app.get(E2eeKeysService).cleanupE2ee();

      // Removed on the older list only; the other is active on the newest
      expect(
        (await db.e2eeSealedKey.findMany({ where: { userId: aliceId } })).map(
          (row) => row.deviceId,
        ),
      ).toEqual([device.id]);
    });
  });

  describe('entries that remove and add at once', () => {
    it('removes an old recovery key and adds a new one in one request', async () => {
      await enableEncryptedDms();
      const generation = now();
      const app = createDevice();
      const oldRecovery = createDevice();
      const newRecovery = createDevice();
      const builder = new TestListBuilder(aliceId, generation).first(app);
      await postList(alice, builder.build()).expect(200);
      const identity = builder.build().identity;
      builder.add(app, oldRecovery, 2);
      await postEntries(alice, aliceId, generation, 2, [
        builder.entries[1],
      ]).expect(200);
      builder.remove(app, oldRecovery);
      builder.add(app, newRecovery, 2);

      const added = await postEntries(alice, aliceId, generation, 3, [
        builder.entries[2],
        builder.entries[3],
      ]).expect(200);

      const list = builder.build();
      expect(added.body).toMatchObject({
        userId: aliceId,
        generation,
        number: 4,
        head: b64(list.head),
        sessionUnknown: [],
      });
      const rows = await db.e2eeDevice.findMany({
        where: { userId: aliceId },
        orderBy: { id: 'asc' },
      });
      expect(rows).toHaveLength(3);
      expect(rows.find((row) => row.id === app.id)).toMatchObject({
        role: 1,
        status: 'LISTED',
      });
      const oldRow = rows.find((row) => row.id === oldRecovery.id);
      const newRow = rows.find((row) => row.id === newRecovery.id);
      expect(oldRow).toMatchObject({ role: 2, status: 'REMOVED' });
      expect(newRow).toMatchObject({ role: 2, status: 'LISTED' });
      expect(Array.from(oldRow!.consent!)).toEqual(
        Array.from(oldRecovery.consentFor(aliceId, identity, 2)),
      );
      expect(Array.from(newRow!.consent!)).toEqual(
        Array.from(newRecovery.consentFor(aliceId, identity, 2)),
      );
    });
  });

  describe('a whole list with a removal in it', () => {
    it('removes like added entries do, and the key stays removed', async () => {
      await enableEncryptedDms();
      const generation = now();
      const a = createDevice();
      const b = createDevice();
      const phone = await newAliceSession();
      await registerDevice(phone, b).expect(200);
      const list = new TestListBuilder(aliceId, generation)
        .first(a)
        .add(a, b)
        .remove(a, b)
        .build();

      const created = await postList(alice, list).expect(200);

      expect(created.body).toMatchObject({ sessionUnknown: [] });
      expect(await alive(phone)).toBe(401);
      expect((await getMe(alice)).devices.map((d) => d.status).sort()).toEqual([
        'listed',
        'removed',
      ]);
      await db.e2eeDevice.deleteMany({ where: { id: b.id } });
      const again = await newAliceSession();
      const registered = await registerDevice(again, b, {
        consent: b64(b.consentFor(aliceId, list.identity)),
      }).expect(200);
      expect(registered.body).toMatchObject({ status: 'removed' });
    });

    it('takes a new seal key into the row', async () => {
      await enableEncryptedDms();
      const a = createDevice();
      const seal = createDevice().sealKey;
      const list = new TestListBuilder(aliceId, now())
        .first(a)
        .newSeal(a, seal)
        .build();

      await postList(alice, list).expect(200);

      const res = await as(alice).get('/api/e2ee/me').expect(200);
      const me = res.body as { devices: Array<{ sealKey: string }> };
      expect(me.devices[0].sealKey).toBe(b64(seal));
    });
  });

  describe('which session a device has', () => {
    it('is named by registering only, and an unknown one is told to the owner', async () => {
      await enableEncryptedDms();
      await dmWithBob();
      const generation = now();
      const a = createDevice();
      const b = createDevice();
      const builder = new TestListBuilder(aliceId, generation).first(a);
      await postList(alice, builder.build()).expect(200);
      expect((await getMe(alice)).devices[0].sessionId).toBeNull();

      builder.add(a, b).remove(a, a);
      const res = await postEntries(alice, aliceId, generation, 2, [
        builder.entries[1],
        builder.entries[2],
      ]).expect(200);
      expect(res.body).toMatchObject({ sessionUnknown: [a.id] });
      const friend = await postEntries(bob, aliceId, generation, 3, [
        builder.entries[2],
      ]).expect(200);
      expect(friend.body).not.toHaveProperty('sessionUnknown');
    });
  });

  describe('who a device row belongs to', () => {
    it('lets two people hold the same device id', async () => {
      await enableEncryptedDms();
      const generation = now();
      const a = createDevice();
      const b = createDevice();
      const builder = new TestListBuilder(aliceId, generation).first(a);
      await postList(alice, builder.build()).expect(200);
      await registerDevice(bob, b).expect(200);

      builder.add(a, b);
      await postEntries(alice, aliceId, generation, 2, [
        builder.entries[1],
      ]).expect(200);
      await registerDevice(alice, b).expect(200);

      expect(await db.e2eeDevice.count({ where: { id: b.id } })).toBe(2);
      expect((await getMe(bob)).devices[0].status).toBe('waiting');
    });

    it('refuses other keys or another role for a row that was listed', async () => {
      const { generation, a, b, builder, second } = await twoDevices();
      const seal = createDevice().sealKey;
      const sid = sessionIdOf(second);
      const otherSeal = (device: TestDevice) => ({
        signKey: device.signKeyB64,
        sealKey: b64(seal),
        proof: b64(device.proofFor(aliceId, sid, 1, seal)),
        consent: b64(device.consentFor(aliceId, builder.build().identity)),
      });
      builder.remove(a, b);
      await postEntries(alice, aliceId, generation, 3, [
        builder.entries[2],
      ]).expect(200);
      const again = await newAliceSession();
      await as(again)
        .post('/api/e2ee/devices', {
          ...otherSeal(b),
          proof: b64(b.proofFor(aliceId, sessionIdOf(again), 1, seal)),
        })
        .expect(409);

      await postList(
        alice,
        new TestListBuilder(aliceId, generation + 1)
          .first(createDevice())
          .build(),
        { password },
      ).expect(200);
      await as(alice)
        .post('/api/e2ee/devices', {
          ...otherSeal(a),
          proof: b64(a.proofFor(aliceId, sessionIdOf(alice), 1, seal)),
        })
        .expect(409);
      // A recovery key is never a device in a session
      await registerDevice(alice, createDevice(), { role: 2 }).expect(400);
    });

    it('allows twenty waiting devices a person', async () => {
      await enableEncryptedDms();
      const first = createDevice();
      await registerDevice(alice, first).expect(200);
      await db.e2eeDevice.createMany({
        data: Array.from({ length: 19 }, () => ({
          id: randomUUID(),
          userId: aliceId,
          role: 1,
          signKey: new Uint8Array(32),
          sealKey: new Uint8Array(32),
        })),
      });

      const other = await newAliceSession();
      await registerDevice(other, createDevice()).expect(409);
      // The same session's waiting row makes way, and a known one still comes
      await registerDevice(alice, createDevice()).expect(200);
      expect(await db.e2eeDevice.count({ where: { userId: aliceId } })).toBe(
        20,
      );
    });
  });

  describe('long lists and repeats', () => {
    it('takes a full list whole, and no more than 512 KB of request', async () => {
      await enableEncryptedDms();
      const a = createDevice();
      const builder = new TestListBuilder(aliceId, now()).first(a);
      for (let i = 0; i < 510; i++) {
        const device = createDevice();
        builder.add(a, device).remove(a, device);
      }
      const full = builder.build();
      expect(b64(full.bytes).length).toBeGreaterThan(300 * 1024);

      const created = await postList(alice, full).expect(200);

      expect(created.body).toMatchObject({ number: 1021 });
      expect(await db.e2eeDevice.count({ where: { userId: aliceId } })).toBe(
        511,
      );
      await as(bob)
        .post('/api/e2ee/lists', { entries: 'A'.repeat(512 * 1024) })
        .expect(413);
      await as(bob)
        .post(`/api/e2ee/lists/${bobId}/entries`, {
          generation: 1,
          from: 1,
          entries: ['A'.repeat(120 * 1024)],
        })
        .expect(413);
    }, 60_000);

    it('answers a repeat without waiting for the person’s row', async () => {
      const { generation, builder } = await twoDevices();
      const lock = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "User" WHERE "id" = ${aliceId} FOR UPDATE`,
      );
      await lock.locked;
      try {
        await postList(alice, builder.build()).timeout(3000).expect(200);
        await postEntries(alice, aliceId, generation, 2, [builder.entries[1]])
          .timeout(3000)
          .expect(200);
      } finally {
        await lock.release();
      }
    });
  });

  describe('who can read', () => {
    it('stops with leaving the group', async () => {
      await enableEncryptedDms();
      const dm = await as(alice)
        .post('/api/direct-messages', {
          userIds: [bobId, strangerId],
          isGroup: true,
        })
        .expect(201);
      const generation = now();
      const a = createDevice();
      const builder = new TestListBuilder(aliceId, generation).first(a);
      await postList(alice, builder.build()).expect(200);
      const read = () =>
        as(stranger).get(`/api/e2ee/lists?userIds=${aliceId}`).expect(200);
      expect((await read()).body).toHaveLength(1);

      await http()
        .delete(
          `/api/direct-messages/${(dm.body as { id: string }).id}/members/me`,
        )
        .set('Authorization', bearer(stranger))
        .expect(204);

      expect((await read()).body).toEqual([]);
      builder.add(a, createDevice());
      await postEntries(stranger, aliceId, generation, 2, [
        builder.entries[1],
      ]).expect(404);
    });

    it('stays with a blocked person in an old DM, and ends with a ban', async () => {
      await enableEncryptedDms();
      await dmWithBob();
      await postList(
        alice,
        new TestListBuilder(aliceId, now()).first(createDevice()).build(),
      ).expect(200);
      const read = () => as(bob).get(`/api/e2ee/lists?userIds=${aliceId}`);
      await as(alice).post(`/api/users/block/${bobId}`).expect(201);
      expect((await read()).body).toHaveLength(1);

      await http()
        .patch(`/api/users/admin/${bobId}/ban`)
        .set('Authorization', bearer(owner))
        .send({ banned: true })
        .expect(200);

      expect((await read()).status).toBe(401);
    });
  });

  describe('proof for a new list', () => {
    it('refuses null values as no proof', async () => {
      await enableEncryptedDms();
      const generation = now();
      await postList(
        alice,
        new TestListBuilder(aliceId, generation).first(createDevice()).build(),
      ).expect(200);
      const newer = new TestListBuilder(aliceId, generation + 1)
        .first(createDevice())
        .build();

      await postList(alice, newer, { oidcFlow: null, proofNonce: 'x' }).expect(
        400,
      );
    });

    it('takes a provider sign-in made for it, once', async () => {
      await enableEncryptedDms();
      await http()
        .patch('/api/instance/oidc')
        .set('Authorization', bearer(owner))
        .send({
          enabled: true,
          issuerUrl: fake().issuer,
          clientId: fake().clientId,
          clientSecret: fake().clientSecret,
          publicUrl: 'https://chat.test',
        })
        .expect(200);
      fake().reset();
      fake().claims = { sub: 'alice-at-provider' };
      await db.userIdentity.create({
        data: {
          userId: aliceId,
          issuer: fake().issuer,
          subject: 'alice-at-provider',
        },
      });
      const generation = now();
      await postList(
        alice,
        new TestListBuilder(aliceId, generation).first(createDevice()).build(),
      ).expect(200);

      const nonce = randomBytes(32).toString('base64url');
      const started = await as(alice)
        .post('/api/auth/oidc/start-linked', {
          purpose: 'confirm',
          codeChallenge: nonce,
          confirmFor: 'e2eeList',
        })
        .expect(200);
      const { flow, url } = started.body as { flow: string; url: string };
      const cookie = getSetCookies(started)
        .find((c) => c.includes('oidc-'))!
        .split(';')[0];
      const callback = fake().authorize(url);
      await http()
        .get(`${callback.pathname}${callback.search}`)
        .set('Cookie', cookie)
        .expect(302);
      await http()
        .post('/api/auth/oidc/resolve')
        .set('Cookie', cookie)
        .send({ flow })
        .expect(200);

      const newer = (offset: number) =>
        new TestListBuilder(aliceId, generation + offset)
          .first(createDevice())
          .build();
      const proof = { oidcFlow: flow, proofNonce: nonce };
      await postList(alice, newer(1), proof).expect(200);
      const used = await postList(alice, newer(2), proof);
      expect(used.status).toBe(400);
      expect(await db.e2eeDeviceList.count()).toBe(2);
    });
  });
});
