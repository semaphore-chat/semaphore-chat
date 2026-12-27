import { randomBytes, randomUUID } from 'crypto';
import { getQueueToken } from '@nestjs/bullmq';
import type { Queue } from 'bullmq';
import type Redis from 'ioredis';
import * as request from 'supertest';
import { io, Socket } from 'socket.io-client';
import { Prisma } from '@prisma/client';
import {
  ClientEvents,
  e2ee,
  ErrorCode,
  ServerEvents,
} from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { sealedPageQuery } from '@/direct-messages/sealed-page.query';
import { E2eeKeysService } from '@/e2ee/e2ee-keys.service';
import { LINK_PREVIEWS_QUEUE } from '@/jobs/jobs.constants';
import { ClipMessageListener } from '@/messages/clip-message.listener';
import { MessageDispatchService } from '@/messages/message-dispatch.service';
import { MessagePostService } from '@/messages/posting/message-post.service';
import { NotificationsService } from '@/notifications/notifications.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { WebsocketService } from '@/websocket/websocket.service';
import {
  CapturingLogger,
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
  createRecord,
  createSeal,
  createSealedMessage,
  TestListBuilder,
  type TestDevice,
  type TestHeader,
} from './helpers/e2ee-list';

const password = 'Password123!';
const spans = [{ type: 'PLAINTEXT' as const, text: 'readable words' }];
const STAND_IN = 'Update Semaphore Chat to read this';
const DAY_MS = 24 * 60 * 60 * 1000;
/** How many readable posts of each kind are sent against an "on". */
const POSTS_PER_KIND = 1000;

interface Person {
  id: string;
  session: LoginResult;
  device: TestDevice;
  list: TestListBuilder;
}

describe('Encrypted DMs: turning a chat on and off, sealed messages (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let url: string;
  let owner: LoginResult;
  let alice: Person;
  let bob: Person;
  let stranger: LoginResult;
  let dm: string;
  let generation: number;
  const logger = new CapturingLogger();
  const sockets: Socket[] = [];
  const { hold, waitBlocked } = lockHarness(() => db);

  /**
   * Bounded poll: wait until a backend waiting for a lock runs a query like
   * `pattern`. A background job can be blocked by a held row too.
   */
  async function waitingFor(pattern: string) {
    const deadline = Date.now() + 15_000;
    for (;;) {
      const [{ count }] = await db.$queryRaw<{ count: number }[]>`
        SELECT count(*)::int AS count FROM pg_stat_activity
        WHERE datname = current_database() AND wait_event_type = 'Lock'
          AND query ILIKE ${pattern} AND pid <> pg_backend_pid()`;
      if (count > 0) return;
      if (Date.now() > deadline) {
        throw new Error(`nothing waits in a query like ${pattern}`);
      }
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
  }

  const http = () => request(app.getHttpServer());
  const as = (who: LoginResult) => {
    const auth = `Bearer ${who.accessToken}`;
    return {
      get: (path: string) => http().get(path).set('Authorization', auth),
      post: (path: string, body: object = {}) =>
        http().post(path).set('Authorization', auth).send(body),
      patch: (path: string, body: object = {}) =>
        http().patch(path).set('Authorization', auth).send(body),
      delete: (path: string) => http().delete(path).set('Authorization', auth),
    };
  };
  /** Sends the request now, rather than when awaited. */
  const start = <T>(work: PromiseLike<T>) =>
    Promise.resolve(work.then((r) => r));

  const idOf = (body: unknown): string => {
    if (
      typeof body === 'object' &&
      body !== null &&
      'id' in body &&
      typeof body.id === 'string'
    ) {
      return body.id;
    }
    throw new Error('response has no message id');
  };

  const sessionOf = (who: LoginResult) =>
    JSON.parse(
      Buffer.from(who.accessToken.split('.')[1], 'base64url').toString('utf8'),
    ) as { sub: string; sid: string };

  const setting = (encryptedDms: boolean) =>
    as(owner).patch('/api/instance/settings', { encryptedDms }).expect(200);

  const register = (who: LoginResult, device: TestDevice, consent?: string) => {
    const { sub, sid } = sessionOf(who);
    return as(who).post('/api/e2ee/devices', {
      signKey: device.signKeyB64,
      sealKey: device.sealKeyB64,
      proof: b64(device.proofFor(sub, sid, 1)),
      ...(consent ? { consent } : {}),
    });
  };

  async function newPerson(id: string, session: LoginResult): Promise<Person> {
    const device = createDevice();
    const list = new TestListBuilder(id, generation).first(device);
    await register(session, device).expect(200);
    await as(session)
      .post('/api/e2ee/lists', { entries: b64(list.build().bytes) })
      .expect(200);
    return { id, session, device, list };
  }

  const createDm = async (who: LoginResult, userIds: string[]) =>
    (
      (await as(who).post('/api/direct-messages', { userIds }).expect(201))
        .body as { id: string }
    ).id;

  /** The next record of the DM, signed by `who`, following the stored ones. */
  async function nextRecord(
    who: Person,
    kind: 1 | 2,
    over: {
      dmId?: string;
      after?: { number: number; hash: Uint8Array };
      device?: TestDevice;
    } = {},
  ) {
    const dmId = over.dmId ?? dm;
    const row = await db.dmEncryptionChange.findFirst({
      where: { directMessageGroupId: dmId },
      orderBy: { number: 'desc' },
    });
    const newest: { number: number; hash: Uint8Array } = over.after ?? {
      number: row ? Number(row.number) : 0,
      hash: row ? Uint8Array.from(row.hash) : new Uint8Array(32),
    };
    const number = newest.number + 1;
    const record = createRecord(over.device ?? who.device, {
      dm: dmId,
      user: who.id,
      number,
      previousHash: newest.hash,
      kind,
      members: kind === 1 ? [alice.id, bob.id] : [],
    });
    return { number, hash: record.hash, bytes: record.bytes };
  }

  const postRecords = (who: Person, records: Uint8Array[], dmId: string = dm) =>
    as(who.session).post(`/api/direct-messages/${dmId}/encryption`, {
      records: records.map(b64),
    });

  const getRecords = (who: LoginResult, dmId: string = dm) =>
    as(who).get(`/api/direct-messages/${dmId}/encryption`);

  async function turn(who: Person, kind: 1 | 2) {
    const record = await nextRecord(who, kind);
    await postRecords(who, [record.bytes]).expect(200);
    return record;
  }

  const newestRow = () =>
    db.dmEncryptionChange.findFirstOrThrow({
      where: { directMessageGroupId: dm },
      orderBy: { number: 'desc' },
    });

  /** A sending key for the chat as it is now, uploaded by `writer`. */
  async function sendingKey(writer: Person = alice): Promise<TestHeader> {
    const record = await newestRow();
    const header = createHeader(writer.device, {
      dm,
      user: writer.id,
      record: {
        number: Number(record.number),
        hash: Uint8Array.from(record.hash),
      },
      members: [alice, bob].map((person) => ({
        user: person.id,
        head: person.list.build().head,
      })),
    });
    await as(writer.session)
      .post('/api/e2ee/keys', {
        dm,
        device: writer.device.id,
        header: b64(header.bytes),
        seals: [alice, bob].flatMap((person) =>
          [...person.list.active.values()].map((entry) => ({
            user: person.id,
            device: entry.device.id,
            sealed: b64(createSeal()),
          })),
        ),
      })
      .expect(200);
    return header;
  }

  function sealedMessage(
    key: TestHeader,
    writer: Person = alice,
    over: {
      id?: string;
      chat?: string;
      author?: string;
      revision?: number;
      signer?: TestDevice;
      size?: number;
    } = {},
  ) {
    const id = over.id ?? randomUUID();
    const prefix = e2ee.encodeMessagePrefix({
      kind: 'message',
      chat: e2ee.uuidToBytes(over.chat ?? dm) as e2ee.ChatId,
      user: e2ee.userIdFromUuid(over.author ?? writer.id)!,
      device: e2ee.uuidToBytes(writer.device.id) as e2ee.DeviceId,
      message: e2ee.uuidToBytes(id) as e2ee.MessageId,
      revision: over.revision ?? 0,
      keyRef: e2ee.hashFromBytes(key.keyRef)!,
      nonce: randomBytes(12),
    });
    const body = e2ee.concat(prefix, randomBytes(over.size ?? 256 + 16));
    const bytes = e2ee.concat(
      body,
      (over.signer ?? writer.device).signLabeled('message', body),
    );
    return { id, bytes, sealed: b64(bytes) };
  }

  const sendDm = (who: Person, body: object) =>
    as(who.session).post('/api/messages/dm', {
      directMessageGroupId: dm,
      spans: [],
      attachments: [],
      ...body,
    });
  const sendReadable = (who: Person = alice, over: object = {}) =>
    sendDm(who, { spans, ...over });
  const sendSealed = (who: Person, sealed: string, over: object = {}) =>
    sendDm(who, { sealed, ...over });

  const refused = (
    res: { status: number; body: unknown },
    status: number,
    errorCode: ErrorCode,
  ) => {
    expect(res.body).toMatchObject({ errorCode });
    expect(res.status).toBe(status);
  };

  async function newFile(userId: string) {
    const file = await db.file.create({
      data: {
        filename: 'a.txt',
        mimeType: 'text/plain',
        fileType: 'DOCUMENT',
        size: 1,
        checksum: 'x',
        uploadedById: userId,
        resourceType: 'MESSAGE_ATTACHMENT',
        storagePath: `/tmp/${randomUUID()}`,
      },
    });
    return file.id;
  }

  const readableRows = () =>
    db.message.findMany({
      where: { directMessageGroupId: dm, sealed: null },
      select: { id: true, sentAt: true, searchText: true },
    });

  async function connect(who: LoginResult): Promise<Socket> {
    const client = io(url, {
      transports: ['websocket'],
      reconnection: false,
      auth: { token: who.accessToken, protocol: 2 },
    });
    sockets.push(client);
    await new Promise<void>((resolve, reject) => {
      client.once('connect', () => resolve());
      client.once('connect_error', reject);
    });
    return client;
  }

  const nextEvent = <T>(client: Socket, event: string) =>
    new Promise<T>((resolve, reject) => {
      const timer = setTimeout(
        () => reject(new Error(`no ${event} event`)),
        5000,
      );
      client.once(event, (payload: T) => {
        clearTimeout(timer);
        resolve(payload);
      });
    });

  beforeAll(async () => {
    app = await createE2eApp({ logger });
    db = app.get(DatabaseService);
    await app.listen(0);
    url = (await app.getUrl()).replace('[::1]', 'localhost');
  });

  afterAll(async () => {
    await app.close();
  });

  beforeEach(async () => {
    logger.clear();
    await resetDatabase(app);
    await seedInstanceInvite(app);
    await registerUser(app, { username: 'owner', password });
    const ids: string[] = [];
    for (const username of ['alice', 'bob', 'stranger']) {
      ids.push((await registerUser(app, { username, password })).id);
    }
    owner = await loginUser(app, 'owner', password);
    stranger = await loginUser(app, 'stranger', password);
    await setting(true);
    generation = Math.floor(Date.now() / 1000);
    alice = await newPerson(ids[0], await loginUser(app, 'alice', password));
    bob = await newPerson(ids[1], await loginUser(app, 'bob', password));
    dm = await createDm(alice.session, [bob.id]);
  });

  afterEach(() => {
    sockets.splice(0).forEach((socket) => socket.disconnect());
    jest.restoreAllMocks();
  });

  describe('records', () => {
    it('turns a chat on, tells both people and repeats as a success', async () => {
      const toBob = await connect(bob.session);
      const heard = nextEvent(toBob, ServerEvents.DM_ENCRYPTION_CHANGED);
      const emit = jest.spyOn(app.get(WebsocketService), 'sendToRooms');
      expect((await getRecords(alice.session).expect(200)).body).toEqual({
        records: [],
        times: [],
      });

      const record = await nextRecord(alice, 1);
      const first = await postRecords(alice, [record.bytes]).expect(200);
      expect(first.body).toEqual({
        records: [b64(record.bytes)],
        times: [(await newestRow()).createdAt.toISOString()],
      });
      expect(await heard).toEqual({ directMessageGroupId: dm });
      const again = await postRecords(alice, [record.bytes]).expect(200);
      expect(again.body).toEqual(first.body);
      expect((await getRecords(bob.session).expect(200)).body).toEqual(
        first.body,
      );
      expect(emit).toHaveBeenCalledTimes(1);
      expect(await newestRow()).toMatchObject({
        encrypted: true,
        userId: alice.id,
      });
    });

    it('refuses strangers, sessions without a device, groups and damaged records', async () => {
      const record = await nextRecord(alice, 1);
      refused(await getRecords(stranger), 403, ErrorCode.FORBIDDEN);
      refused(
        await postRecords({ ...alice, session: stranger }, [record.bytes]),
        403,
        ErrorCode.FORBIDDEN,
      );
      const bare = await loginUser(app, 'alice', password);
      expect(
        (await postRecords({ ...alice, session: bare }, [record.bytes])).status,
      ).toBe(400);

      const broken = Uint8Array.from(record.bytes);
      broken[broken.length - 1] ^= 1;
      expect((await postRecords(alice, [broken])).status).toBe(400);
      const otherKind = createRecord(alice.device, {
        dm,
        user: alice.id,
        number: 1,
        previousHash: new Uint8Array(32),
        kind: 3 as 1,
        members: [alice.id, bob.id],
      });
      for (const kind of [3, 4]) {
        const bytes = Uint8Array.from(otherKind.bytes.subarray(0, -64));
        bytes[1] = kind;
        const signed = e2ee.concat(
          bytes,
          alice.device.signLabeled('chat change', bytes),
        );
        expect((await postRecords(alice, [signed])).status).toBe(400);
      }

      const group = await createDm(alice.session, [
        bob.id,
        sessionOf(stranger).sub,
      ]);
      const inGroup = await nextRecord(alice, 1, { dmId: group });
      refused(
        await postRecords(alice, [inGroup.bytes], group),
        409,
        ErrorCode.E2EE_PEOPLE_NOT_READY,
      );
      // A group of two is a group
      const pair = await db.directMessageGroup.create({
        data: {
          isGroup: true,
          members: { create: [{ userId: alice.id }, { userId: bob.id }] },
        },
      });
      const inPair = await nextRecord(alice, 1, { dmId: pair.id });
      refused(
        await postRecords(alice, [inPair.bytes], pair.id),
        409,
        ErrorCode.E2EE_PEOPLE_NOT_READY,
      );
      expect(await db.dmEncryptionChange.count()).toBe(0);
    });

    it('answers a record that doesn’t follow with all records', async () => {
      const on = await turn(alice, 1);
      const wrongNumber = await nextRecord(alice, 2, {
        after: { number: 2, hash: on.hash },
      });
      const wrongHash = await nextRecord(alice, 2, {
        after: { number: 1, hash: randomBytes(32) },
      });
      const fork = await nextRecord(bob, 1, {
        after: { number: 0, hash: new Uint8Array(32) },
      });
      for (const record of [wrongNumber, wrongHash, fork]) {
        const res = await postRecords(bob, [record.bytes]);
        refused(res, 409, ErrorCode.E2EE_CHANGE_STALE);
        expect(res.body).toMatchObject({
          records: [b64(on.bytes)],
          times: [(await newestRow()).createdAt.toISOString()],
        });
      }
    });

    it('keeps one order when both turn it on and off at once', async () => {
      await turn(alice, 1);
      for (let round = 0; round < 6; round++) {
        const off = await nextRecord(alice, 2);
        const on = await nextRecord(bob, 1);
        const [a, b] = await Promise.all([
          postRecords(alice, [off.bytes]),
          postRecords(bob, [on.bytes]),
        ]);
        expect([a.status, b.status].sort()).toEqual([200, 409]);
        const lost = a.status === 409 ? a : b;
        const won = a.status === 409 ? b : a;
        refused(lost, 409, ErrorCode.E2EE_CHANGE_STALE);
        expect((lost.body as { records: string[] }).records).toEqual(
          (won.body as { records: string[] }).records,
        );
      }
      const rows = await db.dmEncryptionChange.findMany({
        orderBy: { number: 'asc' },
      });
      expect(rows.map((row) => Number(row.number))).toEqual([
        1, 2, 3, 4, 5, 6, 7,
      ]);
      expect((await getRecords(alice.session)).body).toEqual(
        (await getRecords(bob.session)).body,
      );
    });

    it('takes records back after a restore, up to a signer it doesn’t know', async () => {
      const chain = [
        await turn(alice, 1),
        await turn(bob, 2),
        await turn(bob, 1),
      ];
      const stored = (await getRecords(alice.session)).body as {
        records: string[];
      };
      await db.dmEncryptionChange.deleteMany({});

      const unknown = await nextRecord(alice, 2, {
        after: { number: 3, hash: chain[2].hash },
        device: createDevice(),
      });
      // Handing back asks nothing of how ready people are now
      await db.e2eeDevice.updateMany({
        where: { userId: alice.id },
        data: { lastUsedAt: new Date(Date.now() - 15 * DAY_MS) },
      });
      // Bob hands back all of it, Alice's record too
      const res = await postRecords(bob, [
        ...chain.map((record) => record.bytes),
        unknown.bytes,
      ]);
      refused(res, 409, ErrorCode.E2EE_SIGNER_UNKNOWN);
      const carried = res.body as { records: string[]; times: string[] };
      expect(carried.records).toEqual(stored.records);
      expect(carried.times).toHaveLength(3);
      expect(await db.dmEncryptionChange.count()).toBe(3);
      expect(await newestRow()).toMatchObject({ encrypted: true });
    });

    it('takes records back once the lists are back', async () => {
      const chain = [await turn(alice, 1), await turn(bob, 2)];
      await db.dmEncryptionChange.deleteMany({});
      await db.e2eeDeviceList.deleteMany({ where: { userId: bob.id } });
      const handBack = () =>
        postRecords(
          alice,
          chain.map((record) => record.bytes),
        );

      const early = await handBack();
      refused(early, 409, ErrorCode.E2EE_PEOPLE_NOT_READY);
      expect((early.body as { userIds: string[] }).userIds).toEqual([bob.id]);
      await as(bob.session)
        .post('/api/e2ee/lists', { entries: b64(bob.list.build().bytes) })
        .expect(200);
      await handBack().expect(200);
      expect(await newestRow()).toMatchObject({ kind: 2, encrypted: false });
    });

    it('asks for a device of each person for an "on" from any device', async () => {
      const second = createDevice();
      alice.list.add(alice.device, second);
      await as(alice.session)
        .post(`/api/e2ee/lists/${alice.id}/entries`, {
          generation,
          from: 2,
          entries: [b64(alice.list.build().entries[1])],
        })
        .expect(200);
      await db.e2eeDeviceList.deleteMany({ where: { userId: bob.id } });
      await db.e2eeDevice.deleteMany({ where: { userId: bob.id } });

      // Signed by the session's device, then by the caller's other one
      for (const device of [alice.device, second]) {
        const record = await nextRecord(alice, 1, { device });
        const res = await postRecords(alice, [record.bytes]);
        refused(res, 409, ErrorCode.E2EE_PEOPLE_NOT_READY);
        expect((res.body as { userIds: string[] }).userIds).toEqual([bob.id]);
      }
      expect(await db.dmEncryptionChange.count()).toBe(0);
    });

    it('leaves a chat on for an "off" from a removed device', async () => {
      const on = await turn(alice, 1);
      const second = createDevice();
      const session = await loginUser(app, 'bob', password);
      await register(
        session,
        second,
        b64(second.consentFor(bob.id, bob.list.build().identity)),
      ).expect(200);
      bob.list.add(bob.device, second);
      const off = await nextRecord(bob, 2, { device: second });
      bob.list.remove(bob.device, second);
      const list = bob.list.build();
      await as(bob.session)
        .post(`/api/e2ee/lists/${bob.id}/entries`, {
          generation,
          from: 2,
          entries: list.entries.slice(1).map(b64),
        })
        .expect(200);

      await postRecords(bob, [on.bytes, off.bytes]).expect(200);
      expect(await newestRow()).toMatchObject({ kind: 2, encrypted: true });
      refused(await sendReadable(), 403, ErrorCode.CHAT_ENCRYPTED);
    });

    it('refuses an "on" while someone isn’t ready, and says who', async () => {
      const notReady = async (userIds: string[]) => {
        const record = await nextRecord(alice, 1);
        const res = await postRecords(alice, [record.bytes]);
        refused(res, 409, ErrorCode.E2EE_PEOPLE_NOT_READY);
        expect((res.body as { userIds: string[] }).userIds).toEqual(userIds);
      };
      // The first "on": Bob's device must have been used lately
      await db.e2eeDevice.updateMany({
        where: { userId: bob.id },
        data: { lastUsedAt: new Date(Date.now() - 15 * DAY_MS) },
      });
      await notReady([bob.id]);
      await db.e2eeDevice.updateMany({
        where: { userId: bob.id },
        data: { lastUsedAt: new Date(Date.now() - 13 * DAY_MS) },
      });
      await turn(alice, 1);
      await turn(alice, 2);

      // A later "on": an active device is enough, however long ago it was used
      await db.e2eeDevice.updateMany({
        where: { userId: bob.id },
        data: { lastUsedAt: new Date(Date.now() - 100 * DAY_MS) },
      });
      await turn(alice, 1);
      await turn(alice, 2);
      await db.e2eeDeviceList.deleteMany({ where: { userId: bob.id } });
      await notReady([bob.id]);
    });

    it('changes nothing while the setting is off', async () => {
      await setting(false);
      const record = await nextRecord(alice, 1);
      refused(
        await postRecords(alice, [record.bytes]),
        403,
        ErrorCode.E2EE_OFF,
      );
      refused(await getRecords(stranger), 403, ErrorCode.E2EE_OFF);
      expect(await db.dmEncryptionChange.count()).toBe(0);
      const sent = await sendReadable().expect(201);
      expect(sent.body).not.toHaveProperty('sealed');
      expect(sent.body).toMatchObject({ spans: [{ text: 'readable words' }] });

      // A chat that is on goes on, and can be switched
      await setting(true);
      await turn(alice, 1);
      await setting(false);
      refused(await sendReadable(), 403, ErrorCode.CHAT_ENCRYPTED);
      await turn(alice, 2);
      await turn(alice, 1);
    });

    it('takes no record between blocked people', async () => {
      const on = await turn(alice, 1);
      await db.userBlock.create({
        data: { blockerId: bob.id, blockedId: alice.id },
      });
      const off = await nextRecord(alice, 2);
      refused(await postRecords(alice, [off.bytes]), 403, ErrorCode.DM_BLOCKED);
      expect((await getRecords(alice.session).expect(200)).body).toMatchObject({
        records: [b64(on.bytes)],
      });
      await postRecords(alice, [on.bytes]).expect(200);
    });

    /** `count` records of Alice's, on and off in turn, following `after`. */
    async function alternating(count: number) {
      const records: Awaited<ReturnType<typeof nextRecord>>[] = [];
      for (let i = 0; i < count; i++) {
        records.push(
          await nextRecord(alice, i % 2 === 0 ? 1 : 2, {
            after: records.at(-1),
          }),
        );
      }
      return records;
    }

    it('takes at most 20 records a day that one person signed', async () => {
      const chain = await alternating(21);
      const bytes = chain.map((record) => record.bytes);
      // Those before the first one too many are stored
      expect((await postRecords(alice, bytes)).status).toBe(429);
      expect(await db.dmEncryptionChange.count()).toBe(20);
      const more = await nextRecord(alice, 1);
      const limited = await postRecords(alice, [more.bytes]);
      expect(limited.status).toBe(429);
      expect(limited.body).toMatchObject({
        errorCode: ErrorCode.E2EE_CHANGE_LIMIT,
      });
      // One that doesn't follow is told so, however many there were today
      const behind = await nextRecord(alice, 1, {
        after: { number: 22, hash: randomBytes(32) },
      });
      refused(
        await postRecords(alice, [behind.bytes]),
        409,
        ErrorCode.E2EE_CHANGE_STALE,
      );
      await postRecords(alice, [bytes[19]]).expect(200);

      // The other person has a limit of their own, and hands back Alice's
      // without any counting against it
      const bobs = await turn(bob, 1);
      await db.dmEncryptionChange.deleteMany({});
      await postRecords(bob, [...bytes.slice(0, 20), bobs.bytes]).expect(200);
      expect(await db.dmEncryptionChange.count()).toBe(21);

      // Yesterday's don't count
      await db.dmEncryptionChange.updateMany({
        data: { createdAt: new Date(Date.now() - DAY_MS - 1000) },
      });
      await turn(alice, 1);
    });

    it('takes no "off" past 900 records, and nothing past 1,000', async () => {
      const filler = async (from: number, to: number) => {
        await db.dmEncryptionChange.createMany({
          data: Array.from({ length: to - from + 1 }, (_, i) => ({
            directMessageGroupId: dm,
            number: BigInt(from + i),
            kind: 1,
            userId: alice.id,
            encrypted: true,
            bytes: Uint8Array.from(randomBytes(187)),
            hash: Uint8Array.from(randomBytes(32)),
            createdAt: new Date(Date.now() - 2 * DAY_MS),
          })),
        });
      };
      const full = async (who: Person, kind: 1 | 2) => {
        const record = await nextRecord(who, kind);
        refused(
          await postRecords(who, [record.bytes]),
          409,
          ErrorCode.E2EE_CHANGES_FULL,
        );
      };
      await filler(1, 899);
      await turn(alice, 2); // 900
      await full(alice, 2); // 901
      await full(bob, 2);
      await turn(bob, 1); // 901
      await filler(902, 998);
      await turn(alice, 1); // 999
      await turn(bob, 1); // 1000
      await full(alice, 1);
      await full(bob, 1);
      expect(await db.dmEncryptionChange.count()).toBe(1000);
    });
  });

  it('stores a record only after a list change under way', async () => {
    const list = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "E2eeDeviceList"
          WHERE "userId" = ${bob.id} FOR UPDATE`,
    );
    await list.locked;
    const record = await nextRecord(alice, 1);
    const stored = start(postRecords(alice, [record.bytes]));
    await waitingFor('%"E2eeDeviceList"%FOR UPDATE%');
    expect(await db.dmEncryptionChange.count()).toBe(0);
    await list.release();
    expect((await stored).status).toBe(200);
  });

  describe('the lists a record is checked against', () => {
    const holdDm = async () => {
      const held = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "DirectMessageGroup"
            WHERE "id" = ${dm} FOR NO KEY UPDATE`,
      );
      await held.locked;
      return held;
    };

    it('checks no signature of a list while the locks are held', async () => {
      const record = await nextRecord(alice, 1);
      const list = alice.list.build();
      const held = await holdDm();
      const stored = start(postRecords(alice, [record.bytes]));
      await waitingFor('%"DirectMessageGroup"%FOR NO KEY UPDATE%');
      // The same head with a signature that doesn't hold
      const damaged = Uint8Array.from(list.bytes);
      damaged[damaged.length - 1] ^= 1;
      await db.e2eeDeviceList.updateMany({
        where: { userId: alice.id },
        data: { entries: damaged },
      });
      await held.release();
      expect((await stored).status).toBe(200);
    });

    it('reads a list again that changed meanwhile', async () => {
      const second = createDevice();
      alice.list.add(alice.device, second);
      // Signed by a device the list doesn't have yet
      const record = await nextRecord(alice, 1, { device: second });
      const held = await holdDm();
      const stored = start(postRecords(alice, [record.bytes]));
      await waitingFor('%"DirectMessageGroup"%FOR NO KEY UPDATE%');
      await as(alice.session)
        .post(`/api/e2ee/lists/${alice.id}/entries`, {
          generation,
          from: 2,
          entries: [b64(alice.list.build().entries[1])],
        })
        .expect(200);
      await held.release();
      expect((await stored).status).toBe(200);
    });
  });

  describe('sealed messages', () => {
    let key: TestHeader;

    beforeEach(async () => {
      await turn(alice, 1);
      key = await sendingKey();
    });

    it('stores one as it came, with nothing readable, and answers a stand-in', async () => {
      const dispatch = jest.spyOn(app.get(MessageDispatchService), 'dispatch');
      const toBob = await connect(bob.session);
      await toBob.timeout(5000).emitWithAck(ClientEvents.SUBSCRIBE_ALL);
      const heard = nextEvent<{ message: Record<string, unknown> }>(
        toBob,
        ServerEvents.NEW_DM,
      );
      const message = sealedMessage(key);
      const res = await sendSealed(alice, message.sealed).expect(201);
      expect(res.body).toMatchObject({
        id: message.id,
        clientNonce: message.id,
        sealed: message.sealed,
        spans: [{ type: 'PLAINTEXT', text: STAND_IN }],
        attachments: [],
      });
      expect((await heard).message).toMatchObject({ sealed: message.sealed });
      expect(dispatch.mock.calls[0][1]).toMatchObject({ linkPreviews: false });

      const row = await db.message.findUniqueOrThrow({
        where: { id: message.id },
        include: { spans: true },
      });
      expect(row).toMatchObject({
        searchText: null,
        linkPreviews: null,
        spans: [],
        sealedRevision: 0,
      });
      expect(b64(row.sealed!)).toBe(message.sealed);
      expect(b64(row.sealedKeyRef!)).toBe(b64(key.keyRef));

      for (const path of [
        `/api/messages/${message.id}`,
        `/api/messages/group/${dm}`,
      ]) {
        const body = (await as(bob.session).get(path).expect(200)).body as {
          messages?: object[];
        };
        expect(body.messages?.[0] ?? body).toMatchObject({
          sealed: message.sealed,
          spans: [{ text: STAND_IN }],
        });
      }
      const groups = (
        await as(bob.session).get('/api/direct-messages').expect(200)
      ).body as { lastMessage: object }[];
      expect(groups[0].lastMessage).toMatchObject({
        spans: [{ text: STAND_IN }],
      });
    });

    it('notifies with one sentence and none of the message', async () => {
      const toBob = await connect(bob.session);
      await toBob.timeout(5000).emitWithAck(ClientEvents.SUBSCRIBE_ALL);
      const heard = nextEvent<{ message: Record<string, unknown> }>(
        toBob,
        ServerEvents.NEW_NOTIFICATION,
      );
      const service = app.get<unknown>(NotificationsService) as {
        sendPushNotification: (...args: unknown[]) => Promise<void>;
        formatPushBody: (notification: unknown) => string;
      };
      const push = jest.spyOn(service, 'sendPushNotification');
      const message = sealedMessage(key);
      await sendSealed(alice, message.sealed).expect(201);
      const event = await heard;
      expect(event.message).toMatchObject({
        spans: [{ text: 'New encrypted message' }],
      });
      expect(event.message).not.toHaveProperty('sealed');
      expect(push).toHaveBeenCalled();
      const [, notification] = push.mock.calls[0] as [
        string,
        { message: object },
      ];
      expect(notification.message).not.toHaveProperty('sealed');
      expect(service.formatPushBody(notification)).toBe(
        'New encrypted message',
      );
      const list = (await as(bob.session).get('/api/notifications').expect(200))
        .body as { notifications: { message: object }[] };
      expect(list.notifications[0].message).toMatchObject({
        spans: [{ text: 'New encrypted message' }],
      });
      expect(list.notifications[0].message).not.toHaveProperty('sealed');
    });

    it('answers the same send with the stored message, and refuses a taken id', async () => {
      const message = sealedMessage(key);
      const first = await sendSealed(alice, message.sealed).expect(201);
      const again = await sendSealed(alice, message.sealed, {
        clientNonce: message.id,
      }).expect(201);
      expect(again.body).toEqual(first.body);

      const bobs = await sendingKey(bob);
      refused(
        await sendSealed(
          bob,
          sealedMessage(bobs, bob, { id: message.id }).sealed,
        ),
        409,
        ErrorCode.NONCE_CONFLICT,
      );
      // His own id of a readable message, sent with no nonce
      const readable = randomUUID();
      await db.message.create({
        data: { id: readable, directMessageGroupId: dm, authorId: alice.id },
      });
      refused(
        await sendSealed(
          alice,
          sealedMessage(key, alice, { id: readable }).sealed,
        ),
        409,
        ErrorCode.NONCE_CONFLICT,
      );
      expect(await db.message.count()).toBe(2);
    });

    it('refuses a message that doesn’t fit its key, chat or author', async () => {
      const badRequest = async (body: object) => {
        const res = await sendDm(alice, body);
        expect(res.status).toBe(400);
      };
      const good = sealedMessage(key);
      await badRequest({ sealed: good.sealed, spans });
      refused(
        await sendSealed(alice, good.sealed, { attachments: [randomUUID()] }),
        403,
        ErrorCode.FILE_NOT_OWNED,
      );
      await badRequest({ sealed: good.sealed, pendingAttachments: 1 });
      await badRequest({ sealed: good.sealed, clientNonce: randomUUID() });
      await badRequest({ sealed: 'AAAA' });
      await badRequest({ sealed: 'A'.repeat(65456) });
      await badRequest({
        sealed: sealedMessage(key, alice, { size: 300 }).sealed,
      });
      await badRequest({
        sealed: sealedMessage(key, alice, { revision: 1 }).sealed,
      });
      await badRequest({
        sealed: sealedMessage(key, alice, { author: bob.id }).sealed,
      });
      await badRequest({
        sealed: sealedMessage(key, alice, { chat: randomUUID() }).sealed,
      });
      await badRequest({
        sealed: sealedMessage(key, alice, {
          id: '11111111-1111-1111-1111-111111111111',
        }).sealed,
      });
      // An id that isn't a version 4 one
      await badRequest({
        sealed: sealedMessage(key, alice, {
          id: '00000000-0000-1000-8000-000000000000',
        }).sealed,
      });
      await badRequest({
        sealed: sealedMessage(key, alice, { signer: createDevice() }).sealed,
      });

      const stale = async (who: Person, sealed: string) => {
        const res = await sendSealed(who, sealed);
        refused(res, 409, ErrorCode.E2EE_KEY_STALE);
        return res.body as { recordNumber: number; heads: object[] };
      };
      // A second device of Alice's, with the first one's key
      const second = createDevice();
      alice.list.add(alice.device, second, 2);
      await as(alice.session)
        .post(`/api/e2ee/lists/${alice.id}/entries`, {
          generation,
          from: 2,
          entries: [b64(alice.list.build().entries[1])],
        })
        .expect(200);
      key = await sendingKey();
      await stale(
        alice,
        sealedMessage(key, { ...alice, device: second }).sealed,
      );
      // A key of another chat, with the same heads and record
      const other = await db.directMessageGroup.create({
        data: { isGroup: false },
      });
      await db.e2eeSendingKey.updateMany({
        where: { keyRef: Uint8Array.from(key.keyRef) },
        data: { directMessageGroupId: other.id },
      });
      await stale(alice, sealedMessage(key).sealed);
      // A key nobody uploaded, and one of the other person
      await stale(
        alice,
        sealedMessage({ ...key, keyRef: randomBytes(32) }).sealed,
      );
      await stale(bob, sealedMessage(key, bob).sealed);
      expect(await db.message.count()).toBe(0);
    });

    it('takes one only from a session on the device that signed it', async () => {
      const bare = await loginUser(app, 'alice', password);
      const from = async (session: LoginResult) => {
        const { sealed } = sealedMessage(key);
        return sendSealed({ ...alice, session }, sealed);
      };
      const res = await from(bare);
      expect(res.body).toMatchObject({
        message: 'The session does not stand on a device of the caller list',
      });
      expect(res.status).toBe(400);
      // A session on another device of the same person
      const second = createDevice();
      await register(
        bare,
        second,
        b64(second.consentFor(alice.id, alice.list.build().identity)),
      ).expect(200);
      alice.list.add(alice.device, second);
      await as(alice.session)
        .post(`/api/e2ee/lists/${alice.id}/entries`, {
          generation,
          from: 2,
          entries: [b64(alice.list.build().entries[1])],
        })
        .expect(200);
      key = await sendingKey();
      expect((await from(bare)).status).toBe(400);
      expect(await db.message.count()).toBe(0);
      expect((await from(alice.session)).status).toBe(201);
    });

    it('asks for a new key once a list or the record moved', async () => {
      const stale = async () => {
        const res = await sendSealed(alice, sealedMessage(key).sealed);
        refused(res, 409, ErrorCode.E2EE_KEY_STALE);
        return res.body as { recordNumber: number };
      };
      // A new record
      await turn(bob, 1);
      expect((await stale()).recordNumber).toBe(2);
      key = await sendingKey();
      await sendSealed(alice, sealedMessage(key).sealed).expect(201);

      // The same number with other bytes, as after a restore
      await db.dmEncryptionChange.updateMany({
        where: { number: 2n },
        data: { hash: Uint8Array.from(randomBytes(32)) },
      });
      await stale();

      // A new entry on the other person's list
      await db.dmEncryptionChange.deleteMany({ where: { number: 2n } });
      key = await sendingKey();
      const second = createDevice();
      bob.list.add(bob.device, second, 2);
      await as(bob.session)
        .post(`/api/e2ee/lists/${bob.id}/entries`, {
          generation,
          from: 2,
          entries: [b64(bob.list.build().entries[1])],
        })
        .expect(200);
      await stale();
    });

    it('takes both kinds after an "off", also a sealed one naming it', async () => {
      await turn(alice, 2);
      await sendReadable().expect(201);
      key = await sendingKey();
      await sendSealed(alice, sealedMessage(key).sealed).expect(201);
    });

    it('refuses a sealed message where nothing was ever turned on', async () => {
      await db.dmEncryptionChange.updateMany({ data: { kind: 2 } });
      refused(
        await sendSealed(alice, sealedMessage(key).sealed),
        403,
        ErrorCode.CHAT_NOT_ENCRYPTED,
      );
      const community = await as(owner)
        .post('/api/community', { name: 'c', description: 'd' })
        .expect(201);
      const channel = await db.channel.findFirstOrThrow({
        where: {
          communityId: (community.body as { id: string }).id,
          type: 'TEXT',
        },
      });
      refused(
        await as(owner).post('/api/messages', {
          channelId: channel.id,
          spans: [],
          attachments: [],
          sealed: sealedMessage(key).sealed,
        }),
        403,
        ErrorCode.CHAT_NOT_ENCRYPTED,
      );
      // A group is never encrypted
      const group = await createDm(alice.session, [
        bob.id,
        sessionOf(stranger).sub,
      ]);
      refused(
        await as(alice.session).post('/api/messages/dm', {
          directMessageGroupId: group,
          spans: [],
          attachments: [],
          sealed: sealedMessage(key, alice, { chat: group }).sealed,
        }),
        409,
        ErrorCode.E2EE_PEOPLE_NOT_READY,
      );
      expect(await db.message.count()).toBe(0);
    });

    it('quotes one with the stand-in, and never finds it by search', async () => {
      const message = sealedMessage(key);
      await sendSealed(alice, message.sealed).expect(201);
      await turn(alice, 2);
      const reply = await sendReadable(bob, { replyToId: message.id }).expect(
        201,
      );
      expect(reply.body).toMatchObject({
        replyTo: { spans: [{ text: STAND_IN }] },
      });
      const found = await as(bob.session)
        .get(`/api/messages/search/group/${dm}?q=Semaphore`)
        .expect(200);
      expect(found.body).toEqual([]);
    });

    it('can’t be edited, and takes no text from the database either', async () => {
      const message = sealedMessage(key);
      await sendSealed(alice, message.sealed).expect(201);
      const edit = () =>
        as(alice.session).patch(`/api/messages/${message.id}`, { spans });
      const refusedEdit = async () => {
        const res = await edit();
        refused(res, 403, ErrorCode.CHAT_ENCRYPTED);
        expect(res.body).toMatchObject({
          message: "Encrypted messages can't be edited.",
        });
      };
      await refusedEdit();
      await turn(alice, 2);
      await refusedEdit();

      await expect(
        db.messageSpan.create({
          data: { messageId: message.id, position: 0, type: 'PLAINTEXT' },
        }),
      ).rejects.toThrow();
      for (const data of [
        { searchText: 'x' },
        { linkPreviews: [] as Prisma.InputJsonValue },
        { sealedKeyRef: null },
      ]) {
        await expect(
          db.message.update({ where: { id: message.id }, data }),
        ).rejects.toThrow();
      }
      const readable = await sendReadable().expect(201);
      await expect(
        db.message.update({
          where: { id: (readable.body as { id: string }).id },
          data: {
            searchText: null,
            sealed: Uint8Array.from(message.bytes),
            sealedKeyRef: Uint8Array.from(key.keyRef),
            sealedRevision: 0,
          },
        }),
      ).rejects.toThrow();
    });

    it('keeps a key a message uses, and deletes an unused one after two days', async () => {
      await sendSealed(alice, sealedMessage(key).sealed).expect(201);
      const unused = await sendingKey();
      const recent = await sendingKey();
      const heldByPost = await sendingKey();
      const old = (days: number, ...keys: TestHeader[]) =>
        db.e2eeSendingKey.updateMany({
          where: {
            keyRef: { in: keys.map((k) => Uint8Array.from(k.keyRef)) },
          },
          data: { createdAt: new Date(Date.now() - days * DAY_MS) },
        });
      await old(2.1, key, unused, heldByPost);
      await old(1.9, recent);
      const post = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "E2eeSendingKey"
            WHERE "keyRef" = ${Buffer.from(heldByPost.keyRef)} FOR KEY SHARE`,
      );
      await post.locked;
      await app.get(E2eeKeysService).cleanupE2ee();
      await post.release();

      const left = (await db.e2eeSendingKey.findMany()).map((row) =>
        b64(row.keyRef),
      );
      expect(left.sort()).toEqual(
        [key, recent, heldByPost].map((k) => b64(k.keyRef)).sort(),
      );
    });

    it('keeps a key whose message was stored while the clean-up looked', async () => {
      await db.e2eeSendingKey.updateMany({
        data: { createdAt: new Date(Date.now() - 3 * DAY_MS) },
      });
      const transaction = db.$transaction.bind(db) as (
        work: (tx: Prisma.TransactionClient) => Promise<unknown>,
      ) => Promise<unknown>;
      let stored = false;
      // A message that lands between the clean-up's look and its delete
      const land = async () => {
        if (stored) return;
        stored = true;
        await db.message.create({
          data: {
            directMessageGroupId: dm,
            sealed: Uint8Array.from(sealedMessage(key).bytes),
            sealedKeyRef: Uint8Array.from(key.keyRef),
            sealedRevision: 0,
          },
        });
      };
      jest
        .spyOn(db, '$transaction')
        .mockImplementation(
          (work: (tx: Prisma.TransactionClient) => Promise<unknown>) =>
            transaction((tx) =>
              work(
                new Proxy(tx, {
                  get: (target, name) =>
                    name === '$executeRaw'
                      ? async (...args: Parameters<typeof tx.$executeRaw>) => {
                          await land();
                          return target.$executeRaw(...args);
                        }
                      : (Reflect.get(target, name) as unknown),
                }),
              ),
            ),
        );

      await app.get(E2eeKeysService).cleanupE2ee();
      expect(stored).toBe(true);
      expect(await db.e2eeSendingKey.count()).toBe(1);
    });

    it('serves a deleted account’s lists to the people it wrote with', async () => {
      await sendSealed(alice, sealedMessage(key).sealed).expect(201);
      const lists = async (who: LoginResult) =>
        (await as(who).get(`/api/e2ee/lists?userIds=${alice.id}`).expect(200))
          .body as { userId: string }[];
      await db.user.delete({ where: { id: alice.id } });
      expect((await lists(bob.session)).map((l) => l.userId)).toEqual([
        alice.id,
      ]);
      const other = await loginUser(app, 'stranger', password);
      const strangers = await as(other).get(
        `/api/e2ee/lists?userIds=${alice.id}`,
      );
      expect(strangers.body).toEqual([]);
      // The chat can be read, not written
      await getRecords(bob.session).expect(200);
      expect((await sendReadable(bob)).status).toBe(403);
    });
  });

  describe('every writer, while the chat is on', () => {
    let parent: string;
    let pending: string;

    beforeEach(async () => {
      parent = ((await sendReadable().expect(201)).body as { id: string }).id;
      pending = (
        (await sendReadable(alice, { pendingAttachments: 1 }).expect(201))
          .body as { id: string }
      ).id;
      await turn(alice, 1);
    });

    it('refuses readable content from each', async () => {
      const file = await newFile(alice.id);
      const count = await db.message.count();
      const encrypted = (res: { status: number; body: unknown }) =>
        refused(res, 403, ErrorCode.CHAT_ENCRYPTED);

      encrypted(await sendReadable());
      encrypted(await sendReadable(alice, { replyToId: parent }));
      encrypted(await sendReadable(alice, { attachments: [file] }));
      encrypted(await sendReadable(alice, { pendingAttachments: 1 }));
      encrypted(
        await as(alice.session).patch(`/api/messages/${parent}`, { spans }),
      );
      encrypted(
        await as(alice.session).patch(`/api/messages/${parent}`, {
          attachments: [file],
        }),
      );
      encrypted(
        await as(alice.session).post(`/api/messages/${pending}/attachments`, {
          fileId: file,
        }),
      );
      // A clip from the library, or a capture, goes through the listener
      await expect(
        app.get(ClipMessageListener).handleClipMessageCreate({
          authorId: alice.id,
          fileId: file,
          durationSeconds: 1,
          sizeMB: 1,
          destination: 'dm',
          targetDirectMessageGroupId: dm,
        }),
      ).rejects.toMatchObject({
        response: expect.objectContaining({
          errorCode: ErrorCode.CHAT_ENCRYPTED,
        }) as object,
      });
      const socket = await connect(alice.session);
      for (const [event, payload] of [
        [ClientEvents.SEND_DM, { directMessageGroupId: dm, attachments: [] }],
        [ClientEvents.SEND_THREAD_REPLY, { parentMessageId: parent }],
      ] as const) {
        const ack: unknown = await socket
          .timeout(5000)
          .emitWithAck(event, { ...payload, spans });
        expect(JSON.stringify(ack)).toContain(ErrorCode.CHAT_ENCRYPTED);
      }
      expect(await db.message.count()).toBe(count);
      // Giving up a slot writes nothing readable
      await as(alice.session)
        .post(`/api/messages/${pending}/attachments`, {})
        .expect(201);
      // Incoming webhooks only post to channels (webhooks.service)
    });
  });

  describe('a record against posts under way', () => {
    interface Kind {
      name: string;
      send: () => Promise<unknown>;
    }

    let parent: string;

    beforeEach(async () => {
      parent = ((await sendReadable().expect(201)).body as { id: string }).id;
    });

    const kinds = async (count: number): Promise<Kind[]> => {
      const posts = app.get(MessagePostService);
      const files = async () => {
        const ids = Array.from({ length: count }, () => randomUUID());
        await db.file.createMany({
          data: ids.map((id) => ({
            id,
            filename: 'a.txt',
            mimeType: 'text/plain',
            fileType: 'DOCUMENT' as const,
            size: 1,
            checksum: 'x',
            uploadedById: alice.id,
            resourceType: 'MESSAGE_ATTACHMENT' as const,
            storagePath: `/tmp/${id}`,
          })),
        });
        return () => ids.pop()!;
      };
      const [attached, clipped] = [await files(), await files()];
      const content = (attachments: string[] = []) => ({
        kind: 'readable' as const,
        spans,
        attachments,
      });
      const by = { userId: alice.id };
      return [
        {
          name: 'post',
          send: () =>
            posts.post({
              to: { directMessageGroupId: dm },
              by,
              content: content(),
            }),
        },
        {
          name: 'thread reply',
          send: () =>
            posts.post({
              to: { parentMessageId: parent },
              by,
              content: content(),
            }),
        },
        {
          name: 'attachment',
          send: () =>
            posts.post({
              to: { directMessageGroupId: dm },
              by,
              content: content([attached()]),
            }),
        },
        {
          name: 'clip',
          send: () =>
            app.get(ClipMessageListener).handleClipMessageCreate({
              authorId: alice.id,
              fileId: clipped(),
              durationSeconds: 1,
              sizeMB: 1,
              destination: 'dm',
              targetDirectMessageGroupId: dm,
            }),
        },
      ];
    };

    const errorCodeOf = (error: unknown) =>
      (error as { response?: { errorCode?: string } }).response?.errorCode;

    it('a post under way waits for the record, and is refused', async () => {
      for (const kind of await kinds(1)) {
        const record = hold(
          (tx) =>
            tx.$queryRaw`SELECT 1 FROM "DirectMessageGroup"
              WHERE "id" = ${dm} FOR NO KEY UPDATE`,
        );
        await record.locked;
        const before = (await readableRows()).length;
        const sent = kind.send().then(
          () => 'stored',
          (error) => errorCodeOf(error),
        );
        await waitBlocked(1);
        await record.release((tx) =>
          tx.dmEncryptionChange.create({
            data: {
              directMessageGroupId: dm,
              number: 1n,
              kind: 1,
              userId: alice.id,
              encrypted: true,
              bytes: Uint8Array.from(randomBytes(187)),
              hash: Uint8Array.from(randomBytes(32)),
            },
          }),
        );
        expect([kind.name, await sent]).toEqual([
          kind.name,
          ErrorCode.CHAT_ENCRYPTED,
        ]);
        expect((await readableRows()).length).toBe(before);
        await db.dmEncryptionChange.deleteMany({});
      }
    });

    it('a record waits for a post under way, and comes after it', async () => {
      for (const kind of await kinds(1)) {
        // Holds the post after its DM lock
        const author = hold(
          (tx) =>
            tx.$queryRaw`SELECT 1 FROM "User"
              WHERE "id" = ${alice.id} FOR UPDATE`,
        );
        await author.locked;
        const sent = start(kind.send() as PromiseLike<unknown>);
        await waitingFor('%FROM "User"%FOR KEY SHARE%');
        const record = await nextRecord(alice, 1);
        const stored = start(postRecords(alice, [record.bytes]));
        await waitingFor('%"DirectMessageGroup"%FOR NO KEY UPDATE%');
        expect(await db.dmEncryptionChange.count()).toBe(0);
        await author.release();
        await sent;
        expect([kind.name, (await stored).status]).toEqual([kind.name, 200]);
        const last = (await readableRows()).sort(
          (a, b) => +b.sentAt - +a.sentAt,
        )[0];
        expect(+last.sentAt).toBeLessThanOrEqual(
          +(await newestRow()).createdAt,
        );
        await db.dmEncryptionChange.deleteMany({});
      }
    });

    it('rows that refer to the chat are stored while a record is', async () => {
      // Holds the record after its DM lock
      const person = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "User"
            WHERE "id" = ${alice.id} FOR UPDATE`,
      );
      await person.locked;
      const record = await nextRecord(alice, 1);
      const stored = start(postRecords(alice, [record.bytes]));
      await waitingFor('%FROM "User"%FOR NO KEY UPDATE%');
      // As a notification does: its foreign key takes a key share of the DM
      const inserted = db.$transaction(async (tx) => {
        await tx.$executeRaw`SET LOCAL lock_timeout = '2s'`;
        await tx.message.create({ data: { directMessageGroupId: dm } });
      });
      await expect(inserted).resolves.toBeUndefined();
      await person.release();
      expect((await stored).status).toBe(200);
    });

    it('a record waits for an edit under way', async () => {
      const edit = () =>
        start(
          as(alice.session).patch(`/api/messages/${parent}`, {
            spans: [{ type: 'PLAINTEXT', text: 'edited' }],
          }),
        );
      const message = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Message"
            WHERE "id" = ${parent} FOR NO KEY UPDATE`,
      );
      await message.locked;
      const edited = edit();
      await waitingFor('%"Message"%FOR %UPDATE%');
      const record = await nextRecord(alice, 1);
      const stored = start(postRecords(alice, [record.bytes]));
      await waitingFor('%"DirectMessageGroup"%FOR NO KEY UPDATE%');
      await message.release();
      expect((await edited).status).toBe(200);
      expect((await stored).status).toBe(200);
      refused(await edit(), 403, ErrorCode.CHAT_ENCRYPTED);
    });

    it(`keeps nothing readable of ${POSTS_PER_KIND} posts of each kind after the record`, async () => {
      for (const kind of await kinds(POSTS_PER_KIND)) {
        const record = await nextRecord(alice, 1);
        let recorded: Promise<{ status: number }> | undefined;
        let stored = 0;
        let turnedAway = 0;
        const one = async () => {
          try {
            await kind.send();
            stored++;
          } catch (error) {
            expect(errorCodeOf(error)).toBe(ErrorCode.CHAT_ENCRYPTED);
            turnedAway++;
          }
        };
        // In waves: a record waits for the posts under way, and an unbroken
        // stream of them could keep it waiting
        for (let sent = 0; sent < POSTS_PER_KIND; sent += 8) {
          if (sent === 248) {
            recorded = start(postRecords(alice, [record.bytes]));
          }
          await Promise.all(Array.from({ length: 8 }, one));
        }
        expect((await recorded!).status).toBe(200);
        expect([kind.name, stored + turnedAway]).toEqual([
          kind.name,
          POSTS_PER_KIND,
        ]);
        expect(turnedAway).toBeGreaterThan(0);
        const { createdAt } = await newestRow();
        for (const row of await readableRows()) {
          expect(+row.sentAt).toBeLessThanOrEqual(+createdAt);
        }
        await db.message.deleteMany({ where: { id: { not: parent } } });
        await db.dmEncryptionChange.deleteMany({});
      }
    }, 300_000);

    it('every refused send arrives sealed, once', async () => {
      const posts = app.get(MessagePostService);
      const ids = Array.from({ length: 200 }, () => randomUUID());
      const record = await nextRecord(alice, 1);
      let recorded: Promise<{ status: number }> | undefined;
      const turnedAway: string[] = [];
      for (let next = 0; next < ids.length; next += 8) {
        if (next === 48) {
          recorded = start(postRecords(alice, [record.bytes]));
        }
        await Promise.all(
          ids.slice(next, next + 8).map((id) =>
            posts
              .post({
                to: { directMessageGroupId: dm },
                by: { userId: alice.id },
                content: { kind: 'readable', spans, attachments: [] },
                clientNonce: id,
              })
              .catch(() => turnedAway.push(id)),
          ),
        );
      }
      await recorded;
      const key = await sendingKey();
      for (const id of turnedAway) {
        const { sealed } = sealedMessage(key, alice, { id });
        await sendSealed(alice, sealed).expect(201);
        await sendSealed(alice, sealed).expect(201);
      }
      expect(turnedAway.length).toBeGreaterThan(0);
      expect(
        await db.message.count({ where: { clientNonce: { in: ids } } }),
      ).toBe(ids.length);
      expect(await db.message.count({ where: { sealed: { not: null } } })).toBe(
        turnedAway.length,
      );
    });

    describe('lists', () => {
      let key: TestHeader;

      beforeEach(async () => {
        await turn(alice, 1);
        key = await sendingKey();
      });

      const sealedSend = () =>
        start(sendSealed(alice, sealedMessage(key).sealed));

      it('a sealed message waits for a list change, and sees its new head', async () => {
        const changes: ((tx: Prisma.TransactionClient) => Promise<unknown>)[] =
          [
            // A new entry
            (tx) =>
              tx.e2eeDeviceList.updateMany({
                where: { userId: bob.id },
                data: { head: Uint8Array.from(randomBytes(40)) },
              }),
            // A new generation: the row the post waited for isn't the newest
            async (tx) => {
              const row = await tx.e2eeDeviceList.findFirstOrThrow({
                where: { userId: alice.id },
              });
              await tx.e2eeDeviceList.create({
                data: {
                  ...row,
                  id: randomUUID(),
                  generation: row.generation + 1n,
                  head: Uint8Array.from(randomBytes(40)),
                },
              });
            },
          ];
        const original = await db.e2eeDeviceList.findFirstOrThrow({
          where: { userId: bob.id },
        });
        for (const [index, change] of changes.entries()) {
          const userId = index === 0 ? bob.id : alice.id;
          const list = hold(
            (tx) =>
              tx.$queryRaw`SELECT 1 FROM "E2eeDeviceList"
                WHERE "userId" = ${userId} FOR UPDATE`,
          );
          await list.locked;
          const sent = sealedSend();
          await waitBlocked(1);
          await list.release(change);
          refused(await sent, 409, ErrorCode.E2EE_KEY_STALE);
          await db.e2eeDeviceList.update({
            where: { id: original.id },
            data: { head: Uint8Array.from(original.head) },
          });
        }
        expect(
          await db.message.count({ where: { sealed: { not: null } } }),
        ).toBe(0);
      });

      it('keeps its key while it is being stored', async () => {
        await db.e2eeSendingKey.updateMany({
          data: { createdAt: new Date(Date.now() - 3 * DAY_MS) },
        });
        const message = sealedMessage(key);
        // The post stops at its insert, after it has found the key
        const taken = hold((tx) =>
          tx.message.create({
            data: { id: message.id, directMessageGroupId: dm },
          }),
        );
        await taken.locked;
        const sent = start(sendSealed(alice, message.sealed));
        await waitingFor('%INSERT INTO%"Message"%');
        await app.get(E2eeKeysService).cleanupE2ee();
        expect(await db.e2eeSendingKey.count()).toBe(1);
        await taken.release((tx) =>
          tx.message.delete({ where: { id: message.id } }),
        );
        expect((await sent).status).toBe(201);
      });

      it('a sealed message waits for both accounts’ rows', async () => {
        const account = hold(
          (tx) =>
            tx.$queryRaw`SELECT 1 FROM "User" WHERE "id" = ${bob.id} FOR UPDATE`,
        );
        await account.locked;
        const sent = sealedSend();
        await waitingFor('%FROM "User"%FOR KEY SHARE%');
        await account.release();
        expect((await sent).status).toBe(201);
      });

      it('takes no sealed message for an account deleted while it waits', async () => {
        const account = hold(
          (tx) =>
            tx.$queryRaw`SELECT 1 FROM "User" WHERE "id" = ${bob.id} FOR UPDATE`,
        );
        await account.locked;
        const sent = sealedSend();
        await waitingFor('%FROM "User"%FOR KEY SHARE%');
        await account.release((tx) =>
          tx.user.delete({ where: { id: bob.id } }),
        );
        refused(await sent, 409, ErrorCode.E2EE_PEOPLE_NOT_READY);
        expect(
          await db.message.count({ where: { sealed: { not: null } } }),
        ).toBe(0);
      });

      it('a list change waits for a sealed message under way', async () => {
        const keyRow = hold(
          (tx) => tx.$queryRaw`SELECT 1 FROM "E2eeSendingKey" FOR UPDATE`,
        );
        await keyRow.locked;
        const sent = sealedSend();
        await waitBlocked(1);
        bob.list.add(bob.device, createDevice(), 2);
        const added = start(
          as(bob.session).post(`/api/e2ee/lists/${bob.id}/entries`, {
            generation,
            from: 2,
            entries: [b64(bob.list.build().entries[1])],
          }),
        );
        await waitBlocked(2);
        await keyRow.release();
        expect((await sent).status).toBe(201);
        expect((await added).status).toBe(200);
      });
    });
  });

  describe('sealed edits', () => {
    let key: TestHeader;

    async function openChat() {
      await turn(alice, 1);
      key = await sendingKey();
      return key;
    }

    async function postSealed(over: Parameters<typeof sealedMessage>[2] = {}) {
      const message = sealedMessage(key, alice, over);
      const res = await sendSealed(alice, message.sealed).expect(201);
      return { message, res };
    }

    const editSealed = (
      who: Person,
      id: string,
      sealed: string,
      over: object = {},
    ) => as(who.session).patch(`/api/messages/${id}`, { sealed, ...over });

    it('edits a sealed message, tells the chat, and leaves readable data untouched', async () => {
      const toBob = await connect(bob.session);
      await toBob.timeout(5000).emitWithAck(ClientEvents.SUBSCRIBE_ALL);
      const heard = nextEvent<{
        message: {
          id: string;
          sealed: string;
          revision: number;
          editedAt: string;
        };
      }>(toBob, ServerEvents.UPDATE_MESSAGE);
      await openChat();
      const { message } = await postSealed();
      const queue = app.get<Queue>(getQueueToken(LINK_PREVIEWS_QUEUE));
      const added = jest.spyOn(queue, 'add');
      const edited = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });

      const res = await editSealed(alice, message.id, edited.sealed).expect(
        200,
      );
      const body = res.body as {
        id: string;
        sealed: string;
        revision: number;
        editedAt: string | null;
      };
      expect(body).toMatchObject({
        id: message.id,
        sealed: edited.sealed,
        revision: 1,
        spans: [{ type: 'PLAINTEXT', text: STAND_IN }],
        editedAt: expect.any(String) as string,
      });
      const row = await db.message.findUniqueOrThrow({
        where: { id: message.id },
        include: { spans: true },
      });
      expect(row).toMatchObject({
        sealedRevision: 1,
        searchText: null,
        linkPreviews: null,
        spans: [],
      });
      expect(b64(row.sealed!)).toBe(edited.sealed);
      expect(row.editedAt).not.toBeNull();
      const event = await heard;
      expect(event.message).toMatchObject({
        id: message.id,
        sealed: edited.sealed,
        revision: 1,
        editedAt: expect.any(String) as string,
      });
      expect(added).not.toHaveBeenCalled();
    });

    it('answers another revision with the stored one, and another message, chat or author as damaged', async () => {
      await openChat();
      const { message } = await postSealed();
      const otherRevisions = [
        sealedMessage(key, alice, { id: message.id, revision: 2 }),
        sealedMessage(key, alice, { id: message.id, revision: 0 }),
      ];
      // The last one has other bytes at the stored revision: not identical
      const storedBytes = Uint8Array.from(message.bytes);
      expect(e2ee.equal(storedBytes, otherRevisions[1].bytes)).toBe(false);
      for (const candidate of otherRevisions) {
        const res = await editSealed(alice, message.id, candidate.sealed);
        refused(res, 409, ErrorCode.E2EE_REVISION_STALE);
        expect(res.body).toMatchObject({
          sealed: message.sealed,
          revision: 0,
        });
      }
      for (const candidate of [
        sealedMessage(key, alice, { id: randomUUID(), revision: 1 }),
        sealedMessage(key, alice, {
          id: message.id,
          revision: 1,
          chat: randomUUID(),
        }),
        sealedMessage(key, alice, {
          id: message.id,
          revision: 1,
          author: bob.id,
        }),
      ]) {
        const res = await editSealed(alice, message.id, candidate.sealed);
        refused(res, 400, ErrorCode.BAD_REQUEST);
      }
      const row = await db.message.findUniqueOrThrow({
        where: { id: message.id },
      });
      expect(b64(row.sealed!)).toBe(message.sealed);
      expect(row.sealedRevision).toBe(0);
    });

    it('accepts a repeated identical edit and keeps the stored one', async () => {
      await openChat();
      const { message, res: posted } = await postSealed();
      const same = await editSealed(alice, message.id, message.sealed).expect(
        200,
      );
      expect(same.body).toEqual(posted.body);

      const edited = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });
      const first = await editSealed(alice, message.id, edited.sealed).expect(
        200,
      );
      const again = await editSealed(alice, message.id, edited.sealed).expect(
        200,
      );
      expect(again.body).toEqual(first.body);
      expect(again.body).toMatchObject({
        sealed: edited.sealed,
        revision: 1,
      });
      const row = await db.message.findUniqueOrThrow({
        where: { id: message.id },
      });
      expect(b64(row.sealed!)).toBe(edited.sealed);
      expect(row.sealedRevision).toBe(1);
    });

    it('announces an edit once, however often it is repeated', async () => {
      await openChat();
      const { message } = await postSealed();
      const toBob = await connect(bob.session);
      await toBob.timeout(5000).emitWithAck(ClientEvents.SUBSCRIBE_ALL);
      const revisions: number[] = [];
      const last = new Promise<void>((resolve) => {
        toBob.on(
          ServerEvents.UPDATE_MESSAGE,
          (event: { message: { revision: number } }) => {
            revisions.push(event.message.revision);
            if (event.message.revision === 2) resolve();
          },
        );
      });
      const first = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });
      for (let i = 0; i < 3; i++) {
        await editSealed(alice, message.id, first.sealed).expect(200);
      }
      // A second edit marks the end: events arrive in the order sent
      const second = sealedMessage(key, alice, {
        id: message.id,
        revision: 2,
      });
      await editSealed(alice, message.id, second.sealed).expect(200);
      await last;
      expect(revisions).toEqual([1, 2]);
    });

    it('refuses a sealed edit whose key, signature, session or bytes do not pass', async () => {
      await openChat();
      const { message } = await postSealed();
      const good = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });
      const editedBytes = e2ee.base64UrlToBytes(good.sealed)!;
      const newer = Uint8Array.from(editedBytes);
      newer[0] = 2;
      const reactions = Uint8Array.from(editedBytes);
      reactions[1] = 2;

      refused(
        await editSealed(
          alice,
          message.id,
          sealedMessage({ ...key, keyRef: randomBytes(32) }, alice, {
            id: message.id,
            revision: 1,
          }).sealed,
        ),
        409,
        ErrorCode.E2EE_KEY_STALE,
      );
      const bobs = await sendingKey(bob);
      refused(
        await editSealed(
          alice,
          message.id,
          sealedMessage(bobs, alice, {
            id: message.id,
            revision: 1,
          }).sealed,
        ),
        409,
        ErrorCode.E2EE_KEY_STALE,
      );
      refused(
        await editSealed(
          alice,
          message.id,
          sealedMessage(key, alice, {
            id: message.id,
            revision: 1,
            signer: createDevice(),
          }).sealed,
        ),
        400,
        ErrorCode.BAD_REQUEST,
      );
      refused(
        await editSealed(alice, message.id, b64(newer)),
        400,
        ErrorCode.BAD_REQUEST,
      );
      refused(
        await editSealed(alice, message.id, b64(reactions)),
        400,
        ErrorCode.BAD_REQUEST,
      );
      refused(
        await editSealed(
          alice,
          message.id,
          sealedMessage(key, alice, {
            id: message.id,
            revision: 1,
            size: 300,
          }).sealed,
        ),
        400,
        ErrorCode.BAD_REQUEST,
      );
      const bare = await loginUser(app, 'alice', password);
      const wrongSession = await as(bare).patch(`/api/messages/${message.id}`, {
        sealed: good.sealed,
      });
      refused(wrongSession, 400, ErrorCode.E2EE_SESSION_NOT_ON_DEVICE);
      expect(wrongSession.body).toMatchObject({
        message: 'The session does not stand on a device of the caller list',
      });

      const movedKey = await db.e2eeSendingKey.updateMany({
        where: { keyRef: Uint8Array.from(key.keyRef) },
        data: {
          directMessageGroupId: (
            await db.directMessageGroup.create({ data: {} })
          ).id,
        },
      });
      expect(movedKey.count).toBe(1);
      refused(
        await editSealed(alice, message.id, good.sealed),
        409,
        ErrorCode.E2EE_KEY_STALE,
      );
      await db.e2eeSendingKey.updateMany({
        where: { keyRef: Uint8Array.from(key.keyRef) },
        data: { directMessageGroupId: dm },
      });

      await turn(bob, 1);
      const stale = await editSealed(alice, message.id, good.sealed);
      refused(stale, 409, ErrorCode.E2EE_KEY_STALE);
      expect(stale.body).toMatchObject({ recordNumber: 2 });

      key = await sendingKey();
      const second = createDevice();
      bob.list.add(bob.device, second, 2);
      await as(bob.session)
        .post(`/api/e2ee/lists/${bob.id}/entries`, {
          generation,
          from: 2,
          entries: [b64(bob.list.build().entries[1])],
        })
        .expect(200);
      const listStale = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });
      refused(
        await editSealed(alice, message.id, listStale.sealed),
        409,
        ErrorCode.E2EE_KEY_STALE,
      );
      key = await sendingKey();
      const final = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });
      await editSealed(alice, message.id, final.sealed).expect(200);
    });

    it('takes a sealed edit after the chat was turned off, with a new key', async () => {
      await openChat();
      const { message } = await postSealed();
      await turn(alice, 2);
      const oldKeyEdit = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });
      refused(
        await editSealed(alice, message.id, oldKeyEdit.sealed),
        409,
        ErrorCode.E2EE_KEY_STALE,
      );
      key = await sendingKey();
      const edited = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });
      const res = await editSealed(alice, message.id, edited.sealed).expect(
        200,
      );
      expect(res.body).toMatchObject({ sealed: edited.sealed, revision: 1 });
    });

    it('refuses edits across the encrypted and readable kinds', async () => {
      const readable = await sendReadable().expect(201);
      await openChat();
      const readableId = idOf(readable.body);
      const sealedForReadable = sealedMessage(key, alice, {
        id: readableId,
        revision: 1,
      });
      refused(
        await editSealed(alice, readableId, sealedForReadable.sealed),
        403,
        ErrorCode.CHAT_NOT_ENCRYPTED,
      );

      const { message } = await postSealed();
      const readableEdit = await as(alice.session).patch(
        `/api/messages/${message.id}`,
        { spans },
      );
      refused(readableEdit, 403, ErrorCode.CHAT_ENCRYPTED);
      expect(readableEdit.body).toMatchObject({
        message: "Encrypted messages can't be edited.",
      });
      const good = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });
      for (const over of [{ spans }, { pendingAttachments: 1 }]) {
        const res = await editSealed(alice, message.id, good.sealed, over);
        expect(res.status).toBe(400);
      }
      refused(
        await editSealed(alice, message.id, good.sealed, {
          attachments: [randomUUID()],
        }),
        403,
        ErrorCode.FILE_NOT_OWNED,
      );

      await turn(alice, 2);
      const afterOff = await as(alice.session).patch(
        `/api/messages/${message.id}`,
        { spans },
      );
      refused(afterOff, 403, ErrorCode.CHAT_ENCRYPTED);
      expect(afterOff.body).toMatchObject({
        message: "Encrypted messages can't be edited.",
      });
    });

    it('refuses another person’s sealed edit', async () => {
      await openChat();
      const { message } = await postSealed();
      const bobs = await sendingKey(bob);
      const edit = sealedMessage(bobs, bob, {
        id: message.id,
        revision: 1,
      });
      const res = await editSealed(bob, message.id, edit.sealed);
      expect(res.status).toBe(403);
      expect(res.body).toMatchObject({
        message: 'Only the author can modify this message',
      });
    });

    it('lets two edits of one revision race: one wins, the other gets the stored one', async () => {
      await openChat();
      const { message } = await postSealed();
      const first = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });
      const second = sealedMessage(key, alice, {
        id: message.id,
        revision: 1,
      });
      const [a, b] = await Promise.all([
        editSealed(alice, message.id, first.sealed),
        editSealed(alice, message.id, second.sealed),
      ]);
      expect([a.status, b.status].sort()).toEqual([200, 409]);
      const winner = a.status === 200 ? a : b;
      const loser = a.status === 409 ? a : b;
      refused(loser, 409, ErrorCode.E2EE_REVISION_STALE);
      const winnerBody = winner.body as { sealed: string };
      expect(loser.body).toMatchObject({
        sealed: winnerBody.sealed,
        revision: 1,
      });
      const row = await db.message.findUniqueOrThrow({
        where: { id: message.id },
      });
      expect(b64(row.sealed!)).toBe(winnerBody.sealed);
      expect(row.sealedRevision).toBe(1);
    });

    it('a record under way refuses a readable edit that waited for the DM row', async () => {
      const readable = await sendReadable().expect(201);
      const id = idOf(readable.body);
      const record = await nextRecord(alice, 1);
      const held = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "DirectMessageGroup"
            WHERE "id" = ${dm} FOR NO KEY UPDATE`,
      );
      await held.locked;
      const edited = start(
        as(alice.session).patch(`/api/messages/${id}`, { spans }),
      );
      await waitBlocked(1);
      await held.release((tx) =>
        tx.dmEncryptionChange.create({
          data: {
            directMessageGroupId: dm,
            number: BigInt(record.number),
            kind: 1,
            userId: alice.id,
            encrypted: true,
            bytes: Uint8Array.from(record.bytes),
            hash: Uint8Array.from(record.hash),
          },
        }),
      );
      refused(await edited, 403, ErrorCode.CHAT_ENCRYPTED);
      const row = await db.message.findUniqueOrThrow({
        where: { id },
        include: { spans: true },
      });
      expect(row.editedAt).toBeNull();
      expect(row.spans[0].text).toBe('readable words');
    });

    it('an edit under way holds the DM row until it commits, before the record', async () => {
      const readable = await sendReadable().expect(201);
      const id = idOf(readable.body);
      const message = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Message"
            WHERE "id" = ${id} FOR NO KEY UPDATE`,
      );
      await message.locked;
      const edited = start(
        as(alice.session).patch(`/api/messages/${id}`, { spans }),
      );
      await waitingFor('%"Message"%FOR %UPDATE%');
      const record = await nextRecord(alice, 1);
      const stored = start(postRecords(alice, [record.bytes]));
      await waitingFor('%"DirectMessageGroup"%FOR NO KEY UPDATE%');
      await message.release();
      expect((await edited).status).toBe(200);
      expect((await stored).status).toBe(200);
      const row = await db.message.findUniqueOrThrow({
        where: { id },
        select: { editedAt: true },
      });
      const newest = await newestRow();
      expect(+row.editedAt!).toBeLessThanOrEqual(+newest.createdAt);
    });

    it('a record under way refuses a sealed edit that waited for the DM row', async () => {
      await openChat();
      const { message } = await postSealed();
      const record = await nextRecord(alice, 2);
      const held = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "DirectMessageGroup"
            WHERE "id" = ${dm} FOR NO KEY UPDATE`,
      );
      await held.locked;
      const edited = start(
        editSealed(
          alice,
          message.id,
          sealedMessage(key, alice, { id: message.id, revision: 1 }).sealed,
        ),
      );
      try {
        await waitingFor('%"DirectMessageGroup"%FOR %SHARE%');
      } finally {
        await held.release((tx) =>
          tx.dmEncryptionChange.create({
            data: {
              directMessageGroupId: dm,
              number: BigInt(record.number),
              kind: 2,
              userId: alice.id,
              encrypted: false,
              bytes: Uint8Array.from(record.bytes),
              hash: Uint8Array.from(record.hash),
            },
          }),
        );
      }
      // The key was made before this record
      refused(await edited, 409, ErrorCode.E2EE_KEY_STALE);
      const row = await db.message.findUniqueOrThrow({
        where: { id: message.id },
      });
      expect(row.sealedRevision).toBe(0);
    });

    it('a sealed edit under way holds the DM row until it commits, before the record', async () => {
      await openChat();
      const { message } = await postSealed();
      const row = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Message"
            WHERE "id" = ${message.id} FOR NO KEY UPDATE`,
      );
      await row.locked;
      const edit = sealedMessage(key, alice, { id: message.id, revision: 1 });
      const edited = start(editSealed(alice, message.id, edit.sealed));
      let stored: Promise<{ status: number }>;
      try {
        await waitingFor('%"Message"%FOR %UPDATE%');
        const record = await nextRecord(alice, 2);
        stored = start(postRecords(alice, [record.bytes]));
        await waitingFor('%"DirectMessageGroup"%FOR NO KEY UPDATE%');
      } finally {
        await row.release();
      }
      expect((await edited).status).toBe(200);
      expect((await stored).status).toBe(200);
      const after = await db.message.findUniqueOrThrow({
        where: { id: message.id },
      });
      expect(after.sealedRevision).toBe(1);
      expect(+after.editedAt!).toBeLessThanOrEqual(
        +(await newestRow()).createdAt,
      );
    });

    it('answers 404 when an edit meets a delete of the same message', async () => {
      const readable = await sendReadable().expect(201);
      const id = idOf(readable.body);
      const held = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Message"
            WHERE "id" = ${id} FOR UPDATE`,
      );
      await held.locked;
      const edited = start(
        as(alice.session).patch(`/api/messages/${id}`, { spans }),
      );
      await waitBlocked(1);
      await held.release((tx) => tx.message.delete({ where: { id } }));
      expect((await edited).status).toBe(404);

      await openChat();
      const { message } = await postSealed();
      const sealedHeld = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Message"
            WHERE "id" = ${message.id} FOR UPDATE`,
      );
      await sealedHeld.locked;
      const sealedEdit = start(
        editSealed(
          alice,
          message.id,
          sealedMessage(key, alice, {
            id: message.id,
            revision: 1,
          }).sealed,
        ),
      );
      await waitBlocked(1);
      await sealedHeld.release((tx) =>
        tx.message.delete({ where: { id: message.id } }),
      );
      expect((await sealedEdit).status).toBe(404);
    });
  });

  describe('readable content in an encrypted chat', () => {
    it('refuses a readable reaction and leaves taking one away allowed', async () => {
      const message = await sendReadable(alice).expect(201);
      const id = idOf(message.body);
      await as(bob.session)
        .post('/api/messages/reactions', { messageId: id, emoji: '👍' })
        .expect(201);
      await turn(alice, 1);
      const before = await db.messageReaction.count({
        where: { messageId: id },
      });

      refused(
        await as(alice.session).post('/api/messages/reactions', {
          messageId: id,
          emoji: '🎉',
        }),
        403,
        ErrorCode.CHAT_ENCRYPTED,
      );
      expect(await db.messageReaction.count({ where: { messageId: id } })).toBe(
        before,
      );

      const socket = await connect(alice.session);
      const exception = nextEvent<unknown>(socket, 'exception');
      socket.emit(ClientEvents.ADD_REACTION, { messageId: id, emoji: '😀' });
      expect(JSON.stringify(await exception)).toContain(
        ErrorCode.CHAT_ENCRYPTED,
      );
      expect(await db.messageReaction.count({ where: { messageId: id } })).toBe(
        before,
      );

      await as(bob.session)
        .delete('/api/messages/reactions')
        .send({ messageId: id, emoji: '👍' })
        .expect(200);
      expect(await db.messageReaction.count({ where: { messageId: id } })).toBe(
        0,
      );

      const key = await sendingKey();
      const sealed = sealedMessage(key);
      await sendSealed(alice, sealed.sealed).expect(201);
      refused(
        await as(alice.session).post('/api/messages/reactions', {
          messageId: sealed.id,
          emoji: '👍',
        }),
        403,
        ErrorCode.CHAT_ENCRYPTED,
      );
    });

    it('refuses a reaction while the record that turns the chat on is stored', async () => {
      const message = await sendReadable(alice).expect(201);
      const id = idOf(message.body);
      const record = await nextRecord(alice, 1);
      const held = hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "DirectMessageGroup"
            WHERE "id" = ${dm} FOR NO KEY UPDATE`,
      );
      await held.locked;
      const reacted = start(
        as(alice.session).post('/api/messages/reactions', {
          messageId: id,
          emoji: '👍',
        }),
      );
      await waitBlocked(1);
      await held.release((tx) =>
        tx.dmEncryptionChange.create({
          data: {
            directMessageGroupId: dm,
            number: BigInt(record.number),
            kind: 1,
            userId: alice.id,
            encrypted: true,
            bytes: Uint8Array.from(record.bytes),
            hash: Uint8Array.from(record.hash),
          },
        }),
      );
      refused(await reacted, 403, ErrorCode.CHAT_ENCRYPTED);
      expect(await db.messageReaction.count({ where: { messageId: id } })).toBe(
        0,
      );
    });

    it('refuses a webhook message into the DM while it is encrypted', async () => {
      await turn(alice, 1);
      await expect(
        app.get(MessagePostService).post({
          to: { directMessageGroupId: dm },
          by: { webhookId: randomUUID() },
          content: { kind: 'readable', spans, attachments: [] },
        }),
      ).rejects.toMatchObject({
        response: expect.objectContaining({
          errorCode: ErrorCode.CHAT_ENCRYPTED,
        }) as object,
      });
      expect(
        await db.message.count({ where: { webhookId: { not: null } } }),
      ).toBe(0);
    });
  });

  describe('sealed message pages', () => {
    type SealedPage = {
      messages: Array<
        Record<string, unknown> & {
          id: string;
          sentAt: string;
          sealed: string;
        }
      >;
      continuationToken?: string;
    };
    const getSealed = (who: LoginResult, dmId: string = dm, query = '') =>
      as(who).get(`/api/direct-messages/${dmId}/sealed${query}`);
    // The page is the route's answer, read once as its DTO shape.
    const sealedPage = async (who: LoginResult, query = '') =>
      (await getSealed(who, dm, query).expect(200)).body as SealedPage;

    it('answers an empty page and refuses a non-member', async () => {
      expect(await sealedPage(alice.session)).toEqual({
        messages: [],
      });
      expect((await getSealed(stranger).expect(403)).body).toMatchObject({
        errorCode: ErrorCode.FORBIDDEN,
      });
    });

    it('pages sealed messages newest first with only the fields the app needs', async () => {
      await turn(alice, 1);
      const key = await sendingKey();
      const first = sealedMessage(key);
      await sendSealed(alice, first.sealed).expect(201);
      const second = sealedMessage(key);
      await sendSealed(alice, second.sealed, {
        replyToId: first.id,
      }).expect(201);
      const edit = sealedMessage(key, alice, {
        id: second.id,
        revision: 1,
      });
      await as(alice.session)
        .patch(`/api/messages/${second.id}`, { sealed: edit.sealed })
        .expect(200);

      const res = await sealedPage(bob.session);
      const messages = res.messages;
      expect(messages.map((m) => m.id)).toEqual([second.id, first.id]);
      expect(Object.keys(messages[0]).sort()).toEqual([
        'authorId',
        'editedAt',
        'id',
        'replyToId',
        'revision',
        'sealed',
        'sentAt',
      ]);
      expect(messages[0]).toMatchObject({
        authorId: alice.id,
        sealed: edit.sealed,
        revision: 1,
        replyToId: first.id,
        editedAt: expect.any(String) as string,
      });
      expect(messages[1]).toMatchObject({
        sealed: first.sealed,
        revision: 0,
        replyToId: null,
        editedAt: null,
      });
      expect(res.continuationToken).toBeUndefined();
      expect((await getSealed(stranger).expect(403)).status).toBe(403);
    });

    it('limits a page to 500 messages and follows the cursor', async () => {
      const secret = Buffer.from([1, 2, 3]);
      await db.message.createMany({
        data: Array.from({ length: 505 }, (_, i) => ({
          directMessageGroupId: dm,
          authorId: alice.id,
          sentAt: new Date(Date.UTC(2026, 0, 1, 0, 0, i)),
          sealed: secret,
          sealedKeyRef: Buffer.alloc(32, 1),
          sealedRevision: 0,
        })),
      });
      const first = await sealedPage(alice.session, '?limit=500');
      expect(first.messages).toHaveLength(500);
      expect(first.continuationToken).toEqual(expect.any(String) as string);
      const second = await sealedPage(
        alice.session,
        `?limit=500&before=${encodeURIComponent(first.continuationToken!)}`,
      );
      expect(second.messages).toHaveLength(5);
      expect(second.continuationToken).toBeUndefined();
      const all = [...first.messages, ...second.messages];
      expect(new Set(all.map((m) => m.sentAt)).size).toBe(505);
      expect(
        (await sealedPage(alice.session, '?limit=1000')).messages,
      ).toHaveLength(500);
      expect(await sealedPage(alice.session, '?before=bogus')).toEqual({
        messages: [],
      });
    });

    it('limits a page to 1 MiB of sealed bytes and follows the cursor', async () => {
      const one = Buffer.alloc(49_091, 7);
      await db.message.createMany({
        data: Array.from({ length: 23 }, (_, i) => ({
          directMessageGroupId: dm,
          authorId: alice.id,
          sentAt: new Date(Date.UTC(2026, 0, 1, 0, 0, i)),
          sealed: one,
          sealedKeyRef: Buffer.alloc(32, 2),
          sealedRevision: 0,
        })),
      });
      const read = jest.spyOn(db.message, 'findMany');
      const first = await sealedPage(alice.session);
      expect(first.messages).toHaveLength(21);
      // Only the bytes of what fits the page are read
      expect(read.mock.calls.at(-1)![0]).toMatchObject({
        where: {
          id: { in: first.messages.map((m) => m.id) },
        },
      });
      const bytes = first.messages.reduce(
        (sum, m) => sum + Buffer.from(m.sealed, 'base64url').length,
        0,
      );
      expect(bytes).toBeLessThanOrEqual(1024 * 1024);
      expect(bytes).toBeGreaterThan(0);
      expect(first.continuationToken).toEqual(expect.any(String) as string);
      const second = await sealedPage(
        alice.session,
        `?before=${encodeURIComponent(first.continuationToken!)}`,
      );
      expect(second.messages).toHaveLength(2);
      expect(second.continuationToken).toBeUndefined();
    });

    it('reads a DM with 50,000 messages and few sealed through the partial index', async () => {
      for (let batch = 0; batch < 10; batch++) {
        await db.message.createMany({
          data: Array.from({ length: 5000 }, (_, i) => ({
            directMessageGroupId: dm,
            authorId: alice.id,
            sentAt: new Date(Date.UTC(2025, 0, 1, 0, 0, batch * 5000 + i)),
          })),
        });
      }
      await db.message.createMany({
        data: Array.from({ length: 3 }, (_, i) => ({
          directMessageGroupId: dm,
          authorId: alice.id,
          sentAt: new Date(Date.UTC(2026, 0, 1, 0, 0, i)),
          sealed: Buffer.from([1, 2, 3]),
          sealedKeyRef: Buffer.alloc(32, 3),
          sealedRevision: 0,
        })),
      });
      await db.$executeRawUnsafe('ANALYZE "Message"');
      type Node = {
        'Relation Name'?: string;
        'Index Name'?: string;
        'Actual Rows': number;
        'Actual Loops': number;
        'Rows Removed by Filter'?: number;
        Plans?: Node[];
      };
      const walk = (node: Node): Node[] => [
        node,
        ...(node.Plans ?? []).flatMap(walk),
      ];
      const newest = await db.message.findFirstOrThrow({
        where: { directMessageGroupId: dm, sealed: { not: null } },
        orderBy: { sentAt: 'desc' },
        select: { sentAt: true, id: true },
      });
      // The service's own query, for a first page and after a cursor
      for (const key of [undefined, newest]) {
        const [{ 'QUERY PLAN': plan }] = await db.$queryRaw<
          { 'QUERY PLAN': { Plan: Node }[] }[]
        >(
          Prisma.sql`EXPLAIN (ANALYZE, FORMAT JSON)
            ${sealedPageQuery(dm, key, 500)}`,
        );
        const scans = walk(plan[0].Plan).filter(
          (node) => node['Relation Name'] === 'Message',
        );
        expect(scans.map((s) => s['Index Name'])).toEqual([
          'Message_sealed_dm_sentAt_idx',
        ]);
        const read = scans.reduce(
          (sum, s) =>
            sum +
            (s['Actual Rows'] + (s['Rows Removed by Filter'] ?? 0)) *
              s['Actual Loops'],
          0,
        );
        expect(Math.round(read)).toBeLessThanOrEqual(5);
      }
    }, 60_000);
  });

  it('never stores a known sentence from a sealed message, edit or reply in database, Redis or logs', async () => {
    const marker = `known sentence marker ${randomUUID().slice(0, 8)}`;
    const markerBytes = Buffer.from(marker, 'utf8');
    const utf16le = Buffer.from(marker, 'utf16le');
    const utf16be = Buffer.from(utf16le).swap16();
    const needles = [
      markerBytes,
      Buffer.from(markerBytes.toString('base64'), 'utf8'),
      Buffer.from(markerBytes.toString('base64').replace(/=+$/, ''), 'utf8'),
      Buffer.from(markerBytes.toString('base64url'), 'utf8'),
      utf16le,
      utf16be,
      Buffer.from(utf16le.toString('base64'), 'utf8'),
    ];
    const contains = (bytes: Buffer) =>
      needles.some((needle) => needle.length > 0 && bytes.indexOf(needle) >= 0);

    const scanDb = async () => {
      const columns = await db.$queryRaw<
        { table_name: string; column_name: string }[]
      >`
        SELECT table_name, column_name
        FROM information_schema.columns
        WHERE table_schema = 'public'
          AND data_type IN ('text', 'character varying', 'character', 'bytea')
      `;
      const hits: string[] = [];
      for (const column of columns) {
        const rows = await db.$queryRawUnsafe<Record<string, unknown>[]>(
          `SELECT "${column.column_name}" AS value FROM "${column.table_name}" WHERE "${column.column_name}" IS NOT NULL`,
        );
        for (const row of rows) {
          const value = row.value;
          const bytes = Buffer.isBuffer(value)
            ? value
            : Buffer.from(String(value), 'utf8');
          if (contains(bytes)) {
            hits.push(`${column.table_name}.${column.column_name}`);
            break;
          }
        }
      }
      return hits;
    };

    const redis = app.get<Redis>(REDIS_CLIENT);
    const scanRedis = async () => {
      const hits: string[] = [];
      for (const key of await redis.keys('*')) {
        const values = [Buffer.from(key, 'utf8')];
        const type = await redis.type(key);
        if (type === 'string') {
          values.push(Buffer.from((await redis.get(key)) ?? '', 'utf8'));
        } else if (type === 'list') {
          for (const value of await redis.lrange(key, 0, -1)) {
            values.push(Buffer.from(value, 'utf8'));
          }
        } else if (type === 'hash') {
          for (const [field, value] of Object.entries(
            await redis.hgetall(key),
          )) {
            values.push(Buffer.from(field, 'utf8'));
            values.push(Buffer.from(value, 'utf8'));
          }
        } else if (type === 'set') {
          for (const value of await redis.smembers(key)) {
            values.push(Buffer.from(value, 'utf8'));
          }
        } else if (type === 'zset') {
          for (const value of await redis.zrange(key, '0', '-1')) {
            values.push(Buffer.from(value, 'utf8'));
          }
        } else if (type === 'stream') {
          values.push(
            Buffer.from(
              JSON.stringify(await redis.xrange(key, '-', '+')),
              'utf8',
            ),
          );
        }
        if (values.some(contains)) hits.push(key);
      }
      return hits;
    };
    const scanLogs = () =>
      contains(Buffer.from(logger.dump(), 'utf8')) ? ['logs'] : [];

    await turn(alice, 1);
    const key = await sendingKey();
    const toBob = await connect(bob.session);
    await toBob.timeout(5000).emitWithAck(ClientEvents.SUBSCRIBE_ALL);

    const firstId = randomUUID();
    const firstBytes = createSealedMessage({
      id: firstId,
      dm,
      user: alice.id,
      writer: alice.device,
      header: key,
      revision: 0,
      body: { spans: [{ type: 'PLAINTEXT', text: marker }] },
    });
    expect(Buffer.from(firstBytes).includes(markerBytes)).toBe(false);
    const firstNotification = nextEvent<unknown>(
      toBob,
      ServerEvents.NEW_NOTIFICATION,
    );
    await sendSealed(alice, b64(firstBytes)).expect(201);
    await firstNotification;

    const editBytes = createSealedMessage({
      id: firstId,
      dm,
      user: alice.id,
      writer: alice.device,
      header: key,
      revision: 1,
      body: { spans: [{ type: 'PLAINTEXT', text: marker }] },
    });
    await as(alice.session)
      .patch(`/api/messages/${firstId}`, { sealed: b64(editBytes) })
      .expect(200);

    const replyId = randomUUID();
    const replyBytes = createSealedMessage({
      id: replyId,
      dm,
      user: alice.id,
      writer: alice.device,
      header: key,
      revision: 0,
      body: {
        spans: [{ type: 'PLAINTEXT', text: marker }],
        replyTo: firstId,
      },
    });
    const replyNotification = nextEvent<unknown>(
      toBob,
      ServerEvents.NEW_NOTIFICATION,
    );
    await sendSealed(alice, b64(replyBytes), {
      replyToId: firstId,
    }).expect(201);
    await replyNotification;

    expect(await scanDb()).toEqual([]);
    expect(await scanRedis()).toEqual([]);
    expect(scanLogs()).toEqual([]);

    const controlDm = await createDm(owner, [sessionOf(stranger).sub]);
    await as(owner)
      .post('/api/messages/dm', {
        directMessageGroupId: controlDm,
        spans: [{ type: 'PLAINTEXT', text: marker }],
        attachments: [],
      })
      .expect(201);
    const found = await scanDb();
    expect(found.some((hit) => hit.startsWith('Message'))).toBe(true);
  }, 60_000);
});
