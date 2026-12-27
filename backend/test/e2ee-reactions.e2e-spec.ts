import { randomBytes, randomUUID } from 'crypto';
import type Redis from 'ioredis';
import * as request from 'supertest';
import { io, Socket } from 'socket.io-client';
import { ClientEvents, ErrorCode, ServerEvents } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { E2eeKeysService } from '@/e2ee/e2ee-keys.service';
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
  createSealedReaction,
  TestListBuilder,
  type TestDevice,
  type TestHeader,
} from './helpers/e2ee-list';

const password = 'Password123!';
const DAY_MS = 24 * 60 * 60 * 1000;

interface Person {
  id: string;
  session: LoginResult;
  device: TestDevice;
  list: TestListBuilder;
}

describe('Encrypted DMs: sealed reactions (e2e)', () => {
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
      put: (path: string, body: object = {}) =>
        http().put(path).set('Authorization', auth).send(body),
      patch: (path: string, body: object = {}) =>
        http().patch(path).set('Authorization', auth).send(body),
      delete: (path: string) => http().delete(path).set('Authorization', auth),
    };
  };
  const start = <T>(work: PromiseLike<T>) =>
    Promise.resolve(work.then((r) => r));
  const sessionOf = (who: LoginResult) =>
    JSON.parse(
      Buffer.from(who.accessToken.split('.')[1], 'base64url').toString('utf8'),
    ) as { sub: string; sid: string };
  const setting = (encryptedDms: boolean) =>
    as(owner).patch('/api/instance/settings', { encryptedDms }).expect(200);

  const register = (who: LoginResult, device: TestDevice) => {
    const { sub, sid } = sessionOf(who);
    return as(who).post('/api/e2ee/devices', {
      signKey: device.signKeyB64,
      sealKey: device.sealKeyB64,
      proof: b64(device.proofFor(sub, sid, 1)),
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
    over: { id?: string; revision?: number } = {},
  ) {
    const id = over.id ?? randomUUID();
    const bytes = createSealedMessage({
      id,
      dm,
      user: writer.id,
      writer: writer.device,
      header: key,
      revision: over.revision ?? 0,
      body: { spans: [{ type: 'PLAINTEXT', text: 'readable words' }] },
    });
    return { id, bytes, sealed: b64(bytes) };
  }

  const reaction = (
    key: TestHeader,
    messageId: string,
    writer: Person = alice,
    over: {
      revision?: number;
      emoji?: string[];
      chat?: string;
      author?: string;
      signer?: TestDevice;
    } = {},
  ) =>
    createSealedReaction({
      messageId,
      dm: over.chat ?? dm,
      user: over.author ?? writer.id,
      writer: writer.device,
      ...(over.signer ? { signer: over.signer } : {}),
      header: key,
      revision: over.revision ?? 0,
      emoji: over.emoji ?? ['👍'],
      nonce: randomBytes(12),
    });

  const putReaction = (
    who: LoginResult,
    messageId: string,
    bytes: Uint8Array,
  ) =>
    as(who).put(`/api/messages/${messageId}/sealed-reaction`, {
      sealed: b64(bytes),
    });

  const sendDm = (who: Person, body: object) =>
    as(who.session).post('/api/messages/dm', {
      directMessageGroupId: dm,
      spans: [],
      attachments: [],
      ...body,
    });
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

  it('stores the whole set, repeats without an event, changes or empties it, and sends it in MessageDto', async () => {
    const readable = await sendDm(alice, {
      spans: [{ type: 'PLAINTEXT', text: 'older readable' }],
    }).expect(201);
    await turn(alice, 1);
    const key = await sendingKey();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed).expect(201);

    const toBob = await connect(bob.session);
    await toBob.timeout(5000).emitWithAck(ClientEvents.SUBSCRIBE_ALL);
    const sendToRoom = jest.spyOn(app.get(WebsocketService), 'sendToRoom');
    const changed = () =>
      sendToRoom.mock.calls.filter(
        (call) => call[1] === ServerEvents.SEALED_REACTION_CHANGED,
      );

    const first = reaction(key, message.id, alice, { emoji: ['👍'] });
    const heard = nextEvent<Record<string, unknown>>(
      toBob,
      ServerEvents.SEALED_REACTION_CHANGED,
    );
    const res = await putReaction(alice.session, message.id, first).expect(200);
    expect(res.body).toEqual({
      userId: alice.id,
      sealed: b64(first),
      revision: 0,
    });
    expect(await heard).toEqual({
      messageId: message.id,
      directMessageGroupId: dm,
      userId: alice.id,
      sealed: b64(first),
      revision: 0,
    });
    expect(changed()).toHaveLength(1);
    expect(
      await db.messageSealedReaction.findUniqueOrThrow({
        where: {
          messageId_userId: { messageId: message.id, userId: alice.id },
        },
      }),
    ).toMatchObject({
      sealed: Buffer.from(first),
      keyRef: Buffer.from(key.keyRef),
      revision: 0,
    });

    const again = await putReaction(alice.session, message.id, first).expect(
      200,
    );
    expect(again.body).toEqual(res.body);
    expect(changed()).toHaveLength(1);

    const second = reaction(key, message.id, alice, {
      revision: 1,
      emoji: ['👍', '🎉'],
    });
    const heardSecond = nextEvent<Record<string, unknown>>(
      toBob,
      ServerEvents.SEALED_REACTION_CHANGED,
    );
    await putReaction(alice.session, message.id, second).expect(200);
    expect(await heardSecond).toMatchObject({
      messageId: message.id,
      sealed: b64(second),
      revision: 1,
    });

    const emptied = reaction(key, message.id, alice, {
      revision: 2,
      emoji: [],
    });
    await putReaction(alice.session, message.id, emptied).expect(200);
    expect(
      await db.messageSealedReaction.count({
        where: { messageId: message.id },
      }),
    ).toBe(1);

    type ReactionBody = { userId: string; sealed: string; revision: number };
    type MessageBody = {
      spans: unknown;
      sealedReactions?: ReactionBody[];
    };
    const fromMessage = await as(bob.session)
      .get(`/api/messages/${message.id}`)
      .expect(200);
    const messageBody = fromMessage.body as MessageBody;
    expect(messageBody).toMatchObject({
      id: message.id,
      attachments: [],
      sealedReactions: [
        { userId: alice.id, sealed: b64(emptied), revision: 2 },
      ],
    });
    expect(JSON.stringify(messageBody.spans)).not.toContain(b64(emptied));

    const bobKey = await sendingKey(bob);
    const fromOlder = await putReaction(
      bob.session,
      (readable.body as { id: string }).id,
      reaction(bobKey, (readable.body as { id: string }).id, bob, {
        emoji: ['👏'],
      }),
    ).expect(200);
    const olderReaction = fromOlder.body as ReactionBody;
    expect(olderReaction).toMatchObject({
      userId: bob.id,
      revision: 0,
    });
    const older = await as(alice.session)
      .get(`/api/messages/${(readable.body as { id: string }).id}`)
      .expect(200);
    expect((older.body as MessageBody).sealedReactions).toEqual([
      { userId: bob.id, sealed: olderReaction.sealed, revision: 0 },
    ]);
  }, 60_000);

  it('refuses every bad reaction and leaves the stored set alone', async () => {
    await turn(alice, 1);
    const key = await sendingKey();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed).expect(201);
    const stored = reaction(key, message.id, alice);
    await putReaction(alice.session, message.id, stored).expect(200);
    const storedBody = {
      sealed: b64(stored),
      revision: 0,
    };

    expect(
      (
        await putReaction(
          stranger,
          message.id,
          reaction(key, message.id, alice, { revision: 1 }),
        )
      ).status,
    ).toBe(403);

    await db.userBlock.create({
      data: { blockerId: bob.id, blockedId: alice.id },
    });
    refused(
      await putReaction(
        alice.session,
        message.id,
        reaction(key, message.id, alice, { revision: 1 }),
      ),
      403,
      ErrorCode.DM_BLOCKED,
    );
    await db.userBlock.deleteMany({});

    const bare = await loginUser(app, 'alice', password);
    const noDevice = await putReaction(
      bare,
      message.id,
      reaction(key, message.id, alice, { revision: 1 }),
    );
    expect(noDevice.status).toBe(400);
    expect(noDevice.body).toMatchObject({
      message: 'The session does not stand on a device of the caller list',
    });

    const next = (over: Record<string, unknown> = {}) =>
      reaction(key, message.id, alice, { revision: 1, ...over });
    for (const bytes of [
      createSealedMessage({
        id: message.id,
        dm,
        user: alice.id,
        writer: alice.device,
        header: key,
        revision: 1,
        body: { spans: [{ type: 'PLAINTEXT', text: 'wrong kind' }] },
      }),
      next({ chat: randomUUID() }),
      next({ signer: createDevice() }),
      next({ author: bob.id }),
    ]) {
      const res = await putReaction(alice.session, message.id, bytes);
      expect(res.status).toBe(400);
    }

    const staleKey = reaction(
      { ...key, keyRef: randomBytes(32) },
      message.id,
      alice,
      { revision: 1 },
    );
    refused(
      await putReaction(alice.session, message.id, staleKey),
      409,
      ErrorCode.E2EE_KEY_STALE,
    );

    const wrongRevision = await putReaction(
      alice.session,
      message.id,
      reaction(key, message.id, alice, { revision: 2 }),
    );
    refused(wrongRevision, 409, ErrorCode.E2EE_REVISION_STALE);
    expect(wrongRevision.body).toMatchObject({ ...storedBody, revision: 0 });

    const fresh = sealedMessage(key);
    await sendSealed(alice, fresh.sealed).expect(201);
    const noRow = await putReaction(
      alice.session,
      fresh.id,
      reaction(key, fresh.id, alice, { revision: 1 }),
    );
    refused(noRow, 409, ErrorCode.E2EE_REVISION_STALE);
    expect(noRow.body).toMatchObject({ sealed: null, revision: 0 });

    expect(
      (
        await as(alice.session).put(
          `/api/messages/${message.id}/sealed-reaction`,
          { sealed: '***' },
        )
      ).status,
    ).toBe(400);
    expect(
      (
        await putReaction(
          alice.session,
          message.id,
          reaction(key, message.id, alice, {
            revision: 1,
            emoji: ['x'.repeat(9000)],
          }),
        )
      ).status,
    ).toBe(400);

    await as(alice.session).delete(`/api/messages/${message.id}`).expect(204);
    expect(
      (
        await putReaction(
          alice.session,
          message.id,
          reaction(key, message.id, alice, { revision: 1 }),
        )
      ).status,
    ).toBe(404);
  }, 60_000);

  it('refuses a new set while the chat is off, but lets its author change or empty one', async () => {
    await turn(alice, 1);
    let key = await sendingKey();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed).expect(201);
    await putReaction(
      alice.session,
      message.id,
      reaction(key, message.id, alice),
    ).expect(200);

    await turn(alice, 2);
    key = await sendingKey();
    refused(
      await putReaction(
        bob.session,
        message.id,
        reaction(key, message.id, bob),
      ),
      403,
      ErrorCode.CHAT_NOT_ENCRYPTED,
    );
    const changed = reaction(key, message.id, alice, {
      revision: 1,
      emoji: ['👍', '🎉'],
    });
    await putReaction(alice.session, message.id, changed).expect(200);
    const emptied = reaction(key, message.id, alice, {
      revision: 2,
      emoji: [],
    });
    await putReaction(alice.session, message.id, emptied).expect(200);
    expect(
      await db.messageSealedReaction.count({
        where: { messageId: message.id },
      }),
    ).toBe(1);

    const never = await createDm(alice.session, [bob.id]);
    const other = await db.message.create({
      data: { directMessageGroupId: never, authorId: alice.id },
    });
    refused(
      await putReaction(
        alice.session,
        other.id,
        createSealedReaction({
          messageId: other.id,
          dm: never,
          user: alice.id,
          writer: alice.device,
          header: key,
          revision: 0,
          emoji: ['👍'],
        }),
      ),
      403,
      ErrorCode.CHAT_NOT_ENCRYPTED,
    );
  }, 60_000);

  it('lets one of two changes of one revision win, and answers the other stale', async () => {
    await turn(alice, 1);
    const key = await sendingKey();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed).expect(201);
    const first = reaction(key, message.id, alice);
    await putReaction(alice.session, message.id, first).expect(200);

    const left = reaction(key, message.id, alice, {
      revision: 1,
      emoji: ['👍'],
    });
    const right = reaction(key, message.id, alice, {
      revision: 1,
      emoji: ['🎉'],
    });
    const [a, b] = await Promise.all([
      putReaction(alice.session, message.id, left),
      putReaction(alice.session, message.id, right),
    ]);
    expect([a.status, b.status].sort()).toEqual([200, 409]);
    const winner = a.status === 200 ? a : b;
    const loser = a.status === 409 ? a : b;
    refused(loser, 409, ErrorCode.E2EE_REVISION_STALE);
    expect(loser.body).toMatchObject({
      sealed: (winner.body as { sealed: string }).sealed,
      revision: 1,
    });
    const row = await db.messageSealedReaction.findUniqueOrThrow({
      where: { messageId_userId: { messageId: message.id, userId: alice.id } },
    });
    expect(b64(Uint8Array.from(row.sealed))).toBe(
      (winner.body as { sealed: string }).sealed,
    );
    expect(row.revision).toBe(1);
  }, 60_000);

  it('refuses a reaction that waited for a record, and holds the DM before a record that waits for it', async () => {
    await turn(alice, 1);
    const key = await sendingKey();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed).expect(201);

    const record = await nextRecord(alice, 1);
    const dmHeld = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "DirectMessageGroup"
          WHERE "id" = ${dm} FOR NO KEY UPDATE`,
    );
    await dmHeld.locked;
    const reactionWait = start(
      putReaction(alice.session, message.id, reaction(key, message.id, alice)),
    );
    try {
      await waitingFor('%"DirectMessageGroup"%FOR %SHARE%');
    } finally {
      await dmHeld.release((tx) =>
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
    }
    refused(await reactionWait, 409, ErrorCode.E2EE_KEY_STALE);
    expect(await db.messageSealedReaction.count()).toBe(0);

    const keyAfter = await sendingKey();
    const messageHeld = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "Message"
          WHERE "id" = ${message.id} FOR NO KEY UPDATE`,
    );
    await messageHeld.locked;
    const reactionUnder = start(
      putReaction(
        alice.session,
        message.id,
        reaction(keyAfter, message.id, alice),
      ),
    );
    let recordSent: Promise<{ status: number }>;
    try {
      await waitingFor('%"Message"%FOR %UPDATE%');
      const next = await nextRecord(bob, 1);
      recordSent = start(postRecords(bob, [next.bytes]));
      await waitingFor('%"DirectMessageGroup"%FOR NO KEY UPDATE%');
    } finally {
      await messageHeld.release();
    }
    expect((await reactionUnder).status).toBe(200);
    expect((await recordSent!).status).toBe(200);
    expect(await db.messageSealedReaction.count()).toBe(1);
  }, 60_000);

  it('answers 404 when a reaction meets a delete of the message', async () => {
    await turn(alice, 1);
    const key = await sendingKey();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed).expect(201);

    const held = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "Message"
          WHERE "id" = ${message.id} FOR UPDATE`,
    );
    await held.locked;
    const sent = start(
      putReaction(alice.session, message.id, reaction(key, message.id, alice)),
    );
    await waitBlocked(1);
    await held.release((tx) =>
      tx.message.delete({ where: { id: message.id } }),
    );
    expect((await sent).status).toBe(404);
    expect(await db.messageSealedReaction.count()).toBe(0);
  }, 60_000);

  it('keeps a sending key a reaction uses, and deletes an unused one after two days', async () => {
    await turn(alice, 1);
    const key = await sendingKey();
    // Used by the reaction alone: no message names it
    const reactionKey = await sendingKey();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed).expect(201);
    await putReaction(
      alice.session,
      message.id,
      reaction(reactionKey, message.id, alice),
    ).expect(200);
    const unused = await sendingKey();
    const old = (days: number, ...keys: TestHeader[]) =>
      db.e2eeSendingKey.updateMany({
        where: {
          keyRef: { in: keys.map((k) => Uint8Array.from(k.keyRef)) },
        },
        data: { createdAt: new Date(Date.now() - days * DAY_MS) },
      });
    await old(2.1, key, reactionKey, unused);

    await app.get(E2eeKeysService).cleanupE2ee();

    const left = (await db.e2eeSendingKey.findMany()).map((row) =>
      b64(row.keyRef),
    );
    expect(left.sort()).toEqual(
      [b64(key.keyRef), b64(reactionKey.keyRef)].sort(),
    );
  }, 60_000);

  it('never stores an emoji set in database columns, Redis or logs', async () => {
    const marker = `emoji-marker-${randomUUID().slice(0, 8)}`;
    const markerBytes = Buffer.from(marker, 'utf8');
    const contains = (bytes: Buffer) => bytes.indexOf(markerBytes) >= 0;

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
        if ((await redis.type(key)) === 'string') {
          values.push(Buffer.from((await redis.get(key)) ?? '', 'utf8'));
        }
        if (values.some(contains)) hits.push(key);
      }
      return hits;
    };

    await turn(alice, 1);
    const key = await sendingKey();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed).expect(201);
    const bytes = reaction(key, message.id, alice, { emoji: [marker] });
    expect(Buffer.from(bytes).includes(markerBytes)).toBe(false);
    await putReaction(alice.session, message.id, bytes).expect(200);

    expect(await scanDb()).toEqual([]);
    expect(await scanRedis()).toEqual([]);
    expect(contains(Buffer.from(logger.dump(), 'utf8'))).toBe(false);
  }, 60_000);
});
