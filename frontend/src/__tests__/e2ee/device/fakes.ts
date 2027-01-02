/**
 * A server that checks what it gets with the shared readers, Web Locks, and
 * browsers made of a fake IndexedDB, for the device engine's tests.
 */
import { IDBFactory } from 'fake-indexeddb';
import { e2ee } from '@semaphore-chat/shared';
import type {
  AddEeListEntriesDto,
  EeDeviceDto,
  RegisterEeDeviceDto,
} from '../../../api-client/types.gen';
import { createHeader, drawBytes, sealKey, writeEntry } from '../../../e2ee/crypto';
import type { DeviceApi, Reply } from '../../../e2ee/device/api';
import { DeviceEngine, type EngineDeps } from '../../../e2ee/device/engine';
import type { E2eeSnapshot } from '../../../e2ee/device/snapshot';
import { DeviceStore } from '../../../e2ee/device/store';

export const USER = '11111111-1111-4111-8111-111111111111';
export const OTHER_USER = '22222222-2222-4222-8222-222222222222';

const b64 = e2ee.bytesToBase64Url;
const bytes = (text: string) => e2ee.base64UrlToBytes(text)!;
const userBytes = (id: string) => e2ee.uuidToBytes(id) as e2ee.UserId;

const ok = <T>(value: T): Reply<T> => ({ ok: true, value });
const no = <T>(status: number | null, code: string | null = null): Reply<T> => ({
  ok: false,
  status,
  code,
});

export class FakeServer {
  sessions = new Map<string, string>();
  devices = new Map<string, EeDeviceDto>();
  lists = new Map<string, e2ee.DeviceList[]>();
  notes = new Map<string, string>();
  /** Sending keys, newest first: header and the seal by device. */
  keys: { ref: string; header: string; seals: Map<string, string> }[] = [];
  sealed = false;
  /** A removed device's session does not end with the list: only a sign-out of it does. */
  keepSessions = false;
  /** What a list that replaces one needs. */
  password = 'right';
  calls: string[] = [];
  /** The device of each request for missing keys. */
  asked: string[] = [];
  /** Answers given instead of the server's own, one per call of that name. */
  faults = new Map<string, Reply<never>[]>();
  /** Run after the server did the work of a call and before it answers. */
  after = new Map<string, () => Promise<void>>();
  /** The tabs that hear the server's events. */
  readonly told = new Set<DeviceEngine>();
  private nextSession = 0;
  /** The on/off records of each DM, as the server has them. */
  records = new Map<string, { bytes: string; time: string }[]>();
  /** The two people of each DM. */
  dms = new Map<string, [string, string]>();
  /** A server that sends the records in another order. */
  reorder: ((records: string[]) => string[]) | null = null;

  signIn(user = USER): string {
    const id = `5e551000-0000-4000-8000-${String(++this.nextSession).padStart(12, '0')}`;
    this.sessions.set(id, user);
    return id;
  }

  count(name: string): number {
    return this.calls.filter((call) => call === name).length;
  }

  newest(user = USER): e2ee.DeviceList | undefined {
    const lists = this.lists.get(user);
    return lists?.[lists.length - 1];
  }

  private async answer<T>(
    name: string,
    session: string,
    work: (user: string) => Promise<Reply<T>>,
  ): Promise<Reply<T>> {
    this.calls.push(name);
    const fault = this.faults.get(name)?.shift();
    if (fault) return fault;
    const user = this.sessions.get(session);
    if (user === undefined) return no(401);
    const reply = await work(user);
    await this.after.get(name)?.();
    return reply;
  }

  api(session: () => string): DeviceApi {
    const call = <T>(name: string, work: (user: string) => Promise<Reply<T>>) =>
      this.answer(name, session(), work);
    return {
      me: () =>
        call('me', async (user) =>
          ok({
            lists: (this.lists.get(user) ?? []).map((list) => this.listDto(user, list)),
            devices: [...this.devices.values()].filter((row) => row.userId === user),
            now: Math.floor(Date.now() / 1000),
            sealed: this.sealed,
          }),
        ),
      lists: (id) =>
        call('lists', async () =>
          ok((this.lists.get(id) ?? []).map((list) => this.listDto(id, list))),
        ),
      register: (body) => call('register', (user) => this.register(user, session(), body)),
      createList: (entries, proof) =>
        call('createList', async (user) => {
          const list = await e2ee.readList(userBytes(user), bytes(entries));
          if ('outcome' in list) return no(400);
          const stored = this.newest(user);
          if (stored) {
            if (b64(stored.bytes) === entries) return ok({});
            if (list.generation <= stored.generation) return no(409, 'CONFLICT');
            if (!proof) return no(400);
            if (!('password' in proof) || proof.password !== this.password) return no(403);
            this.lists.get(user)!.push(list);
            this.apply(user, list);
            for (const [id] of this.sessions) if (id !== session()) this.sessions.delete(id);
            return ok({});
          }
          this.lists.set(user, [list]);
          this.apply(user, list);
          return ok({});
        }),
      missingKeys: (device, before, limit) => (
        this.asked.push(device),
        call('missingKeys', async (user) => {
          const active = new Set(
            await Promise.all(
              this.newest(user)!.active.map(async (one) => e2ee.bytesToUuid(await e2ee.deviceId(one.sign))!),
            ),
          );
          if (!active.has(device)) return no(400);
          let from = 0;
          if (before !== undefined) {
            from = this.keys.findIndex((key) => key.ref === before) + 1;
            if (from === 0) return no(400);
          }
          return ok(
            this.keys
              .slice(from)
              .filter((key) => !key.seals.has(device) && [...key.seals.keys()].some((id) => active.has(id)))
              .slice(0, limit)
              .map(({ ref, header }) => ({ ref, header })),
          );
        })),
      keys: (refs) =>
        call('keys', async () =>
          ok(
            this.keys
              .filter((key) => refs.includes(key.ref))
              .map((key) => ({
                ref: key.ref,
                header: key.header,
                seals: [...key.seals].map(([device, sealed]) => ({ device, sealed })),
              })),
          ),
        ),
      postSeals: (device, seals) =>
        call('postSeals', async () => {
          for (const seal of seals) {
            const key = this.keys.find((item) => item.ref === seal.keyRef);
            if (key && !key.seals.has(device)) key.seals.set(device, seal.sealed);
          }
          return ok([]);
        }),
      addEntries: (user, body) => call('addEntries', () => this.oneAtATime(() => this.addEntries(user, body))),
      getNote: (device) =>
        call('getNote', async () => {
          const note = this.notes.get(device);
          return note === undefined ? no(404) : ok({ note });
        }),
      putNote: (device, note) =>
        call('putNote', async () => {
          this.notes.set(device, note);
          for (const engine of this.told) engine.nudge();
          return ok({});
        }),
      sessions: () =>
        call('sessions', async (user) =>
          ok(
            [...this.sessions]
              .filter(([, owner]) => owner === user)
              .map(([id]) => ({ id }) as never),
          ),
        ),
      endSession: (id) =>
        call('endSession', async () => (this.sessions.delete(id) ? ok({}) : no(404))),
      records: (chat) => call('records', async () => ok(this.log(chat))),
      postRecords: (chat, records) =>
        call('postRecords', (user) => this.oneAtATime(() => this.postRecords(user, chat, records))),
      postKey: () => call('postKey', async () => no(400)),
      deleteSeal: (ref, device) =>
        call('deleteSeal', async () => {
          const key = this.keys.find((item) => item.ref === ref);
          return key?.seals.delete(device) ? ok(undefined) : no(404);
        }),
    };
  }

  /** A DM between two users. */
  dm(chat: string, first = USER, second = OTHER_USER): void {
    this.dms.set(chat, [first, second]);
  }

  log(chat: string) {
    const held = this.records.get(chat) ?? [];
    const records = held.map((one) => one.bytes);
    return { records: this.reorder ? this.reorder(records) : records, times: held.map((one) => one.time) };
  }

  /** As the real server does, with the shared record reader. */
  private async postRecords(
    user: string,
    chat: string,
    encoded: string[],
  ): Promise<Reply<{ records: string[]; times: string[] }>> {
    const people = this.dms.get(chat);
    if (!people?.includes(user)) return no(403, 'FORBIDDEN');
    const held = this.records.get(chat) ?? [];
    this.records.set(chat, held);
    const stale = (): Reply<never> => ({ ok: false, status: 409, code: 'E2EE_CHANGE_STALE', body: this.log(chat) });
    for (const text of encoded) {
      const data = bytes(text);
      const number = e2ee.readU32BE(data, 19);
      if (held[number - 1]) {
        if (held[number - 1].bytes === text) continue;
        return stale();
      }
      if (number !== held.length + 1) return stale();
      const previous = held[held.length - 1];
      const read = await e2ee.readRecord(data, {
        chat: e2ee.uuidToBytes(chat) as e2ee.ChatId,
        people: [userBytes(people[0]), userBytes(people[1])],
        previous: previous
          ? ({ number: held.length, hash: await e2ee.hash('record hash', bytes(previous.bytes)) } as e2ee.Record)
          : null,
        lists: people.flatMap((one) => this.lists.get(one) ?? []),
      });
      if ('outcome' in read) {
        if (read.outcome === 'waiting') {
          return { ok: false, status: 409, code: 'E2EE_SIGNER_UNKNOWN', body: this.log(chat) };
        }
        return read.step === 2 ? stale() : no(400);
      }
      if (read.kind === 'on' && people.some((one) => !this.newest(one))) {
        return no(409, 'E2EE_PEOPLE_NOT_READY');
      }
      held.push({ bytes: text, time: new Date(1_700_000_000_000 + held.length * 1000).toISOString() });
    }
    return ok(this.log(chat));
  }

  private listDto(user: string, list: e2ee.DeviceList) {
    return {
      userId: user,
      generation: list.generation,
      number: list.head.number,
      entries: b64(list.bytes),
      head: b64(e2ee.headBytes(list.head)),
      identity: b64(list.identity),
    };
  }

  private async register(
    user: string,
    session: string,
    body: RegisterEeDeviceDto,
  ): Promise<Reply<EeDeviceDto>> {
    const sign = bytes(body.signKey) as e2ee.SignKey;
    const seal = bytes(body.sealKey) as e2ee.SealKey;
    const proof = e2ee.sessionProofBody(userBytes(user), session, 1, sign, seal)!;
    if (!(await e2ee.verifySignature(sign, 'session', proof, bytes(body.proof))).ok) {
      return no(400);
    }
    const id = e2ee.bytesToUuid(await e2ee.deviceId(sign))!;
    const list = this.newest(user);
    const statusNow = () => {
      const now = this.newest(user);
      if (now?.active.some((one) => e2ee.equal(one.sign, sign))) return 'listed';
      return now?.entries.some((entry) => e2ee.equal(entry.subject, sign)) ? 'removed' : 'waiting';
    };
    if (list && statusNow() === 'waiting') {
      if (body.consent === undefined) return no(400);
      const signed = e2ee.concat(userBytes(user), list.identity, new Uint8Array([1, 1]), sign, seal);
      if (!(await e2ee.verifySignature(sign, 'join', signed, bytes(body.consent))).ok) {
        return no(400);
      }
    }
    for (const row of this.devices.values()) {
      if (row.sessionId === session) row.sessionId = null;
    }
    const row: EeDeviceDto = {
      id,
      userId: user,
      role: 1,
      signKey: body.signKey,
      sealKey: body.sealKey,
      consent: body.consent ?? this.devices.get(id)?.consent ?? null,
      // As of now: the list may have grown while the signatures were checked
      status: statusNow(),
      sessionId: session,
      lastUsedAt: null,
    };
    this.devices.set(id, row);
    return ok(row);
  }

  private writing: Promise<unknown> = Promise.resolve();

  /** As the server's lock does: a second write sees what the first one stored. */
  private oneAtATime<T>(write: () => Promise<T>): Promise<T> {
    const done = this.writing.then(write, write);
    this.writing = done;
    return done;
  }

  private async addEntries(user: string, body: AddEeListEntriesDto): Promise<Reply<unknown>> {
    const stored = this.newest(user)!;
    if (body.generation !== stored.generation || body.from !== stored.head.number + 1) {
      return no(409, 'CONFLICT');
    }
    const next = await e2ee.continueList(stored, e2ee.concat(...body.entries.map(bytes)));
    if ('outcome' in next) return no(400);
    this.lists.get(user)!.splice(-1, 1, next);
    this.apply(user, next);
    return ok({});
  }

  /** Row statuses follow the list; a removed device's session ends with it. */
  private apply(user: string, list: e2ee.DeviceList): void {
    for (const row of this.devices.values()) {
      if (row.userId !== user) continue;
      const sign = bytes(row.signKey);
      if (list.active.some((one) => e2ee.equal(one.sign, sign))) {
        row.status = 'listed';
      } else if (list.entries.some((entry) => e2ee.equal(entry.subject, sign))) {
        row.status = 'removed';
        if (row.sessionId && !this.keepSessions) this.sessions.delete(row.sessionId);
      }
    }
  }
}

/** Exclusive Web Locks, shared by the tabs of one fake browser. */
export function fakeLocks(): LockManager {
  const tails = new Map<string, Promise<unknown>>();
  const request = (name: string, options: LockOptions, work: (lock: Lock | null) => unknown) => {
    const before = tails.get(name);
    if (options.ifAvailable && before) return Promise.resolve(work(null));
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    // Free once everyone before and this holder are done
    const chain: Promise<unknown> = Promise.all([before, held]).then(() => {
      if (tails.get(name) === chain) tails.delete(name);
    });
    tails.set(name, chain);
    const run = (async () => {
      if (before) {
        await Promise.race([
          before,
          new Promise((_, reject) =>
            options.signal?.addEventListener('abort', () => reject(new Error('aborted'))),
          ),
        ]);
      }
      try {
        return await work({ name, mode: 'exclusive' });
      } finally {
        release();
      }
    })();
    run.catch(() => release());
    return run;
  };
  return { request } as unknown as LockManager;
}

export class Browser {
  readonly factory = new IDBFactory();
  readonly locks = fakeLocks();
  readonly store = new DeviceStore(() => this.factory);
  private readonly engines: DeviceEngine[] = [];
  readonly server: FakeServer;
  persisted = 0;

  constructor(server: FakeServer) {
    this.server = server;
  }

  /** A tab signed in with `session`. */
  tab(session: string, deps: Partial<EngineDeps> = {}): DeviceEngine {
    const engine = new DeviceEngine({
      userId: USER,
      store: this.store,
      api: this.server.api(() => session),
      session: () => session,
      locks: this.locks,
      persist: async () => {
        this.persisted++;
        return false;
      },
      pauses: [1, 1, 1],
      ...deps,
    });
    this.engines.push(engine);
    this.server.told.add(engine);
    engine.start();
    return engine;
  }

  /** A tab that hangs for good: it can't be stopped. */
  forget(dead: DeviceEngine): void {
    this.engines.splice(this.engines.indexOf(dead), 1);
  }

  async close(): Promise<void> {
    await Promise.all(this.engines.splice(0).map((engine) => engine.stop()));
  }

  async record(user = USER) {
    const loaded = await this.store.load(user);
    return loaded.kind === 'ok' ? loaded.record : null;
  }
}

/** Resolves once the snapshot passes; fails with the last one seen. */
export async function until(
  engine: DeviceEngine,
  pass: (snapshot: E2eeSnapshot) => boolean,
): Promise<E2eeSnapshot> {
  const end = Date.now() + 3000;
  while (!pass(engine.getSnapshot())) {
    if (Date.now() > end) {
      throw new Error(`not reached: ${JSON.stringify(engine.getSnapshot())}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  return engine.getSnapshot();
}

/** Resolves once `pass` holds. */
export async function eventually(pass: () => boolean | Promise<boolean>): Promise<void> {
  const end = Date.now() + 3000;
  while (!(await pass())) {
    if (Date.now() > end) throw new Error('did not happen');
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
}

export const listed = (snapshot: { phase: string }) => snapshot.phase === 'listed';
export const waiting = (snapshot: { phase: string }) => snapshot.phase === 'waiting';

/** A first device that started the list, and a second that waits for it. */
export async function pairOf(browser: () => Browser, server: FakeServer) {
  const first = browser();
  const sessionA = server.signIn();
  const a = first.tab(sessionA);
  await until(a, listed);
  const second = browser();
  const sessionB = server.signIn();
  const b = second.tab(sessionB);
  await until(b, waiting);
  await eventually(() => [...server.devices.values()].some((row) => row.status === 'waiting'));
  a.nudge();
  const asked = await until(a, (s) => s.waiting.length === 1);
  return { first, a, sessionA, second, b, sessionB, device: asked.waiting[0].id };
}

export async function stored(of: Browser) {
  const loaded = await of.store.load(USER);
  if (loaded.kind !== 'ok') throw new Error(loaded.kind);
  return loaded;
}

/** Makes the first browser's list remove the second one's device; `publish` gives it to the server. */
export async function removal(server: FakeServer, first: Browser, device: string) {
  const keys = (await stored(first)).keys!;
  const list = server.newest()!;
  const gone = server.devices.get(device)!;
  const entry = await writeEntry(keys.sign, {
    kind: 'remove',
    user: list.user,
    generation: list.generation,
    number: list.head.number + 1,
    previous: list.head.hash,
    subject: {
      sign: bytes(gone.signKey) as e2ee.SignKey,
      seal: bytes(gone.sealKey) as e2ee.SealKey,
      role: 1,
    },
  });
  return async () => {
    const next = await e2ee.continueList(list, entry);
    if ('outcome' in next) throw new Error(next.reason);
    server.lists.get(USER)!.splice(-1, 1, next);
  };
}

/** Yes to the waiting device, as a screen that shows the engine's question would. */
export const yes = (engine: DeviceEngine, device: string, history: boolean) =>
  engine.yes(
    device,
    engine.getSnapshot().waiting.find((item) => item.id === device)?.consent ?? '',
    history,
  );

/** `count` sending keys written by the first browser's device, newest first on the server. */
export async function makeKeys(writer: Browser, count: number): Promise<string[]> {
  const keys = (await stored(writer)).keys!;
  const { server } = writer;
  const list = server.newest()!;
  const user = e2ee.uuidToBytes(USER) as e2ee.UserId;
  const other = e2ee.uuidToBytes(OTHER_USER) as e2ee.UserId;
  const made: FakeServer['keys'] = [];
  for (let i = 0; i < count; i++) {
    const header = await createHeader(keys.sign, {
      user,
      chat: drawBytes(undefined, 16) as e2ee.ChatId,
      record: { number: 1, hash: new Uint8Array(32) as e2ee.Hash },
      members: [
        { user, head: list.head },
        { user: other, head: list.head },
      ],
      extension: new Uint8Array(),
    });
    if (!header.ok) throw new Error(header.error);
    const read = await e2ee.readHeaderOuter(header.value.header);
    if ('outcome' in read) throw new Error(read.reason);
    const sealed = await sealKey(read, header.value.key, list, keys.sign.deviceId);
    if (!sealed.ok) throw new Error(sealed.error);
    made.push({
      ref: b64(read.keyRef),
      header: b64(header.value.header),
      seals: new Map([[e2ee.bytesToUuid(keys.sign.deviceId)!, b64(sealed.value)]]),
    });
  }
  server.keys.push(...made);
  return made.map((key) => key.ref);
}
