import { randomUUID } from 'crypto';
import * as request from 'supertest';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  LoginResult,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import {
  b64,
  createDevice,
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

  const registerDevice = (
    who: LoginResult,
    device: TestDevice,
    extra: object = {},
  ) =>
    as(who).post('/api/e2ee/devices', {
      signKey: device.signKeyB64,
      sealKey: device.sealKeyB64,
      ...extra,
    });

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
    app = await createE2eApp();
    db = app.get(DatabaseService);
  });

  afterAll(async () => {
    await app.close();
  });

  beforeEach(async () => {
    await resetDatabase(app);
    await seedInstanceInvite(app);
    await registerUser(app, { username: 'owner', password });
    aliceId = (await registerUser(app, { username: 'alice', password })).id;
    bobId = (await registerUser(app, { username: 'bob', password })).id;
    await registerUser(app, { username: 'stranger', password });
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

    const stored = await db.e2eeDevice.findUniqueOrThrow({
      where: { id: deviceB.id },
    });
    expect(stored.status).toBe('WAITING');
    expect(stored.consent).not.toBeNull();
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

    await db.user.delete({ where: { id: aliceId } });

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
});
