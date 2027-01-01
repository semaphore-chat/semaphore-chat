import { randomBytes, randomUUID } from 'crypto';
import * as request from 'supertest';
import { Prisma } from '@prisma/client';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { E2eeKeysService } from '@/e2ee/e2ee-keys.service';
import { WebsocketService } from '@/websocket/websocket.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  LoginResult,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { lockHarness } from './helpers/lock-harness';
import {
  b64,
  createDevice,
  createHeader,
  createNote,
  createRecord,
  createSeal,
  entryHash,
  TestListBuilder,
  type TestDevice,
  type TestHeader,
  type TestList,
} from './helpers/e2ee-list';

const password = 'Password123!';

interface KeyPayload {
  dm: string;
  device: string;
  header: string;
  seals: Array<{ user: string; device: string; sealed: string }>;
}

describe('Encrypted DMs: sending keys, seals and handover notes (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let owner: LoginResult;
  let alice: LoginResult;
  let bob: LoginResult;
  let stranger: LoginResult;
  let aliceId: string;
  let bobId: string;
  let strangerId: string;

  const environment = { ...process.env };
  const { hold, waitBlocked } = lockHarness(() => db);

  const http = () => request(app.getHttpServer());
  const bearer = (who: LoginResult) => `Bearer ${who.accessToken}`;
  const as = (who: LoginResult) => ({
    get: (url: string) => http().get(url).set('Authorization', bearer(who)),
    post: (url: string, body: object = {}) =>
      http().post(url).set('Authorization', bearer(who)).send(body),
    put: (url: string, body: object = {}) =>
      http().put(url).set('Authorization', bearer(who)).send(body),
    delete: (url: string) =>
      http().delete(url).set('Authorization', bearer(who)),
  });

  const claimsOf = (who: LoginResult) =>
    JSON.parse(
      Buffer.from(who.accessToken.split('.')[1], 'base64url').toString('utf8'),
    ) as { sub: string; sid: string };
  const sessionIdOf = (who: LoginResult) => claimsOf(who).sid;
  const now = () => Math.floor(Date.now() / 1000);

  const enableEncryptedDms = async () => {
    await http()
      .patch('/api/instance/settings')
      .set('Authorization', bearer(owner))
      .send({ encryptedDms: true })
      .expect(200);
  };

  const registerDevice = (
    who: LoginResult,
    device: TestDevice,
    extra: { consent?: string } = {},
  ) => {
    const { sub, sid } = claimsOf(who);
    return as(who).post('/api/e2ee/devices', {
      signKey: device.signKeyB64,
      sealKey: device.sealKeyB64,
      proof: b64(device.proofFor(sub, sid, 1)),
      ...extra,
    });
  };

  const postList = (who: LoginResult, list: { bytes: Uint8Array }) =>
    as(who).post('/api/e2ee/lists', { entries: b64(list.bytes) });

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

  const createDm = async (
    who: LoginResult,
    userIds: string[],
    isGroup = false,
  ): Promise<string> => {
    const res = await as(who)
      .post('/api/direct-messages', { userIds, isGroup })
      .expect(201);
    return (res.body as { id: string }).id;
  };

  async function addDevice(
    who: LoginResult,
    username: string,
    ownerId: string,
    generation: number,
    builder: TestListBuilder,
    signer: TestDevice,
    subject: TestDevice,
    role: 1 | 2 = 1,
  ): Promise<LoginResult | null> {
    let session: LoginResult | null = null;
    if (role === 1) {
      session = await loginUser(app, username, password);
      const consent = subject.consentFor(
        ownerId,
        builder.build().identity,
        role,
      );
      await registerDevice(session, subject, {
        consent: b64(consent),
      }).expect(200);
    }
    builder.add(signer, subject, role);
    const entry = builder.entries[builder.entries.length - 1];
    await postEntries(who, ownerId, generation, builder.entries.length, [
      entry,
    ]).expect(200);
    return session;
  }

  async function removeDevice(
    who: LoginResult,
    ownerId: string,
    generation: number,
    builder: TestListBuilder,
    signer: TestDevice,
    subject: TestDevice,
  ): Promise<void> {
    builder.remove(signer, subject);
    const entry = builder.entries[builder.entries.length - 1];
    await postEntries(who, ownerId, generation, builder.entries.length, [
      entry,
    ]).expect(200);
  }

  async function addRecord(
    dmId: string,
    writer: TestDevice,
    userId: string,
    kind: 1 | 2,
    members: string[] = [],
  ): Promise<{ number: number; hash: Uint8Array; bytes: Uint8Array }> {
    const newest = await db.dmEncryptionChange.findFirst({
      where: { directMessageGroupId: dmId },
      orderBy: { number: 'desc' },
    });
    const number = newest ? Number(newest.number) + 1 : 1;
    const previousHash = newest
      ? Uint8Array.from(newest.hash)
      : new Uint8Array(32);
    const record = createRecord(writer, {
      dm: dmId,
      user: userId,
      number,
      previousHash,
      kind,
      members,
    });
    await db.dmEncryptionChange.create({
      data: {
        directMessageGroupId: dmId,
        number: BigInt(number),
        kind,
        userId,
        encrypted: kind === 1,
        bytes: Uint8Array.from(record.bytes),
        hash: Uint8Array.from(record.hash),
      },
    });
    return { number, hash: record.hash, bytes: record.bytes };
  }

  interface Pair {
    dmId: string;
    generation: number;
    a1: TestDevice;
    b1: TestDevice;
    aliceBuilder: TestListBuilder;
    bobBuilder: TestListBuilder;
    record: { number: number; hash: Uint8Array };
  }

  async function setupPair(): Promise<Pair> {
    await enableEncryptedDms();
    const dmId = await createDm(alice, [bobId]);
    const generation = now();
    const a1 = createDevice();
    const b1 = createDevice();
    const aliceBuilder = new TestListBuilder(aliceId, generation).first(a1);
    const bobBuilder = new TestListBuilder(bobId, generation).first(b1);
    await registerDevice(alice, a1).expect(200);
    await registerDevice(bob, b1).expect(200);
    await postList(alice, aliceBuilder.build()).expect(200);
    await postList(bob, bobBuilder.build()).expect(200);
    const record = await addRecord(dmId, a1, aliceId, 1, [aliceId, bobId]);
    return { dmId, generation, a1, b1, aliceBuilder, bobBuilder, record };
  }

  function baseSeals(
    aliceBuilder: TestListBuilder,
    bobBuilder: TestListBuilder,
  ): Array<{ user: string; device: string; sealed: string }> {
    return [
      ...[...aliceBuilder.active.values()].map((entry) => ({
        user: aliceId,
        device: entry.device.id,
        sealed: b64(createSeal()),
      })),
      ...[...bobBuilder.active.values()].map((entry) => ({
        user: bobId,
        device: entry.device.id,
        sealed: b64(createSeal()),
      })),
    ];
  }

  function builtHeader(
    pair: Pair,
    writer: TestDevice,
    writerUser: string,
    aliceList: TestList,
    bobList: TestList,
    record: { number: number; hash: Uint8Array } = pair.record,
  ) {
    return createHeader(writer, {
      dm: pair.dmId,
      user: writerUser,
      record: { number: record.number, hash: record.hash },
      members: [
        { user: aliceId, head: aliceList.head },
        { user: bobId, head: bobList.head },
      ],
    });
  }

  function keyPayload(
    pair: Pair,
    writer: TestDevice,
    writerUser: string,
    aliceBuilder: TestListBuilder,
    bobBuilder: TestListBuilder,
    record: { number: number; hash: Uint8Array } = pair.record,
  ): { body: KeyPayload; header: TestHeader } {
    const aliceList = aliceBuilder.build();
    const bobList = bobBuilder.build();
    const header = builtHeader(
      pair,
      writer,
      writerUser,
      aliceList,
      bobList,
      record,
    );
    return {
      body: {
        dm: pair.dmId,
        device: writer.id,
        header: b64(header.bytes),
        seals: baseSeals(aliceBuilder, bobBuilder),
      },
      header,
    };
  }

  const postKey = (who: LoginResult, body: object) =>
    as(who).post('/api/e2ee/keys', body);

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
  });

  afterAll(async () => {
    process.env = environment;
    await app.close();
  });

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

  it('stores a key, answers the same upload the same way, and refuses a different one', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const first = await postKey(alice, payload.body).expect(200);
    expect(first.body).toEqual({
      ref: b64(payload.header.keyRef),
      header: payload.body.header,
    });
    const second = await postKey(alice, payload.body).expect(200);
    expect(second.body).toEqual(first.body);
    expect(await db.e2eeSendingKey.count()).toBe(1);
    expect(await db.e2eeSealedKey.count()).toBe(2);

    const different = {
      ...payload.body,
      seals: payload.body.seals.map((seal, index) => ({
        ...seal,
        sealed: index === 0 ? b64(createSeal()) : seal.sealed,
      })),
    };
    const conflict = await postKey(alice, different);
    expect(conflict.status).toBe(409);
    expect(conflict.body).toMatchObject({ errorCode: ErrorCode.CONFLICT });
    expect(await db.e2eeSendingKey.count()).toBe(1);
  });

  it('refuses a missing, extra, repeated or waiting-device seal', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const waiting = createDevice();
    const waitingSession = await loginUser(app, 'alice', password);
    await registerDevice(waitingSession, waiting, {
      consent: b64(
        waiting.consentFor(aliceId, pair.aliceBuilder.build().identity),
      ),
    }).expect(200);

    const missing = await postKey(alice, {
      ...payload.body,
      seals: payload.body.seals.slice(0, 1),
    });
    expect(missing.status).toBe(400);

    const extra = await postKey(alice, {
      ...payload.body,
      seals: [
        ...payload.body.seals,
        { user: aliceId, device: createDevice().id, sealed: b64(createSeal()) },
      ],
    });
    expect(extra.status).toBe(400);

    const waitingSeal = await postKey(alice, {
      ...payload.body,
      seals: [
        ...payload.body.seals,
        { user: aliceId, device: waiting.id, sealed: b64(createSeal()) },
      ],
    });
    expect(waitingSeal.status).toBe(400);

    const twice = await postKey(alice, {
      ...payload.body,
      seals: [...payload.body.seals, payload.body.seals[0]],
    });
    expect(twice.status).toBe(400);
    expect(await db.e2eeSendingKey.count()).toBe(0);

    await postKey(alice, payload.body).expect(200);
    expect(await db.e2eeSendingKey.count()).toBe(1);
    expect(await db.e2eeSealedKey.count()).toBe(2);
  });

  it('requires one seal for each recovery key too and returns all own seals', async () => {
    const pair = await setupPair();
    const recovery = createDevice();
    await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      recovery,
      2,
    );
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    expect(payload.body.seals).toHaveLength(3);
    await postKey(alice, payload.body).expect(200);
    const ref = b64(payload.header.keyRef);
    const seen = await as(alice).get(`/api/e2ee/keys?refs=${ref}`).expect(200);
    const rows = seen.body as Array<{
      seals: Array<{ device: string }>;
    }>;
    expect(rows[0].seals.map((seal) => seal.device).sort()).toEqual(
      [pair.a1.id, recovery.id].sort(),
    );

    const withoutRecovery = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const missing = await postKey(alice, {
      ...withoutRecovery.body,
      seals: withoutRecovery.body.seals.filter(
        (seal) => !(seal.user === aliceId && seal.device === recovery.id),
      ),
    });
    expect(missing.status).toBe(400);
  });

  it('answers E2EE_KEY_STALE when either head or the record moved', async () => {
    const pair = await setupPair();
    const oldPayload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );

    const a2 = createDevice();
    await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    const movedHead = await postKey(alice, oldPayload.body);
    expect(movedHead.status).toBe(409);
    const movedBody = movedHead.body as {
      errorCode: string;
      recordNumber: number;
      heads: Array<{ userId: string; head: string }>;
    };
    expect(movedBody).toMatchObject({
      errorCode: ErrorCode.E2EE_KEY_STALE,
      recordNumber: pair.record.number,
    });
    const heads = movedBody.heads;
    expect(heads.map((head) => head.userId).sort()).toEqual(
      [aliceId, bobId].sort(),
    );
    expect(heads.find((head) => head.userId === aliceId)?.head).toBe(
      b64(pair.aliceBuilder.build().head),
    );
    expect(await db.e2eeSendingKey.count()).toBe(0);

    // The writer's own head is current, but the other person's moved
    const bobExtra = createDevice();
    await addDevice(
      bob,
      'bob',
      bobId,
      pair.generation,
      pair.bobBuilder,
      pair.b1,
      bobExtra,
    );
    const current = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const record2 = await addRecord(pair.dmId, pair.a1, aliceId, 2);
    const movedRecord = await postKey(alice, current.body);
    expect(movedRecord.status).toBe(409);
    expect(movedRecord.body).toMatchObject({
      errorCode: ErrorCode.E2EE_KEY_STALE,
      recordNumber: record2.number,
    });
    expect(await db.e2eeSendingKey.count()).toBe(0);

    const fresh = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
      record2,
    );
    await postKey(alice, fresh.body).expect(200);
  });

  it('a key upload waits while an entry is added and never stores old heads', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const locked = hold(
      (tx) =>
        tx.$queryRaw`SELECT "id" FROM "DirectMessageGroup" WHERE "id" = ${pair.dmId} FOR UPDATE`,
    );
    await locked.locked;
    const upload = (async () => postKey(alice, payload.body))();
    try {
      await waitBlocked(1);
      const a2 = createDevice();
      await addDevice(
        alice,
        'alice',
        aliceId,
        pair.generation,
        pair.aliceBuilder,
        pair.a1,
        a2,
      );
    } finally {
      await locked.release();
    }
    const res = await upload;
    expect(res.status).toBe(409);
    expect(res.body).toMatchObject({
      errorCode: ErrorCode.E2EE_KEY_STALE,
      recordNumber: pair.record.number,
    });
    expect(await db.e2eeSendingKey.count()).toBe(0);
  });

  it('refuses a stranger, a group DM, a session on another device and a recovery writer', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const strangerCall = await postKey(stranger, payload.body);
    expect(strangerCall.status).toBe(404);

    const groupId = await createDm(alice, [bobId, strangerId], true);
    const groupHeader = createHeader(pair.a1, {
      dm: groupId,
      user: aliceId,
      record: pair.record,
      members: [
        { user: aliceId, head: pair.aliceBuilder.build().head },
        { user: bobId, head: pair.bobBuilder.build().head },
      ],
    });
    const groupCall = await postKey(alice, {
      ...payload.body,
      dm: groupId,
      header: b64(groupHeader.bytes),
    });
    expect(groupCall.status).toBe(400);

    const a2 = createDevice();
    const session2 = await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    const payloadA2 = keyPayload(
      pair,
      a2,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    // The session of alice stands on device a1, not a2
    const wrongSession = await postKey(alice, payloadA2.body);
    expect(wrongSession.status).toBe(400);
    const payloadA1 = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const wrongSessionOther = await postKey(session2!, payloadA1.body);
    expect(wrongSessionOther.status).toBe(400);

    const recovery = createDevice();
    await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      recovery,
      2,
    );
    await db.e2eeDevice.update({
      where: { userId_id: { userId: aliceId, id: recovery.id } },
      data: { sessionId: sessionIdOf(alice) },
    });
    const recoveryPayload = keyPayload(
      pair,
      recovery,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const recoveryCall = await postKey(alice, recoveryPayload.body);
    expect(recoveryCall.status).toBe(400);
    expect(await db.e2eeSendingKey.count()).toBe(0);
  });

  it('answers E2EE_OFF to someone without a list while off, and keeps routes for a list owner', async () => {
    const pair = await setupPair();
    const ref = b64(new Uint8Array(32).fill(1));
    await http()
      .patch('/api/instance/settings')
      .set('Authorization', bearer(owner))
      .send({ encryptedDms: false })
      .expect(200);

    for (const call of [
      as(stranger).get(`/api/e2ee/keys?refs=${ref}`),
      as(stranger).get(`/api/e2ee/keys/missing?device=${pair.a1.id}`),
      as(stranger).post('/api/e2ee/keys', {}),
      as(stranger).post('/api/e2ee/keys/seals', {}),
      as(stranger).delete(`/api/e2ee/keys/seals/${ref}`),
      as(stranger).put(`/api/e2ee/handover/${pair.a1.id}`, { note: 'AA' }),
      as(stranger).get(`/api/e2ee/handover/${pair.a1.id}`),
    ]) {
      const res = await call;
      expect(res.status).toBe(403);
      expect(res.body).toMatchObject({ errorCode: ErrorCode.E2EE_OFF });
    }

    const keys = await as(alice).get(`/api/e2ee/keys?refs=${ref}`).expect(200);
    expect(keys.body).toEqual([]);
  });

  it('enforces every request size and format limit', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const ref = b64(payload.header.keyRef);
    const tooLongHeader = payload.body.header + 'A';
    expect(
      (await postKey(alice, { ...payload.body, header: tooLongHeader })).status,
    ).toBe(400);
    expect(
      (
        await postKey(alice, {
          ...payload.body,
          seals: [
            {
              ...payload.body.seals[0],
              sealed: b64(new Uint8Array(80)),
            },
          ],
        })
      ).status,
    ).toBe(400);
    expect(
      (
        await postKey(alice, {
          ...payload.body,
          seals: Array.from({ length: 23 }, () => ({
            user: aliceId,
            device: randomUUID(),
            sealed: b64(createSeal()),
          })),
        })
      ).status,
    ).toBe(400);

    expect((await as(alice).get('/api/e2ee/keys')).status).toBe(400);
    expect(
      (
        await as(alice).get(
          `/api/e2ee/keys?refs=${Array.from({ length: 101 }, () => ref).join(',')}`,
        )
      ).status,
    ).toBe(400);
    expect((await as(alice).get('/api/e2ee/keys?refs=short')).status).toBe(400);
    expect(
      (
        await as(alice).get(
          `/api/e2ee/keys/missing?device=${pair.a1.id}&limit=301`,
        )
      ).status,
    ).toBe(400);
    expect(
      (
        await as(alice).get(
          `/api/e2ee/keys/missing?device=${pair.a1.id}&limit=0`,
        )
      ).status,
    ).toBe(400);
    expect(
      (
        await as(alice).get(
          `/api/e2ee/keys/missing?device=${pair.a1.id}&before=short`,
        )
      ).status,
    ).toBe(400);

    expect(
      (
        await as(alice).post('/api/e2ee/keys/seals', {
          device: pair.a1.id,
          seals: [],
        })
      ).status,
    ).toBe(400);
    expect(
      (
        await as(alice).post('/api/e2ee/keys/seals', {
          device: pair.a1.id,
          seals: Array.from({ length: 301 }, () => ({
            keyRef: ref,
            sealed: b64(createSeal()),
          })),
        })
      ).status,
    ).toBe(400);
    expect(
      (
        await as(alice).post('/api/e2ee/keys/seals', {
          device: pair.a1.id,
          seals: [{ keyRef: ref, sealed: b64(new Uint8Array(82)) }],
        })
      ).status,
    ).toBe(400);
    expect(
      (
        await as(alice).post('/api/e2ee/keys/seals', {
          device: pair.a1.id,
          seals: [{ keyRef: ref, sealed: b64(createSeal()) }],
        })
      ).body,
    ).toEqual([{ ref, status: 'unknown' }]);

    expect(
      (
        await as(alice).put(`/api/e2ee/handover/${pair.a1.id}`, {
          note: 'A'.repeat(80260),
        })
      ).status,
    ).toBe(400);
    expect(
      (await as(alice).get(`/api/e2ee/handover/${pair.a1.id}`)).status,
    ).toBe(404);
    expect((await as(alice).get('/api/e2ee/handover/not-a-uuid')).status).toBe(
      400,
    );
    expect(
      (await as(alice).delete('/api/e2ee/keys/seals/not-a-ref')).status,
    ).toBe(400);
  });

  it('reads headers with only the caller own seals and leaves out forbidden refs', async () => {
    const pair = await setupPair();
    const alicePayload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const bobPayload = keyPayload(
      pair,
      pair.b1,
      bobId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    await postKey(alice, alicePayload.body).expect(200);
    await postKey(bob, bobPayload.body).expect(200);
    const aliceRef = b64(alicePayload.header.keyRef);
    const bobRef = b64(bobPayload.header.keyRef);
    const unknownRef = b64(randomBytes(32));

    const seen = await as(alice)
      .get(`/api/e2ee/keys?refs=${unknownRef},${bobRef},${aliceRef}`)
      .expect(200);
    const rows = seen.body as Array<{
      ref: string;
      header: string;
      seals: Array<{ device: string; sealed: string }>;
    }>;
    expect(rows.map((row) => row.ref)).toEqual([bobRef, aliceRef]);
    expect(rows[0].header).toBe(bobPayload.body.header);
    expect(rows[0].seals).toHaveLength(1);
    expect(rows[0].seals[0].device).toBe(pair.a1.id);
    expect(rows[1].header).toBe(alicePayload.body.header);
    expect(rows[1].seals).toHaveLength(1);
    expect(rows[1].seals[0].device).toBe(pair.a1.id);
    const aliceStored = await db.e2eeSealedKey.findMany({
      where: {
        userId: aliceId,
        keyRef: Uint8Array.from(alicePayload.header.keyRef),
      },
      select: { sealed: true },
    });
    expect(rows[1].seals[0].sealed).toBe(
      e2ee.bytesToBase64Url(Uint8Array.from(aliceStored[0].sealed)),
    );

    const bobSeen = await as(bob)
      .get(`/api/e2ee/keys?refs=${aliceRef}`)
      .expect(200);
    const bobRows = bobSeen.body as Array<{
      seals: Array<{ device: string }>;
    }>;
    expect(bobRows).toHaveLength(1);
    expect(bobRows[0].seals).toHaveLength(1);
    expect(bobRows[0].seals[0].device).toBe(pair.b1.id);

    const strangerSeen = await as(stranger)
      .get(`/api/e2ee/keys?refs=${aliceRef},${bobRef}`)
      .expect(200);
    expect(strangerSeen.body).toEqual([]);
  });

  it('lists missing seals newest first, pages with before, and requires an active device', async () => {
    const pair = await setupPair();
    const keyRefs: string[] = [];
    const storedCreated: Date[] = [
      new Date('2026-01-01T00:00:01.000Z'),
      new Date('2026-01-01T00:00:02.000Z'),
      new Date('2026-01-01T00:00:03.000Z'),
    ];
    for (let i = 0; i < 3; i++) {
      const payload = keyPayload(
        pair,
        pair.a1,
        aliceId,
        pair.aliceBuilder,
        pair.bobBuilder,
      );
      await postKey(alice, payload.body).expect(200);
      const ref = b64(payload.header.keyRef);
      keyRefs.push(ref);
      await db.e2eeSendingKey.update({
        where: { keyRef: Uint8Array.from(payload.header.keyRef) },
        data: { createdAt: storedCreated[i] },
      });
    }
    const a2 = createDevice();
    await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    const activeA2 = pair.aliceBuilder.build();
    expect(activeA2.number).toBe(2);

    const page = await as(alice)
      .get(`/api/e2ee/keys/missing?device=${a2.id}&limit=2`)
      .expect(200);
    const pageRows = page.body as Array<{ ref: string; header: string }>;
    expect(pageRows.map((row) => row.ref)).toEqual([keyRefs[2], keyRefs[1]]);

    const second = await as(alice)
      .get(
        `/api/e2ee/keys/missing?device=${a2.id}&limit=2&before=${keyRefs[1]}`,
      )
      .expect(200);
    const secondRows = second.body as Array<{ ref: string }>;
    expect(secondRows.map((row) => row.ref)).toEqual([keyRefs[0]]);

    const third = await as(alice)
      .get(
        `/api/e2ee/keys/missing?device=${a2.id}&limit=2&before=${keyRefs[0]}`,
      )
      .expect(200);
    expect(third.body).toEqual([]);

    await as(alice)
      .post('/api/e2ee/keys/seals', {
        device: a2.id,
        seals: [{ keyRef: keyRefs[2], sealed: b64(createSeal()) }],
      })
      .expect(200);
    const afterSeal = await as(alice)
      .get(`/api/e2ee/keys/missing?device=${a2.id}`)
      .expect(200);
    expect(
      (afterSeal.body as Array<{ ref: string }>).map((row) => row.ref),
    ).toEqual([keyRefs[1], keyRefs[0]]);

    expect(
      (
        await as(alice).get(
          `/api/e2ee/keys/missing?device=${createDevice().id}`,
        )
      ).status,
    ).toBe(400);
    expect(
      (
        await as(alice).get(
          `/api/e2ee/keys/missing?device=${a2.id}&before=${b64(randomBytes(32))}`,
        )
      ).status,
    ).toBe(400);
  });

  it('posts seals for another own device and never overwrites one', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    await postKey(alice, payload.body).expect(200);
    const ref = b64(payload.header.keyRef);

    const a2 = createDevice();
    const session2 = await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    const firstSeal = createSeal();
    const stored = await as(alice)
      .post('/api/e2ee/keys/seals', {
        device: a2.id,
        seals: [{ keyRef: ref, sealed: b64(firstSeal) }],
      })
      .expect(200);
    expect(stored.body).toEqual([{ ref, status: 'stored' }]);

    const otherSeal = createSeal();
    const present = await as(alice)
      .post('/api/e2ee/keys/seals', {
        device: a2.id,
        seals: [{ keyRef: ref, sealed: b64(otherSeal) }],
      })
      .expect(200);
    expect(present.body).toEqual([{ ref, status: 'present' }]);
    const row = await db.e2eeSealedKey.findUniqueOrThrow({
      where: {
        keyRef_userId_deviceId: {
          keyRef: Uint8Array.from(payload.header.keyRef),
          userId: aliceId,
          deviceId: a2.id,
        },
      },
    });
    expect(e2ee.bytesToBase64Url(Uint8Array.from(row.sealed))).toBe(
      b64(firstSeal),
    );

    const waiting = createDevice();
    await registerDevice(session2!, waiting, {
      consent: b64(
        waiting.consentFor(aliceId, pair.aliceBuilder.build().identity),
      ),
    }).expect(200);
    const byWaiting = await as(session2!).post('/api/e2ee/keys/seals', {
      device: a2.id,
      seals: [{ keyRef: ref, sealed: b64(createSeal()) }],
    });
    expect(byWaiting.status).toBe(400);
    const toWaiting = await as(alice).post('/api/e2ee/keys/seals', {
      device: waiting.id,
      seals: [{ keyRef: ref, sealed: b64(createSeal()) }],
    });
    expect(toWaiting.status).toBe(400);

    const dm2 = await createDm(alice, [strangerId]);
    const foreignRef = randomBytes(32);
    await db.e2eeSendingKey.create({
      data: {
        keyRef: foreignRef,
        directMessageGroupId: dm2,
        userId: aliceId,
        deviceId: pair.a1.id,
        header: new Uint8Array([1]),
        recordNumber: 1n,
      },
    });
    const unknownRef = randomBytes(32);
    const unknown = await as(bob)
      .post('/api/e2ee/keys/seals', {
        device: pair.b1.id,
        seals: [
          { keyRef: b64(foreignRef), sealed: b64(createSeal()) },
          { keyRef: b64(unknownRef), sealed: b64(createSeal()) },
        ],
      })
      .expect(200);
    expect(unknown.body).toEqual([
      { ref: b64(foreignRef), status: 'unknown' },
      { ref: b64(unknownRef), status: 'unknown' },
    ]);
  });

  it('takes seals for a recovery key and lists what it lacks', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    await postKey(alice, payload.body).expect(200);
    const ref = b64(payload.header.keyRef);

    const recovery = createDevice();
    await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      recovery,
      2,
    );
    const missing = () =>
      as(alice)
        .get(`/api/e2ee/keys/missing?device=${recovery.id}`)
        .expect(200);
    expect(
      ((await missing()).body as Array<{ ref: string }>).map((row) => row.ref),
    ).toEqual([ref]);

    const stored = await as(alice)
      .post('/api/e2ee/keys/seals', {
        device: recovery.id,
        seals: [{ keyRef: ref, sealed: b64(createSeal()) }],
      })
      .expect(200);
    expect(stored.body).toEqual([{ ref, status: 'stored' }]);
    expect((await missing()).body).toEqual([]);
  });

  it('deletes only the seal of the current session device', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    await postKey(alice, payload.body).expect(200);
    const ref = b64(payload.header.keyRef);

    const a2 = createDevice();
    const session2 = await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    await as(alice)
      .post('/api/e2ee/keys/seals', {
        device: a2.id,
        seals: [{ keyRef: ref, sealed: b64(createSeal()) }],
      })
      .expect(200);

    const refused = await as(alice).delete(
      `/api/e2ee/keys/seals/${ref}?device=${a2.id}`,
    );
    expect(refused.status).toBe(403);
    expect(
      await db.e2eeSealedKey.count({
        where: {
          keyRef: Uint8Array.from(payload.header.keyRef),
          userId: aliceId,
        },
      }),
    ).toBe(2);

    await as(alice).delete(`/api/e2ee/keys/seals/${ref}`).expect(204);
    const left = await db.e2eeSealedKey.findMany({
      where: {
        keyRef: Uint8Array.from(payload.header.keyRef),
        userId: aliceId,
      },
      select: { deviceId: true },
    });
    expect(left.map((row) => row.deviceId)).toEqual([a2.id]);
    expect(
      await db.e2eeSealedKey.count({
        where: {
          keyRef: Uint8Array.from(payload.header.keyRef),
          userId: bobId,
        },
      }),
    ).toBe(1);

    await as(session2!).delete(`/api/e2ee/keys/seals/${ref}`).expect(204);
    expect(
      await db.e2eeSealedKey.count({
        where: {
          keyRef: Uint8Array.from(payload.header.keyRef),
          userId: aliceId,
        },
      }),
    ).toBe(0);
    expect(
      await db.e2eeSealedKey.count({
        where: {
          keyRef: Uint8Array.from(payload.header.keyRef),
          userId: bobId,
        },
      }),
    ).toBe(1);
  });

  it('stores a handover note once, refuses another one, and reads it only on the session device', async () => {
    const pair = await setupPair();
    const a2 = createDevice();
    const session2 = await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    const addEntry = entryHash(pair.aliceBuilder.entries[1]);
    const note = createNote(pair.a1, {
      user: aliceId,
      receiverDeviceId: a2.id,
      entry: addEntry,
    });

    const sent = jest.spyOn(app.get(WebsocketService), 'sendToRoom');
    const stored = await as(alice)
      .put(`/api/e2ee/handover/${a2.id}`, { note: b64(note) })
      .expect(200);
    const announced = sent.mock.calls.map((call) => [...call]);
    // A repeat answers the same when nothing can be sent
    sent.mockImplementationOnce(() => {
      throw new Error('no sockets');
    });
    expect(announced).toContainEqual([
      `user:${aliceId}`,
      'e2eeDeviceAdded',
      { deviceId: a2.id },
    ]);
    const storedBody = stored.body as {
      deviceId: string;
      note: string;
      createdAt: string;
    };
    expect(storedBody.deviceId).toBe(a2.id);
    expect(storedBody.note).toBe(b64(note));
    const again = await as(alice)
      .put(`/api/e2ee/handover/${a2.id}`, { note: b64(note) })
      .expect(200);
    expect(again.body).toEqual(stored.body);
    sent.mockRestore();

    const otherNote = createNote(pair.a1, {
      user: aliceId,
      receiverDeviceId: a2.id,
      entry: addEntry,
      ciphertext: new Uint8Array(randomBytes(40)),
    });
    const conflict = await as(alice).put(`/api/e2ee/handover/${a2.id}`, {
      note: b64(otherNote),
    });
    expect(conflict.status).toBe(409);

    const read = await as(session2!)
      .get(`/api/e2ee/handover/${a2.id}`)
      .expect(200);
    expect(read.body).toEqual(stored.body);
    const wrongSession = await as(alice).get(`/api/e2ee/handover/${a2.id}`);
    expect(wrongSession.status).toBe(403);
    const bobRead = await as(bob).get(`/api/e2ee/handover/${a2.id}`);
    expect(bobRead.status).toBe(403);

    const missing = await as(session2!).get(
      `/api/e2ee/handover/${randomUUID()}`,
    );
    expect(missing.status).toBe(403);
  });

  it('refuses a handover note from the wrong signer or for the wrong receiver', async () => {
    const pair = await setupPair();
    const a2 = createDevice();
    const session2 = await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    const a3 = createDevice();
    const session3 = await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a3,
    );
    const addA2Entry = entryHash(pair.aliceBuilder.entries[1]);
    const goodNote = createNote(pair.a1, {
      user: aliceId,
      receiverDeviceId: a2.id,
      entry: addA2Entry,
    });

    // Another active device tries to hand over the note signed by a1
    const wrongSession = await as(session3!).put(
      `/api/e2ee/handover/${a2.id}`,
      { note: b64(goodNote) },
    );
    expect(wrongSession.status).toBe(400);

    // Signed by a2 instead of the device that added it
    const wrongSigner = createNote(a2, {
      user: aliceId,
      receiverDeviceId: a2.id,
      entry: addA2Entry,
    });
    const byWrongSigner = await as(alice).put(`/api/e2ee/handover/${a2.id}`, {
      note: b64(wrongSigner),
    });
    expect(byWrongSigner.status).toBe(400);

    // For another receiving device
    const wrongReceiver = createNote(pair.a1, {
      user: aliceId,
      receiverDeviceId: pair.b1.id,
      entry: addA2Entry,
    });
    const byWrongReceiver = await as(alice).put(`/api/e2ee/handover/${a2.id}`, {
      note: b64(wrongReceiver),
    });
    expect(byWrongReceiver.status).toBe(400);

    // No add entry for this device
    const unlisted = createDevice();
    const noteForUnlisted = createNote(pair.a1, {
      user: aliceId,
      receiverDeviceId: unlisted.id,
      entry: addA2Entry,
    });
    const noEntry = await as(alice).put(`/api/e2ee/handover/${unlisted.id}`, {
      note: b64(noteForUnlisted),
    });
    expect(noEntry.status).toBe(400);
    expect(await db.e2eeHandover.count()).toBe(0);

    await as(alice)
      .put(`/api/e2ee/handover/${a2.id}`, { note: b64(goodNote) })
      .expect(200);
    expect(await db.e2eeHandover.count()).toBe(1);
    expect(session2).not.toBeNull();
  });

  for (const side of ['alice', 'bob'] as const) {
    it(`keeps the header and the other person's seals when the ${side} account is deleted`, async () => {
      const pair = await setupPair();
      const payload = keyPayload(
        pair,
        pair.a1,
        aliceId,
        pair.aliceBuilder,
        pair.bobBuilder,
      );
      await postKey(alice, payload.body).expect(200);
      const ref = b64(payload.header.keyRef);

      const deletedId = side === 'alice' ? aliceId : bobId;
      const survivor = side === 'alice' ? bob : alice;
      const survivorId = side === 'alice' ? bobId : aliceId;

      await http()
        .delete(`/api/users/admin/${deletedId}`)
        .set('Authorization', bearer(owner))
        .expect(200);

      expect(await db.e2eeSendingKey.count()).toBe(1);
      expect(
        await db.e2eeSealedKey.count({ where: { userId: deletedId } }),
      ).toBe(0);
      expect(
        await db.e2eeSealedKey.count({ where: { userId: survivorId } }),
      ).toBe(1);

      const seen = await as(survivor)
        .get(`/api/e2ee/keys?refs=${ref}`)
        .expect(200);
      const rows = seen.body as Array<{
        ref: string;
        header: string;
        seals: Array<{ device: string }>;
      }>;
      expect(rows).toHaveLength(1);
      expect(rows[0].header).toBe(payload.body.header);
      expect(rows[0].seals).toHaveLength(1);
    });
  }

  it('the daily job deletes seals of removed devices but keeps keys and other seals', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    await postKey(alice, payload.body).expect(200);
    const keyRef = Uint8Array.from(payload.header.keyRef);

    const a2 = createDevice();
    await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    await db.e2eeHandover.createMany({
      data: [
        { userId: aliceId, deviceId: a2.id, note: new Uint8Array([1]) },
        { userId: aliceId, deviceId: pair.a1.id, note: new Uint8Array([2]) },
      ],
    });
    const a2Seal = createSeal();
    await db.e2eeSealedKey.create({
      data: {
        keyRef,
        userId: aliceId,
        deviceId: a2.id,
        sealed: Uint8Array.from(a2Seal),
      },
    });

    const oldRemoved = createDevice();
    const oldBuilder = new TestListBuilder(aliceId, pair.generation - 2);
    const oldFirst = createDevice();
    oldBuilder
      .first(oldFirst)
      .add(oldFirst, oldRemoved)
      .remove(oldFirst, oldRemoved);
    const oldWithRemoval = oldBuilder.build();
    await db.e2eeDeviceList.create({
      data: {
        userId: aliceId,
        generation: BigInt(oldWithRemoval.generation),
        entries: Uint8Array.from(oldWithRemoval.bytes),
        number: BigInt(oldWithRemoval.number),
        head: Uint8Array.from(oldWithRemoval.head),
        identity: Uint8Array.from(oldWithRemoval.identity),
      },
    });
    await db.e2eeSealedKey.create({
      data: {
        keyRef,
        userId: aliceId,
        deviceId: oldRemoved.id,
        sealed: Uint8Array.from(createSeal()),
      },
    });
    const oldWaiting = await db.e2eeDevice.create({
      data: {
        id: randomUUID(),
        userId: aliceId,
        role: 1,
        signKey: randomBytes(32),
        sealKey: randomBytes(32),
        status: 'WAITING',
        sessionId: randomUUID(),
        lastUsedAt: new Date(Date.now() - 2 * 24 * 60 * 60 * 1000),
      },
    });
    const newWaiting = await db.e2eeDevice.create({
      data: {
        id: randomUUID(),
        userId: aliceId,
        role: 1,
        signKey: randomBytes(32),
        sealKey: randomBytes(32),
        status: 'WAITING',
        sessionId: randomUUID(),
        lastUsedAt: new Date(),
      },
    });
    const liveWaiting = await db.e2eeDevice.create({
      data: {
        id: randomUUID(),
        userId: aliceId,
        role: 1,
        signKey: randomBytes(32),
        sealKey: randomBytes(32),
        status: 'WAITING',
        sessionId: sessionIdOf(alice),
        lastUsedAt: new Date(Date.now() - 2 * 24 * 60 * 60 * 1000),
      },
    });

    await removeDevice(
      alice,
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    expect(
      await db.e2eeSealedKey.count({
        where: { userId: aliceId, deviceId: a2.id },
      }),
    ).toBe(1);
    // The note went with the list change; the seal waits for the job
    expect(
      await db.e2eeHandover.count({
        where: { userId: aliceId, deviceId: a2.id },
      }),
    ).toBe(0);

    await app.get(E2eeKeysService).cleanupE2ee();

    expect(
      await db.e2eeSealedKey.count({
        where: { userId: aliceId, deviceId: a2.id },
      }),
    ).toBe(0);
    expect(
      await db.e2eeSealedKey.count({
        where: { userId: aliceId, deviceId: pair.a1.id },
      }),
    ).toBe(1);
    expect(
      await db.e2eeHandover.count({
        where: { userId: aliceId, deviceId: pair.a1.id },
      }),
    ).toBe(1);
    expect(
      await db.e2eeSealedKey.count({
        where: { userId: aliceId, deviceId: oldRemoved.id },
      }),
    ).toBe(0);
    expect(await db.e2eeSendingKey.count()).toBe(1);
    expect(
      await db.e2eeSealedKey.count({
        where: { userId: bobId, deviceId: pair.b1.id },
      }),
    ).toBe(1);
    expect(
      await db.e2eeDevice.count({
        where: { id: { in: [oldWaiting.id, newWaiting.id, liveWaiting.id] } },
      }),
    ).toBe(2);
    expect(await db.e2eeDevice.count({ where: { id: oldWaiting.id } })).toBe(0);
  });

  it('serializes two callers at once for each write', async () => {
    const pair = await setupPair();
    const alicePayload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const bobPayload = keyPayload(
      pair,
      pair.b1,
      bobId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    const [firstKey, secondKey] = await Promise.all([
      postKey(alice, alicePayload.body),
      postKey(bob, bobPayload.body),
    ]);
    expect(firstKey.status).toBe(200);
    expect(secondKey.status).toBe(200);
    expect(await db.e2eeSendingKey.count()).toBe(2);
    expect(await db.e2eeSealedKey.count()).toBe(4);

    const aliceKeyRef = alicePayload.header.keyRef;
    const a2 = createDevice();
    const session2 = await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    const a3 = createDevice();
    const session3 = await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a3,
    );
    const [sealA, sealB] = await Promise.all([
      as(alice).post('/api/e2ee/keys/seals', {
        device: a3.id,
        seals: [{ keyRef: b64(aliceKeyRef), sealed: b64(createSeal()) }],
      }),
      as(session2!).post('/api/e2ee/keys/seals', {
        device: a3.id,
        seals: [{ keyRef: b64(aliceKeyRef), sealed: b64(createSeal()) }],
      }),
    ]);
    expect(sealA.status).toBe(200);
    expect(sealB.status).toBe(200);
    const statuses = [
      ...(sealA.body as Array<{ status: string }>),
      ...(sealB.body as Array<{ status: string }>),
    ]
      .map((row) => row.status)
      .sort();
    expect(statuses).toEqual(['present', 'stored']);
    expect(
      await db.e2eeSealedKey.count({
        where: {
          keyRef: Uint8Array.from(aliceKeyRef),
          userId: aliceId,
          deviceId: a3.id,
        },
      }),
    ).toBe(1);

    await as(alice)
      .post('/api/e2ee/keys/seals', {
        device: a2.id,
        seals: [{ keyRef: b64(aliceKeyRef), sealed: b64(createSeal()) }],
      })
      .expect(200);
    const [delA, delB] = await Promise.all([
      as(alice).delete(`/api/e2ee/keys/seals/${b64(aliceKeyRef)}`),
      as(session2!).delete(`/api/e2ee/keys/seals/${b64(aliceKeyRef)}`),
    ]);
    expect(delA.status).toBe(204);
    expect(delB.status).toBe(204);
    expect(
      await db.e2eeSealedKey.count({
        where: {
          keyRef: Uint8Array.from(aliceKeyRef),
          userId: aliceId,
          deviceId: { in: [pair.a1.id, a2.id] },
        },
      }),
    ).toBe(0);

    const a4 = createDevice();
    await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a4,
    );
    const addEntry = entryHash(pair.aliceBuilder.entries[3]);
    const note = createNote(pair.a1, {
      user: aliceId,
      receiverDeviceId: a4.id,
      entry: addEntry,
    });
    const [putA, putB] = await Promise.all([
      as(alice).put(`/api/e2ee/handover/${a4.id}`, { note: b64(note) }),
      as(alice).put(`/api/e2ee/handover/${a4.id}`, { note: b64(note) }),
    ]);
    expect(putA.status).toBe(200);
    expect(putB.status).toBe(200);
    expect(putB.body).toEqual(putA.body);
    expect(
      await db.e2eeHandover.count({
        where: { userId: aliceId, deviceId: a4.id },
      }),
    ).toBe(1);
    expect(session3).not.toBeNull();
  });

  it('never returns another person’s seals or notes from any route', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    await postKey(alice, payload.body).expect(200);
    const ref = b64(payload.header.keyRef);
    const bobSeal = await db.e2eeSealedKey.findUniqueOrThrow({
      where: {
        keyRef_userId_deviceId: {
          keyRef: Uint8Array.from(payload.header.keyRef),
          userId: bobId,
          deviceId: pair.b1.id,
        },
      },
    });
    const bobSealB64 = e2ee.bytesToBase64Url(Uint8Array.from(bobSeal.sealed));

    const aliceView = await as(alice)
      .get(`/api/e2ee/keys?refs=${ref}`)
      .expect(200);
    expect(JSON.stringify(aliceView.body)).not.toContain(bobSealB64);
    expect(JSON.stringify(aliceView.body)).not.toContain(pair.b1.id);
    const bobView = await as(bob).get(`/api/e2ee/keys?refs=${ref}`).expect(200);
    expect(JSON.stringify(bobView.body)).toContain(bobSealB64);
    expect(JSON.stringify(bobView.body)).not.toContain(pair.a1.id);

    const a2 = createDevice();
    await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    const addEntry = entryHash(pair.aliceBuilder.entries[1]);
    const note = createNote(pair.a1, {
      user: aliceId,
      receiverDeviceId: a2.id,
      entry: addEntry,
    });
    await as(alice)
      .put(`/api/e2ee/handover/${a2.id}`, { note: b64(note) })
      .expect(200);
    const bobNote = await as(bob).get(`/api/e2ee/handover/${a2.id}`);
    expect(bobNote.status).toBe(403);
    expect(JSON.stringify(bobNote.body)).not.toContain(b64(note));
    const strangerKeys = await as(stranger)
      .get(`/api/e2ee/keys?refs=${ref}`)
      .expect(200);
    expect(strangerKeys.body).toEqual([]);
  });

  const storeList = (
    tx: Prisma.TransactionClient,
    userId: string,
    list: TestList,
  ) =>
    tx.e2eeDeviceList.updateMany({
      where: { userId },
      data: {
        entries: Uint8Array.from(list.bytes),
        number: BigInt(list.number),
        head: Uint8Array.from(list.head),
      },
    });

  /** The list with a broken last signature under the same head. */
  const damaged = (list: TestList): TestList => {
    const bytes = Uint8Array.from(list.bytes);
    bytes[bytes.length - 1] ^= 1;
    return { ...list, bytes };
  };

  const holdUser = (userId: string) =>
    hold(
      (tx) =>
        tx.$queryRaw`SELECT "id" FROM "User" WHERE "id" = ${userId} FOR NO KEY UPDATE`,
    );

  const startOver = (builder: TestListBuilder) =>
    as(alice)
      .post('/api/e2ee/lists', {
        entries: b64(builder.build().bytes),
        password,
      })
      .expect(200);

  const postSeal = (who: LoginResult, device: string, keyRef: Uint8Array) =>
    as(who).post('/api/e2ee/keys/seals', {
      device,
      seals: [{ keyRef: b64(keyRef), sealed: b64(createSeal()) }],
    });

  const sealsOf = (userId: string, deviceId: string) =>
    db.e2eeSealedKey.count({ where: { userId, deviceId } });

  /** Alice's first key, stored. */
  async function storedKey(pair: Pair) {
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    await postKey(alice, payload.body).expect(200);
    return payload;
  }

  /** A second device for Alice, on her list. */
  async function secondDevice(pair: Pair) {
    const a2 = createDevice();
    const session = await addDevice(
      alice,
      'alice',
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    return { a2, session: session! };
  }

  describe('what a header has to say', () => {
    const refused = async (body: object, status: number) => {
      const res = await postKey(alice, body);
      expect(res.status).toBe(status);
      expect(await db.e2eeSendingKey.count()).toBe(0);
      return res;
    };

    it('answers stale when only the other person’s head is old', async () => {
      const pair = await setupPair();
      const old = keyPayload(
        pair,
        pair.a1,
        aliceId,
        pair.aliceBuilder,
        pair.bobBuilder,
      );
      await addDevice(
        bob,
        'bob',
        bobId,
        pair.generation,
        pair.bobBuilder,
        pair.b1,
        createDevice(),
      );
      const res = await refused(
        { ...old.body, seals: baseSeals(pair.aliceBuilder, pair.bobBuilder) },
        409,
      );
      expect(res.body).toMatchObject({
        errorCode: ErrorCode.E2EE_KEY_STALE,
      });
    });

    it('answers stale for the right record number with another hash', async () => {
      const pair = await setupPair();
      const payload = keyPayload(
        pair,
        pair.a1,
        aliceId,
        pair.aliceBuilder,
        pair.bobBuilder,
        { number: pair.record.number, hash: randomBytes(32) },
      );
      const res = await refused(payload.body, 409);
      expect(res.body).toMatchObject({
        errorCode: ErrorCode.E2EE_KEY_STALE,
      });
    });

    it('refuses a header made for another chat', async () => {
      const pair = await setupPair();
      const otherDm = await createDm(alice, [strangerId]);
      const header = builtHeader(
        { ...pair, dmId: otherDm },
        pair.a1,
        aliceId,
        pair.aliceBuilder.build(),
        pair.bobBuilder.build(),
      );
      const payload = keyPayload(
        pair,
        pair.a1,
        aliceId,
        pair.aliceBuilder,
        pair.bobBuilder,
      );
      await refused({ ...payload.body, header: b64(header.bytes) }, 400);
    });

    it('refuses a header of another device or person than the caller', async () => {
      const pair = await setupPair();
      const { a2 } = await secondDevice(pair);
      for (const [writer, user] of [
        [a2, aliceId],
        [pair.b1, bobId],
      ] as const) {
        const payload = keyPayload(
          pair,
          writer,
          user,
          pair.aliceBuilder,
          pair.bobBuilder,
        );
        await refused({ ...payload.body, device: pair.a1.id }, 400);
      }
    });

    it('refuses a header with a wrong signature', async () => {
      const pair = await setupPair();
      const payload = keyPayload(
        pair,
        pair.a1,
        aliceId,
        pair.aliceBuilder,
        pair.bobBuilder,
      );
      const bytes = Uint8Array.from(payload.header.bytes);
      bytes[bytes.length - 1] ^= 1;
      await refused({ ...payload.body, header: b64(bytes) }, 400);
    });
  });

  it('pages through keys of one time without dropping any', async () => {
    const pair = await setupPair();
    const refs: string[] = [];
    for (let i = 0; i < 5; i++) {
      refs.push(b64((await storedKey(pair)).header.keyRef));
    }
    await db.e2eeSendingKey.updateMany({
      data: { createdAt: new Date('2026-01-01T00:00:00.000Z') },
    });
    const { a2 } = await secondDevice(pair);

    const seen: string[] = [];
    let before = '';
    for (let page = 0; page < 5; page++) {
      const res = await as(alice)
        .get(`/api/e2ee/keys/missing?device=${a2.id}&limit=2${before}`)
        .expect(200);
      const rows = res.body as Array<{ ref: string }>;
      if (rows.length === 0) break;
      seen.push(...rows.map((row) => row.ref));
      before = `&before=${seen[seen.length - 1]}`;
    }
    const byBytes = [...refs].sort((a, b) =>
      Buffer.from(a, 'base64url').compare(Buffer.from(b, 'base64url')),
    );
    expect(seen).toEqual(byBytes);
  });

  it('gives someone who left the DM nothing and takes nothing', async () => {
    const pair = await setupPair();
    const payload = await storedKey(pair);
    const ref = b64(payload.header.keyRef);
    const { a2 } = await secondDevice(pair);
    const missing = () =>
      as(alice).get(`/api/e2ee/keys/missing?device=${a2.id}`).expect(200);
    expect((await missing()).body).toHaveLength(1);
    // Another DM, so that leaving one does not leave her without any
    await createDm(alice, [strangerId]);

    await as(alice)
      .delete(`/api/direct-messages/${pair.dmId}/members/me`)
      .expect(204);

    expect((await missing()).body).toEqual([]);
    const keys = await as(alice).get(`/api/e2ee/keys?refs=${ref}`).expect(200);
    expect(keys.body).toEqual([]);
    const seal = await postSeal(alice, a2.id, payload.header.keyRef);
    expect(seal.body).toEqual([{ ref, status: 'unknown' }]);
    const upload = await postKey(alice, payload.body);
    expect(upload.status).toBe(404);
    expect(await sealsOf(aliceId, a2.id)).toBe(0);
  });

  describe('new keys', () => {
    it('are refused between blocked people, whoever blocked', async () => {
      const pair = await setupPair();
      for (const [blockerId, blockedId] of [
        [aliceId, bobId],
        [bobId, aliceId],
      ]) {
        await db.userBlock.deleteMany({});
        await db.userBlock.create({ data: { blockerId, blockedId } });
        const payload = keyPayload(
          pair,
          pair.a1,
          aliceId,
          pair.aliceBuilder,
          pair.bobBuilder,
        );
        const res = await postKey(alice, payload.body);
        expect(res.status).toBe(403);
        expect(res.body).toMatchObject({ errorCode: ErrorCode.DM_BLOCKED });
      }
      expect(await db.e2eeSendingKey.count()).toBe(0);
    });

    /** Rows standing for keys this device stored `ageMs` ago. */
    const seedKeys = (pair: Pair, count: number, ageMs = 60_000) =>
      db.e2eeSendingKey.createMany({
        data: Array.from({ length: count }, () => ({
          keyRef: randomBytes(32),
          directMessageGroupId: pair.dmId,
          userId: aliceId,
          deviceId: pair.a1.id,
          header: new Uint8Array([1]),
          recordNumber: 1n,
          createdAt: new Date(Date.now() - ageMs),
        })),
      });

    const newKey = (pair: Pair) =>
      keyPayload(pair, pair.a1, aliceId, pair.aliceBuilder, pair.bobBuilder)
        .body;

    it('stop at 100 per DM and device in 24 hours, repeats aside', async () => {
      const pair = await setupPair();
      await seedKeys(pair, 40, 25 * 60 * 60 * 1000);
      await seedKeys(pair, 99);
      const last = newKey(pair);
      await postKey(alice, last).expect(200);
      expect((await postKey(alice, newKey(pair))).status).toBe(429);
      await postKey(alice, last).expect(200);
      expect(await db.e2eeSendingKey.count()).toBe(140);

      // Bob's device has its own count
      const bobs = keyPayload(
        pair,
        pair.b1,
        bobId,
        pair.aliceBuilder,
        pair.bobBuilder,
      );
      await postKey(bob, bobs.body).expect(200);
    });

    it('are counted under the lock: two at once cannot both be the 100th', async () => {
      const pair = await setupPair();
      await seedKeys(pair, 99);
      const locked = holdUser(aliceId);
      await locked.locked;
      const uploads = [newKey(pair), newKey(pair)].map((body) =>
        (async () => postKey(alice, body))(),
      );
      try {
        await waitBlocked(2);
      } finally {
        await locked.release();
      }
      const statuses = (await Promise.all(uploads)).map((res) => res.status);
      expect(statuses.sort()).toEqual([200, 429]);
    });
  });

  it('accepts a repeat whatever seals were added or deleted since', async () => {
    const pair = await setupPair();
    const payload = await storedKey(pair);
    const ref = b64(payload.header.keyRef);
    await as(bob).delete(`/api/e2ee/keys/seals/${ref}`).expect(204);
    await postKey(alice, payload.body).expect(200);
    // The deleted seal is not put back
    expect(await sealsOf(bobId, pair.b1.id)).toBe(0);

    const { a2 } = await secondDevice(pair);
    await postSeal(alice, a2.id, payload.header.keyRef).expect(200);
    await postKey(alice, payload.body).expect(200);
    expect(await db.e2eeSealedKey.count()).toBe(2);

    const changed = {
      ...payload.body,
      seals: payload.body.seals.map((seal) => ({
        ...seal,
        sealed: b64(createSeal()),
      })),
    };
    expect((await postKey(alice, changed)).status).toBe(409);
  });

  it('checks the session’s device before reading any list', async () => {
    const pair = await setupPair();
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    await storeList(db, aliceId, damaged(pair.aliceBuilder.build()));
    const without = await loginUser(app, 'alice', password);
    for (const call of [
      postKey(without, payload.body),
      postSeal(without, pair.a1.id, payload.header.keyRef),
      as(without).put(`/api/e2ee/handover/${pair.a1.id}`, { note: 'AAAA' }),
    ]) {
      const res = await call;
      expect(res.status).toBe(400);
      expect((res.body as { message: string }).message).toMatch(/session/);
    }
  });

  describe('lists that change while a write waits', () => {
    /**
     * Send `call` while the person's User row is held, then commit `change`.
     * Without the lock the call never waits and this fails.
     */
    async function whileHeld(
      userId: string,
      call: () => request.Test,
      change: (tx: Prisma.TransactionClient) => Promise<unknown>,
    ) {
      const locked = holdUser(userId);
      await locked.locked;
      const sent = (async () => call())();
      try {
        await waitBlocked(1);
      } catch (error) {
        await locked.release();
        throw error;
      }
      await locked.release(change);
      return sent;
    }

    /** The same, with a second change while the first retry waits. */
    async function twiceHeld(
      userId: string,
      call: () => request.Test,
      first: (tx: Prisma.TransactionClient) => Promise<unknown>,
      second: (tx: Prisma.TransactionClient) => Promise<unknown>,
    ) {
      const one = holdUser(userId);
      await one.locked;
      const sent = (async () => call())();
      await waitBlocked(1);
      // Queues behind the call, so it gets the row when that lets go
      const two = holdUser(userId);
      await waitBlocked(2);
      await one.release(first);
      await two.locked;
      await waitBlocked(1);
      await two.release(second);
      return sent;
    }

    const extended = (builder: TestListBuilder, signer: TestDevice) =>
      builder.add(signer, createDevice()).build();

    it('an upload for the old head is stale', async () => {
      const pair = await setupPair();
      const payload = keyPayload(
        pair,
        pair.a1,
        aliceId,
        pair.aliceBuilder,
        pair.bobBuilder,
      );
      const after = extended(pair.bobBuilder, pair.b1);
      const res = await whileHeld(
        bobId,
        () => postKey(alice, payload.body),
        (tx) => storeList(tx, bobId, after),
      );
      expect(res.status).toBe(409);
      expect(res.body).toMatchObject({ errorCode: ErrorCode.E2EE_KEY_STALE });
      expect((res.body as { heads: unknown[] }).heads).toContainEqual({
        userId: bobId,
        head: b64(after.head),
      });
      expect(await db.e2eeSendingKey.count()).toBe(0);
    });

    it('an upload for the new head goes through on the second read', async () => {
      const pair = await setupPair();
      const before = pair.bobBuilder.build();
      const after = extended(pair.bobBuilder, pair.b1);
      const payload = keyPayload(
        pair,
        pair.a1,
        aliceId,
        pair.aliceBuilder,
        pair.bobBuilder,
      );
      await storeList(db, bobId, before);
      const res = await whileHeld(
        bobId,
        () => postKey(alice, payload.body),
        (tx) => storeList(tx, bobId, after),
      );
      expect(res.status).toBe(200);
      expect(await db.e2eeSealedKey.count()).toBe(3);
    });

    it('answers stale when a list changed twice', async () => {
      const pair = await setupPair();
      const payload = keyPayload(
        pair,
        pair.a1,
        aliceId,
        pair.aliceBuilder,
        pair.bobBuilder,
      );
      const first = extended(pair.bobBuilder, pair.b1);
      const second = extended(pair.bobBuilder, pair.b1);
      const res = await twiceHeld(
        bobId,
        () => postKey(alice, payload.body),
        (tx) => storeList(tx, bobId, first),
        (tx) => storeList(tx, bobId, second),
      );
      expect(res.status).toBe(409);
      expect(res.body).toMatchObject({
        errorCode: ErrorCode.E2EE_KEY_STALE,
        recordNumber: pair.record.number,
      });
      expect((res.body as { heads: unknown[] }).heads).toContainEqual({
        userId: bobId,
        head: b64(second.head),
      });
    });

    /** The two writes that look at the caller's own list only. */
    async function ownWrites(pair: Pair) {
      const payload = await storedKey(pair);
      const { a2 } = await secondDevice(pair);
      const note = createNote(pair.a1, {
        user: aliceId,
        receiverDeviceId: a2.id,
        entry: entryHash(pair.aliceBuilder.entries[1]),
      });
      return {
        a2,
        seal: () => postSeal(alice, a2.id, payload.header.keyRef),
        note: () =>
          as(alice).put(`/api/e2ee/handover/${a2.id}`, { note: b64(note) }),
      };
    }

    for (const write of ['seal', 'note'] as const) {
      it(`a ${write} for a device removed meanwhile is refused`, async () => {
        const pair = await setupPair();
        const writes = await ownWrites(pair);
        const after = pair.aliceBuilder.remove(pair.a1, writes.a2).build();
        const res = await whileHeld(aliceId, writes[write], (tx) =>
          storeList(tx, aliceId, after),
        );
        expect(res.status).toBe(400);
        expect(await sealsOf(aliceId, writes.a2.id)).toBe(0);
        expect(await db.e2eeHandover.count()).toBe(0);
      });

      it(`a ${write} gets a list conflict when the list changed twice`, async () => {
        const pair = await setupPair();
        const writes = await ownWrites(pair);
        const first = extended(pair.aliceBuilder, pair.a1);
        const second = extended(pair.aliceBuilder, pair.a1);
        const res = await twiceHeld(
          aliceId,
          writes[write],
          (tx) => storeList(tx, aliceId, first),
          (tx) => storeList(tx, aliceId, second),
        );
        expect(res.status).toBe(409);
        expect(res.body).toMatchObject({
          errorCode: ErrorCode.CONFLICT,
          head: b64(second.head),
        });
      });
    }

    for (const write of ['key', 'seal', 'note'] as const) {
      it(`no signature of a list is checked under the lock: ${write}`, async () => {
        const pair = await setupPair();
        const writes = await ownWrites(pair);
        const payload = keyPayload(
          pair,
          pair.a1,
          aliceId,
          pair.aliceBuilder,
          pair.bobBuilder,
        );
        const list = pair.aliceBuilder.build();
        // Same head, so what was checked before the lock stands
        const res = await whileHeld(
          aliceId,
          write === 'key' ? () => postKey(alice, payload.body) : writes[write],
          (tx) => storeList(tx, aliceId, damaged(list)),
        );
        expect(res.status).toBe(200);
      });
    }
  });

  it('refuses a note for a device that is not active now', async () => {
    const pair = await setupPair();
    const { a2 } = await secondDevice(pair);
    const note = createNote(pair.a1, {
      user: aliceId,
      receiverDeviceId: a2.id,
      entry: entryHash(pair.aliceBuilder.entries[1]),
    });
    await removeDevice(
      alice,
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    const res = await as(alice).put(`/api/e2ee/handover/${a2.id}`, {
      note: b64(note),
    });
    expect(res.status).toBe(400);
    expect(await db.e2eeHandover.count()).toBe(0);
  });

  it('lets a device on a new list get a new note', async () => {
    const pair = await setupPair();
    const { a2 } = await secondDevice(pair);
    const put = (entry: Uint8Array) =>
      as(alice).put(`/api/e2ee/handover/${a2.id}`, {
        note: b64(
          createNote(pair.a1, {
            user: aliceId,
            receiverDeviceId: a2.id,
            entry: entryHash(entry),
          }),
        ),
      });
    await put(pair.aliceBuilder.entries[1]).expect(200);

    const next = new TestListBuilder(aliceId, pair.generation + 5)
      .first(pair.a1)
      .add(pair.a1, a2);
    await startOver(next);
    expect(await db.e2eeHandover.count()).toBe(0);
    await put(next.entries[1]).expect(200);
  });

  it('cleans up after a removal followed by starting over', async () => {
    const pair = await setupPair();
    const { a2 } = await secondDevice(pair);
    const payload = keyPayload(
      pair,
      pair.a1,
      aliceId,
      pair.aliceBuilder,
      pair.bobBuilder,
    );
    await postKey(alice, payload.body).expect(200);
    await removeDevice(
      alice,
      aliceId,
      pair.generation,
      pair.aliceBuilder,
      pair.a1,
      a2,
    );
    await startOver(
      new TestListBuilder(aliceId, pair.generation + 5).first(createDevice()),
    );

    await app.get(E2eeKeysService).cleanupE2ee();

    expect(await sealsOf(aliceId, a2.id)).toBe(0);
    // Active when the list was started over
    expect(await sealsOf(aliceId, pair.a1.id)).toBe(1);
    expect(await sealsOf(bobId, pair.b1.id)).toBe(1);
  });

  it('answers 404 when the DM is deleted while seals are stored', async () => {
    const pair = await setupPair();
    const payload = await storedKey(pair);
    const { a2 } = await secondDevice(pair);
    const deletion = hold((tx) =>
      tx.directMessageGroup.delete({ where: { id: pair.dmId } }),
    );
    await deletion.locked;
    const sent = (async () => postSeal(alice, a2.id, payload.header.keyRef))();
    try {
      await waitBlocked(1);
    } finally {
      await deletion.release();
    }
    expect((await sent).status).toBe(404);
  });
});
