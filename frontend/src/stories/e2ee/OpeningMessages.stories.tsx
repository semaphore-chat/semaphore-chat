/**
 * Encrypted messages being opened, in a real browser: the list when rows above the reader get their text, and how
 * long a page takes. `browser-tests/e2ee-open.spec.ts` drives both.
 */
import { useState, type JSX } from 'react';
import { e2ee } from '@semaphore-chat/shared';
import {
  createHeader,
  deviceKeysFromSecrets,
  type SendingKey,
  sealKey,
  sealMessage,
  writeFirstEntry,
} from '../../e2ee/crypto';
import { apply, listFactOf, newState } from '../../e2ee/rules';
import { clearOpened, configureOpener, openMessages } from '../../e2ee/chat/opener';
import { waitingState } from '../../e2ee/chat/rows';
import MessageListCore from '../../features/chat/MessageListCore';
import { toSegments } from '../../data/chat/toSegments';
import { MessageRow, MessageText } from '../../kit';
import { KitFrameStage } from '../fixtures/kitStory';
import { createMessage } from '../../__tests__/test-utils/factories';
import type { EeKeyDto } from '../../api-client/types.gen';
import type { Message } from '../../types/message.type';

export default { title: 'E2ee / Open' };

const at = (n: number) => new Date(Date.UTC(2026, 0, 1) + n * 600_000).toISOString();
const words = (text: string) => [{ type: 'PLAINTEXT' as never, text }];

/** Rows 10 to 34 wait; opened, each is some lines long. */
const WAITING = Array.from({ length: 60 }, (_, n) => {
  const waits = n >= 10 && n < 35;
  return createMessage({
    id: `m-${n}`,
    authorId: `author-${n % 2}`,
    sentAt: at(n),
    spans: waits ? [] : words(`message ${n}`),
    ...(waits ? { sealedState: waitingState(0) } : {}),
  });
});
const OPENED = WAITING.map((row, n) =>
  row.sealedState
    ? { ...row, sealedState: undefined, spans: words(`opened ${n}\n${'and it says more than one line '.repeat(8)}`) }
    : row,
);

function List({ rows }: { rows: Message[] }): JSX.Element {
  return (
    <MessageListCore
      orderedMessages={rows}
      isLoadingMore={false}
      unreadCount={0}
      lastReadIndex={-1}
      renderRow={(message, { grouped, isRovingFocused }) => (
        <div data-row={message.id}>
          <MessageRow
            author={message.authorId!}
            time="12:00"
            dateTime={message.sentAt}
            timeLabel={message.sentAt}
            continued={grouped}
            focus={{ tabStop: isRovingFocused, onKeyDown: () => {}, onFocus: () => {} }}
            body={message.spans.length ? <MessageText segments={toSegments(message.spans, {})} /> : undefined}
          />
        </div>
      )}
    />
  );
}

export function WaitingRowsAbove(): JSX.Element {
  const [rows, setRows] = useState(WAITING);
  return (
    <KitFrameStage>
      <div style={{ height: '100dvh', display: 'flex', flexDirection: 'column' }}>
        <button type="button" onClick={() => setRows(OPENED)}>
          Open the waiting rows
        </button>
        <List rows={rows} />
      </div>
    </KitFrameStage>
  );
}

const ME = '11111111-1111-4111-8111-111111111111';
const THEM = '22222222-2222-4222-8222-222222222222';
const CHAT = '33333333-3333-4333-8333-333333333333';
const b64 = e2ee.bytesToBase64Url;
const uuid = (id: string) => e2ee.uuidToBytes(id)!;

async function ok<T>(made: Promise<{ ok: true; value: T } | { ok: false; error: string }>): Promise<T> {
  const result = await made;
  if (!result.ok) throw new Error(result.error);
  return result.value;
}

async function person(id: string) {
  const secret = () => crypto.getRandomValues(new Uint8Array(32));
  const { sign, seal } = await deviceKeysFromSecrets(secret(), secret());
  const user = uuid(id) as e2ee.UserId;
  const entry = await writeFirstEntry(sign, user, 1, seal.public);
  const list = await e2ee.readList(user, entry);
  if ('outcome' in list) throw new Error(list.reason);
  return { id, user, sign, seal, list };
}

/** Two people, three sending keys and two pages of 50, and an opener that reads them from memory. */
async function world() {
  const me = await person(ME);
  const them = await person(THEM);
  const deviceId = e2ee.bytesToUuid(me.sign.deviceId)!;
  const unsaved = apply(newState(ME, deviceId, b64(me.seal.public)), {
    type: 'lists',
    user: ME,
    lists: [await listFactOf(me.list)],
    now: 1,
    clock: 1,
  });
  const saved = await unsaved.save(async () => {});
  if (!saved.ok) throw new Error('the state was not saved');

  const keys: EeKeyDto[] = [];
  const writers: { header: e2ee.Header; key: SendingKey }[] = [];
  for (let n = 0; n < 3; n++) {
    const made = await ok(
      createHeader(them.sign, {
        user: them.user,
        chat: uuid(CHAT) as e2ee.ChatId,
        record: { number: 1, hash: (await e2ee.hash('record hash', new Uint8Array([1]))) as e2ee.Hash },
        members: [me, them].map((one) => ({ user: one.user, head: one.list.head })),
        extension: new Uint8Array(),
      }),
    );
    const header = await e2ee.readHeader(made.header, {
      keyRef: await e2ee.hash('header hash', made.header),
      chat: uuid(CHAT) as e2ee.ChatId,
      people: [me.user, them.user],
      me: me.user,
      lists: [them.list],
    });
    if ('outcome' in header) throw new Error(header.reason);
    const sealed = await ok(sealKey(header, made.key, me.list, me.sign.deviceId));
    keys.push({ ref: b64(header.keyRef), header: b64(made.header), seals: [{ device: deviceId, sealed: b64(sealed) }] });
    writers.push({ header, key: made.key });
  }
  const page = () =>
    Promise.all(
      Array.from({ length: 50 }, async (_, n) => {
        const id = crypto.randomUUID();
        const { header, key } = writers[n % 3];
        const sealed = await ok(
          sealMessage(them.sign, header, key, uuid(id) as e2ee.MessageId, 0, {
            kind: 'message',
            body: { spans: [{ type: 'PLAINTEXT', text: `message ${n} `.repeat(10) }] },
          }),
        );
        return createMessage({
          id,
          authorId: THEM,
          channelId: null,
          directMessageGroupId: CHAT,
          sealed: b64(sealed),
          revision: 0,
        });
      }),
    );
  const lists = Object.fromEntries(
    [me, them].map((one) => [one.id, [{ generation: 1, entries: b64(one.list.bytes) }]]),
  );
  const open = async () => {
    clearOpened();
    configureOpener({
      me: () => ME,
      saves: () => 1,
      member: async () => THEM,
      load: async () => ({
        kind: 'ok',
        state: saved.state,
        keys: { sign: me.sign, seal: me.seal },
        record: { userId: ME, format: 1, saves: 1, state: '', keys: null, oldKeys: [], registered: null, lasting: null, lists },
      }),
      keys: async (refs) => keys.filter((key) => refs.includes(key.ref)),
      headers: () => {},
      badSeal: () => {},
    });
  };
  return { page, open };
}

async function measure(): Promise<string> {
  const { page, open } = await world();
  const [first, second] = [await page(), await page()];
  const timed = async (rows: Message[]) => {
    const from = performance.now();
    const opened = await openMessages(CHAT, rows);
    const took = performance.now() - from;
    return { took, open: opened.filter((row) => row.sealedState?.state === 'open').length };
  };
  await open();
  const cold = await timed(first);
  // The keys are held now; other messages, so none is remembered
  const held = await timed(second);
  return `opened ${cold.open + held.open}; no key held ${cold.took.toFixed(0)} ms; keys held ${held.took.toFixed(0)} ms`;
}

export function APageOfFifty(): JSX.Element {
  const [result, setResult] = useState('');
  return (
    <div style={{ padding: 16 }}>
      <button type="button" onClick={() => void measure().then(setResult, (error: Error) => setResult(error.message))}>
        Open two pages of 50
      </button>
      <p role="status">{result}</p>
    </div>
  );
}
