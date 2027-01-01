/**
 * Two listed devices made by the real engine on a fake server, and messages sealed between them with the real
 * writers. The opener under test reads "my" browser's record.
 */
import { e2ee } from '@semaphore-chat/shared';
import { vi } from 'vitest';
import type { EeKeyDto } from '../../../api-client/types.gen';
import { createHeader, sealKey, sealMessage, type SigningDeviceKey, type SendingKey } from '../../../e2ee/crypto';
import { clearOpened, configureOpener, type OpenerDeps } from '../../../e2ee/chat/opener';
import type { Message } from '../../../types/message.type';
import { SEALED_STAND_IN } from '../../../e2ee/chat/rows';
import { createMessage } from '../../test-utils';
import { Browser, FakeServer, listed, OTHER_USER, until, USER } from '../device/fakes';

export const CHAT = '33333333-3333-4333-8333-333333333333';
export const CHAT_2 = '44444444-4444-4444-8444-444444444444';
export { USER, OTHER_USER };

const b64 = e2ee.bytesToBase64Url;
const uuid = (id: string) => e2ee.uuidToBytes(id)!;

export interface Key {
  readonly ref: string;
  readonly key: SendingKey;
  readonly header: e2ee.Header;
  readonly writer: SigningDeviceKey;
  readonly author: string;
}

export interface World {
  server: FakeServer;
  mine: Browser;
  theirs: Browser;
  /** The server's sending keys, by ref. */
  keys: Map<string, EeKeyDto>;
  deps: { [K in 'keys' | 'headers' | 'badSeal' | 'load']: ReturnType<typeof vi.fn<OpenerDeps[K]>> };
  makeKey(author?: string): Promise<Key>;
  /** A sealed row as the server gives it out. */
  row(
    key: Key,
    text: string,
    over?: Partial<Message> & { replyInside?: string; files?: e2ee.MessageFileRef[] },
  ): Promise<Message>;
  close(): Promise<void>;
}

export async function makeWorld(): Promise<World> {
  const server = new FakeServer();
  server.dm(CHAT);
  server.dm(CHAT_2);
  const theirs = new Browser(server);
  const their = theirs.tab(server.signIn(OTHER_USER), { userId: OTHER_USER });
  await until(their, listed);
  const mine = new Browser(server);
  const a = mine.tab(server.signIn());
  await until(a, listed);
  // Turning on reads both lists and keeps their bytes, as the opener finds them
  await a.setEncryption(CHAT, OTHER_USER, true);
  await until(a, (s) => s.chats[CHAT]?.mode === 'encrypted' && s.chats[CHAT].turning === null);
  await mine.close();
  await theirs.close();

  const keys = new Map<string, EeKeyDto>();
  const deviceKeys = async (browser: Browser, user: string) => {
    const loaded = await browser.store.load(user);
    if (loaded.kind !== 'ok' || !loaded.keys) throw new Error(loaded.kind);
    return loaded.keys;
  };

  const world: World = {
    server,
    mine,
    theirs,
    keys,
    deps: {
      keys: vi.fn<OpenerDeps['keys']>(async (refs) => refs.flatMap((ref) => keys.get(ref) ?? [])),
      headers: vi.fn<OpenerDeps['headers']>(),
      badSeal: vi.fn<OpenerDeps['badSeal']>(),
      load: vi.fn<OpenerDeps['load']>((user) => mine.store.load(user)),
    },
    async makeKey(author = OTHER_USER) {
      const browser = author === USER ? mine : theirs;
      const writer = (await deviceKeys(browser, author)).sign;
      const members = [USER, OTHER_USER].map((user) => ({
        user: uuid(user) as e2ee.UserId,
        head: server.newest(user)!.head,
      }));
      const made = await createHeader(writer, {
        user: uuid(author) as e2ee.UserId,
        chat: uuid(CHAT) as e2ee.ChatId,
        record: { number: 1, hash: (await e2ee.hash('record hash', new Uint8Array([1]))) as e2ee.Hash },
        members,
        extension: new Uint8Array(),
      });
      if (!made.ok) throw new Error(made.error);
      const header = await e2ee.readHeader(made.value.header, {
        keyRef: await e2ee.hash('header hash', made.value.header),
        chat: uuid(CHAT) as e2ee.ChatId,
        people: [uuid(USER) as e2ee.UserId, uuid(OTHER_USER) as e2ee.UserId],
        me: uuid(USER) as e2ee.UserId,
        lists: [server.newest(author)!],
      });
      if ('outcome' in header) throw new Error(header.reason);
      const myDevice = (await deviceKeys(mine, USER)).sign.deviceId;
      const sealed = await sealKey(header, made.value.key, server.newest(USER)!, myDevice);
      if (!sealed.ok) throw new Error(sealed.error);
      const ref = b64(header.keyRef);
      keys.set(ref, {
        ref,
        header: b64(made.value.header),
        seals: [{ device: e2ee.bytesToUuid(myDevice)!, sealed: b64(sealed.value) }],
      });
      return { ref, key: made.value.key, header, writer, author };
    },
    async row(key, text, { replyInside, files, ...over } = {}) {
      const id = over.id ?? crypto.randomUUID();
      const revision = over.revision ?? 0;
      const sealed = await sealMessage(key.writer, key.header, key.key, uuid(id) as e2ee.MessageId, revision, {
        kind: 'message',
        body: {
          spans: [{ type: 'PLAINTEXT', text }],
          ...(replyInside ? { replyTo: replyInside } : {}),
          ...(files ? { files } : {}),
        },
      });
      if (!sealed.ok) throw new Error(sealed.error);
      return createMessage({
        channelId: null,
        directMessageGroupId: CHAT,
        authorId: key.author,
        spans: [{ type: 'PLAINTEXT' as never, text: SEALED_STAND_IN }],
        sealed: b64(sealed.value),
        ...over,
        id,
        revision,
      });
    },
    async close() {
      await mine.close();
      await theirs.close();
    },
  };
  return world;
}

/** The opener reading this world, as a tab with nothing held yet. */
export function useWorld(world: World): void {
  clearOpened();
  configureOpener();
  for (const fake of Object.values(world.deps)) fake.mockClear();
  configureOpener({
    me: () => USER,
    saves: () => 0,
    member: async () => OTHER_USER,
    ...world.deps,
  });
}

export const textOf = (message: Message | undefined) => message?.spans.map((span) => span.text).join('');
