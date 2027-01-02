// @vitest-environment node
/**
 * The rules of encrypted chats: every shared case, every written run, and
 * small tests of saving, plans, branding and keys chosen by other people.
 */
import { describe, expect, it } from 'vitest';
import { sha256 } from '@noble/hashes/sha256';
import { e2ee } from '@semaphore-chat/shared';
import * as rules from '../../e2ee/rules';
import {
  consentFactForTest,
  headerFactForTest,
  listFactForTest,
  noteFactForTest,
  recordFactForTest,
  type ConsentFactRaw,
  type HeaderFactRaw,
  type ListFactRaw,
  type NoteFactRaw,
  type RecordFactRaw,
} from './rulesFacts';
import { stateDataForTest as open } from '../../e2ee/rules/testing';
import rulesRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/rules.json?raw';

type Obj = { [key: string]: unknown };

interface RuleCase {
  name: string;
  table: string;
  row?: string;
  start?: {
    user?: string;
    device?: string;
    seal?: string;
    state?: unknown;
  };
  given: Obj[];
  when?: Obj | null;
  then: { answer?: unknown; tasks?: unknown; state?: unknown; error?: string };
}

interface RulesFile {
  cases: RuleCase[];
}

interface RunStep extends Obj {
  type: string;
  answer: unknown;
  sha: string;
  state?: unknown;
}

interface RunLife {
  start: { user: string; device: string; seal: string };
  steps: RunStep[];
  end: unknown;
}

const rulesFile = JSON.parse(rulesRaw) as RulesFile;

const runModules = import.meta.glob(
  '../../../../native/crates/semaphore-e2ee/tests/vectors/runs/*.json',
  { query: '?raw', import: 'default', eager: true },
) as { [path: string]: string };

function compareCodePoints(a: string, b: string): number {
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    const ac = a.codePointAt(i) ?? 0;
    const bc = b.codePointAt(j) ?? 0;
    if (ac !== bc) return ac < bc ? -1 : 1;
    i += ac > 0xffff ? 2 : 1;
    j += bc > 0xffff ? 2 : 1;
  }
  if (i < a.length) return 1;
  if (j < b.length) return -1;
  return 0;
}

/** The compact JSON the Python model hashes: sorted keys, no spaces. */
function compact(value: unknown): string {
  if (value === null) return 'null';
  if (typeof value === 'boolean' || typeof value === 'number') {
    const text = JSON.stringify(value);
    if (text === undefined) throw new TypeError('not JSON');
    return text;
  }
  if (typeof value === 'string') return JSON.stringify(value);
  if (Array.isArray(value)) {
    return `[${value.map(compact).join(',')}]`;
  }
  if (typeof value === 'object') {
    const object = value as Obj;
    const keys = Object.keys(object).sort(compareCodePoints);
    return `{${keys
      .map((key) => `${JSON.stringify(key)}:${compact(object[key])}`)
      .join(',')}}`;
  }
  throw new TypeError(`not JSON: ${typeof value}`);
}

function sha256Hex(text: string): string {
  return e2ee.bytesToHex(sha256(e2ee.encodeUtf8(text)));
}

function isObj(value: unknown): value is Obj {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function ownValue(value: Obj, key: string): unknown {
  return Object.prototype.hasOwnProperty.call(value, key)
    ? value[key]
    : undefined;
}

function filled(value: unknown): unknown {
  if (Array.isArray(value)) {
    const out: unknown[] = [];
    for (const one of value) {
      if (isObj(one)) {
        const fill = ownValue(one, 'fill');
        if (
          typeof fill === 'number' &&
          Number.isInteger(fill) &&
          fill >= 0
        ) {
          for (let i = 0; i < fill; i++) {
            for (const [kind, hash] of [
              ['add', `f${i}`],
              ['remove', `f${i}-`],
            ] as const) {
              out.push({
                hash,
                kind,
                role: 'app',
                device: `f${i}`,
                seal: `s-f${i}`,
                by: 'd1',
              });
            }
          }
          continue;
        }
      }
      if (isObj(one)) {
        const chain = ownValue(one, 'fill_chain');
        if (
          typeof chain === 'number' &&
          Number.isInteger(chain) &&
          chain >= 0
        ) {
          for (let n = 1; n <= chain; n++) {
            out.push({
              number: n,
              hash: `r${n}`,
              kind: 'on',
              user: 'pat',
              device: 'p1',
              generation: 20,
              bytes: `r${n}`,
            });
          }
          continue;
        }
      }
      out.push(filled(one));
    }
    return out;
  }
  if (isObj(value)) {
    const out: Obj = Object.create(null) as Obj;
    for (const key of Object.keys(value)) out[key] = filled(value[key]);
    return out;
  }
  return value;
}

function asObj(value: unknown): Obj {
  if (!isObj(value)) throw new TypeError('expected object');
  return value;
}

function str(value: Obj, key: string): string {
  const raw = ownValue(value, key);
  if (typeof raw !== 'string') throw new TypeError(`${key} is not a string`);
  return raw;
}

function num(value: Obj, key: string): number {
  const raw = ownValue(value, key);
  if (typeof raw !== 'number') throw new TypeError(`${key} is not a number`);
  return raw;
}

function bool(value: Obj, key: string): boolean {
  const raw = ownValue(value, key);
  if (typeof raw !== 'boolean') throw new TypeError(`${key} is not a bool`);
  return raw;
}

function nullableString(value: Obj, key: string): string | null {
  const raw = ownValue(value, key);
  if (raw === null) return null;
  if (typeof raw !== 'string') throw new TypeError(`${key} is not a string`);
  return raw;
}

function headFrom(value: unknown): rules.Head {
  const object = asObj(value);
  return {
    generation: num(object, 'generation'),
    number: num(object, 'number'),
    hash: str(object, 'hash'),
  };
}

function pointFrom(value: unknown): rules.Point {
  const object = asObj(value);
  return { number: num(object, 'number'), hash: str(object, 'hash') };
}

function nullableHead(value: Obj, key: string): rules.Head | null {
  const raw = ownValue(value, key);
  return raw === null ? null : headFrom(raw);
}

function nullablePoint(value: Obj, key: string): rules.Point | null {
  const raw = ownValue(value, key);
  return raw === null ? null : pointFrom(raw);
}

function seenFrom(value: unknown): rules.Seen {
  const object = asObj(value);
  const restartsRaw = asObj(ownValue(object, 'restarts'));
  const restarts: { [key: string]: number } = Object.create(null) as {
    [key: string]: number;
  };
  for (const key of Object.keys(restartsRaw)) {
    restarts[key] = num(restartsRaw, key);
  }
  return {
    encrypted: bool(object, 'encrypted'),
    restarts,
  };
}

function sealsFrom(value: unknown): rules.Seals {
  const object = asObj(value);
  return {
    author_known: bool(object, 'author_known'),
    sealed: bool(object, 'sealed'),
    too_new: bool(object, 'too_new'),
    damaged: bool(object, 'damaged'),
  };
}

function listFactFromRaw(value: unknown): rules.ListFact {
  const object = asObj(value);
  const entriesRaw = ownValue(object, 'entries');
  if (!Array.isArray(entriesRaw)) throw new TypeError('entries');
  const entries: rules.Entry[] = entriesRaw.map((raw) => {
    const entry = asObj(raw);
    return {
      hash: str(entry, 'hash'),
      kind: str(entry, 'kind') as rules.EntryKind,
      role: str(entry, 'role') as rules.Role,
      device: str(entry, 'device'),
      seal: str(entry, 'seal'),
      by: str(entry, 'by'),
    };
  });
  const data: ListFactRaw = {
    generation: num(object, 'generation'),
    entries,
  };
  return listFactForTest(data);
}

function recordFactFromRaw(value: unknown): rules.RecordFact {
  const object = asObj(value);
  const data: RecordFactRaw = {
    number: num(object, 'number'),
    hash: str(object, 'hash'),
    kind: str(object, 'kind') as RecordFactRaw['kind'],
    user: str(object, 'user'),
    device: str(object, 'device'),
    generation: num(object, 'generation'),
    bytes: str(object, 'bytes'),
  };
  return recordFactForTest(data);
}

function headerFactFromRaw(value: Obj): rules.HeaderFact {
  const headsRaw = asObj(ownValue(value, 'heads'));
  const heads: HeaderFactRaw['heads'] = Object.create(null) as {
    [key: string]: rules.Head;
  };
  for (const key of Object.keys(headsRaw)) {
    heads[key] = headFrom(headsRaw[key]);
  }
  const data: HeaderFactRaw = {
    chat: str(value, 'chat'),
    with: str(value, 'with'),
    user: str(value, 'user'),
    device: str(value, 'device'),
    heads,
    record: pointFrom(ownValue(value, 'record')),
  };
  return headerFactForTest(data);
}

function noteFactFromRaw(value: Obj): rules.NoteFact {
  const chatsRaw = ownValue(value, 'chats');
  const peopleRaw = ownValue(value, 'people');
  if (!Array.isArray(chatsRaw) || !Array.isArray(peopleRaw)) {
    throw new TypeError('bad note');
  }
  const chats: NoteFactRaw['chats'] = chatsRaw.map((raw) => {
    if (!Array.isArray(raw)) throw new TypeError('bad chat');
    return [String(raw[0]), String(raw[1]), pointFrom(raw[2])];
  });
  const people: NoteFactRaw['people'] = peopleRaw.map((raw) => {
    if (!Array.isArray(raw)) throw new TypeError('bad person');
    const olderRaw = raw[2];
    if (!Array.isArray(olderRaw)) throw new TypeError('bad older heads');
    return [
      String(raw[0]),
      headFrom(raw[1]),
      olderRaw.map(headFrom),
    ];
  });
  return noteFactForTest({ chats, people, left_out: num(value, 'left_out') });
}

function consentFrom(value: unknown): rules.ConsentFact {
  const object = asObj(value);
  const data: ConsentFactRaw = {
    device: str(object, 'device'),
    identity: str(object, 'identity'),
  };
  return consentFactForTest(data);
}

function eventFromStep(step: Obj): rules.Event {
  const type = str(step, 'type');
  switch (type) {
    case 'lists': {
      const listsRaw = ownValue(step, 'lists');
      if (!Array.isArray(listsRaw)) throw new TypeError('lists');
      return {
        type: 'lists',
        user: str(step, 'user'),
        lists: listsRaw.map(listFactFromRaw),
        now: num(step, 'now'),
        clock: num(step, 'clock'),
      };
    }
    case 'bad_list':
      return {
        type: 'bad_list',
        user: str(step, 'user'),
        too_new: bool(step, 'too_new'),
      };
    case 'header':
      return { type: 'header', header: headerFactFromRaw(step) };
    case 'note':
      return { type: 'note', note: noteFactFromRaw(step) };
    case 'records': {
      const chainRaw = ownValue(step, 'chain');
      if (!Array.isArray(chainRaw)) throw new TypeError('chain');
      const restRaw = ownValue(step, 'rest');
      return {
        type: 'records',
        chat: str(step, 'chat'),
        with: str(step, 'with'),
        chain: chainRaw.map(recordFactFromRaw),
        rest: restRaw === null ? null : (restRaw as rules.Rest),
      };
    }
    case 'tap_turn':
      return {
        type: 'tap_turn',
        chat: str(step, 'chat'),
        with: str(step, 'with'),
        on: bool(step, 'on'),
      };
    case 'tap_cancel_turn':
      return {
        type: 'tap_cancel_turn',
        chat: str(step, 'chat'),
        with: str(step, 'with'),
      };
    case 'tap_write_readable':
      return {
        type: 'tap_write_readable',
        chat: str(step, 'chat'),
        with: str(step, 'with'),
        record: nullablePoint(step, 'record'),
      };
    case 'keys':
      return {
        type: 'keys',
        device: str(step, 'device'),
        seal: str(step, 'seal'),
      };
    case 'keys_readable':
      return { type: 'keys_readable', readable: bool(step, 'readable') };
    case 'tap_yes':
      return {
        type: 'tap_yes',
        device: str(step, 'device'),
        consent_for: consentFrom(ownValue(step, 'consent_for')),
        history: bool(step, 'history'),
      };
    case 'tap_no':
      return { type: 'tap_no', device: str(step, 'device') };
    case 'tap_remove':
      return { type: 'tap_remove', device: str(step, 'device') };
    case 'tap_send_history':
      return { type: 'tap_send_history', device: str(step, 'device') };
    case 'tap_sign_out':
      return { type: 'tap_sign_out' };
    case 'tap_sign_out_keep':
      return { type: 'tap_sign_out_keep' };
    case 'tap_sign_out_delete':
      return { type: 'tap_sign_out_delete' };
    case 'tap_that_was_me':
      return { type: 'tap_that_was_me' };
    case 'cancel_start_over':
      return { type: 'cancel_start_over' };
    case 'tap_start_over':
      return {
        type: 'tap_start_over',
        proven: bool(step, 'proven'),
        sealed: bool(step, 'sealed'),
        now: num(step, 'now'),
        clock: num(step, 'clock'),
      };
    case 'tap_make_recovery':
      return {
        type: 'tap_make_recovery',
        device: str(step, 'device'),
        native: bool(step, 'native'),
      };
    case 'recovery':
      return {
        type: 'recovery',
        device: str(step, 'device'),
        consent_for: consentFrom(ownValue(step, 'consent_for')),
      };
    case 'bad_seal':
      return { type: 'bad_seal', key: str(step, 'key') };
    case 'did':
      return { type: 'did', id: num(step, 'id') };
    case 'failed':
      return {
        type: 'failed',
        id: num(step, 'id'),
        why: str(step, 'why'),
      };
    case 'write':
      return {
        type: 'write',
        message: str(step, 'message'),
        chat: str(step, 'chat'),
        with: str(step, 'with'),
        seen: seenFrom(ownValue(step, 'seen')),
      };
    case 'tap_send':
      return {
        type: 'tap_send',
        message: str(step, 'message'),
        seen: seenFrom(ownValue(step, 'seen')),
      };
    case 'tap_retry':
      return { type: 'tap_retry', message: str(step, 'message') };
    case 'tap_use_server_devices': {
      const claimsRaw = ownValue(step, 'claims');
      if (!Array.isArray(claimsRaw)) throw new TypeError('claims');
      return {
        type: 'tap_use_server_devices',
        user: str(step, 'user'),
        head: nullableHead(step, 'head'),
        claims: claimsRaw.map(headFrom),
        claims_over: bool(step, 'claims_over'),
        offered: nullableHead(step, 'offered'),
        message: nullableString(step, 'message'),
      };
    }
    case 'refused':
      return {
        type: 'refused',
        message: str(step, 'message'),
        why: str(step, 'why') as rules.Refusal,
      };
    case 'done':
      return { type: 'done', message: str(step, 'message') };
    default:
      throw new TypeError(`unknown event ${type}`);
  }
}

function gateAnswer(gate: rules.Gate): unknown {
  if (gate.kind === 'blocked') {
    return { type: 'blocked', ...gate.blocked };
  }
  const plan = gate.plan;
  if (!plan.sealed()) return { type: 'send', sealed: false };
  const sealTo = plan
    .sealTo()
    .map(([user, device]) => [user, device] as [string, string])
    .sort(
      (a, b) =>
        compareCodePoints(a[0], b[0]) ||
        compareCodePoints(a[1], b[1]),
    );
  return {
    type: 'send',
    sealed: true,
    use: plan.key(),
    record: plan.record(),
    heads: plan.heads(),
    seal_to: sealTo,
  };
}

/** Save without counting the save, as the shared cases do. */
async function saveNoCount<T>(
  unsaved: rules.Unsaved<T>,
): Promise<{ state: rules.State; value: T }> {
  let stored = -1;
  const result = await unsaved.save(async (_text, _number, before) => {
    stored = before;
  });
  if (!result.ok) throw result.error;
  open(result.state).saves = stored;
  return { state: result.state, value: result.value };
}

function omitTasks(step: Obj): Obj {
  const out: Obj = Object.create(null) as Obj;
  for (const key of Object.keys(step)) {
    if (key !== 'tasks') out[key] = step[key];
  }
  return out;
}

async function runStep(
  state: rules.State,
  raw: Obj,
): Promise<{ state: rules.State; answer: unknown }> {
  const step = asObj(filled(omitTasks(raw)));
  const type = str(step, 'type');
  if (type === 'outgoing') {
    let answer: unknown = null;
    const repeatRaw = ownValue(step, 'repeat');
    const repeat =
      typeof repeatRaw === 'number' ? repeatRaw : 1;
    for (let i = 0; i < repeat; i++) {
      const saved = await saveNoCount(
        rules.outgoing(state, str(step, 'message'), num(step, 'now')),
      );
      state = saved.state;
      answer = gateAnswer(saved.value);
    }
    return { state, answer };
  }
  if (type === 'key_made') {
    const out = await saveNoCount(
      rules.outgoing(state, str(step, 'message'), num(step, 'now')),
    );
    state = out.state;
    if (out.value.kind === 'send') {
      const made = await saveNoCount(
        rules.keyMade(state, out.value.plan, str(step, 'key')),
      );
      state = made.state;
    }
    return { state, answer: null };
  }
  if (type === 'mode') {
    return { state, answer: rules.mode(state, str(step, 'chat')) };
  }
  if (type === 'chat_ids') {
    return { state, answer: [...rules.chatIds(state)].sort(compareCodePoints) };
  }
  if (type === 'drafts') {
    return { state, answer: [...rules.drafts(state)].sort(compareCodePoints) };
  }
  if (type === 'turning') {
    const turning = rules.chat(state, str(step, 'chat'))?.turning;
    return { state, answer: turning ? (turning.on ? 'on' : 'off') : null };
  }
  if (type === 'finishing') {
    return { state, answer: rules.finishing(state, str(step, 'chat')) };
  }
  if (type === 'finishing_unknown') {
    return { state, answer: rules.finishingUnknown(state) };
  }
  if (type === 'devices_offer') {
    return { state, answer: rules.devicesOffer(state, str(step, 'user')) };
  }
  if (type === 'opening') {
    return {
      state,
      answer: rules.opening(
        state,
        str(step, 'key'),
        sealsFrom(ownValue(step, 'found')),
      ),
    };
  }
  if (type === 'may_repair') {
    return {
      state,
      answer: rules.mayRepair(
        state,
        headFrom(ownValue(step, 'head')),
        str(step, 'target'),
      ),
    };
  }
  if (type === 'may_hand_over') {
    return {
      state,
      answer: rules.mayHandOver(
        state,
        headFrom(ownValue(step, 'head')),
        str(step, 'target'),
      ),
    };
  }
  if (type === 'is_app_device') {
    return {
      state,
      answer: rules.isAppDevice(
        state,
        str(step, 'user'),
        str(step, 'device'),
      ),
    };
  }
  if (type === 'is_app_device_at') {
    return {
      state,
      answer: rules.isAppDeviceAt(
        state,
        str(step, 'user'),
        headFrom(ownValue(step, 'head_')),
        str(step, 'device'),
      ),
    };
  }
  if (type === 'nobody_can_read') {
    return {
      state,
      answer: rules.nobodyCanRead(state, str(step, 'user')),
    };
  }
  if (type === 'seen') {
    return {
      state,
      answer: rules.seen(
        state,
        str(step, 'chat'),
        str(step, 'with'),
      ),
    };
  }
  if (type === 'ask_about') {
    return {
      state,
      answer: rules.askAbout(
        state,
        str(step, 'device'),
        consentFrom(ownValue(step, 'consent_for')),
      ),
    };
  }
  if (type === 'note_to_write') {
    return { state, answer: rules.note(state) };
  }
  if (type === 'note_owed') {
    return { state, answer: rules.noteOwed(state) };
  }
  const saved = await saveNoCount(rules.apply(state, eventFromStep(step)));
  return { state: saved.state, answer: saved.value };
}

function makeEntry(
  hash: string,
  kind: rules.EntryKind,
  device: string,
  by: string,
): rules.Entry {
  return {
    hash,
    kind,
    role: 'app',
    device,
    seal: `s-${device}`,
    by,
  };
}

function mineListFact(): rules.ListFact {
  return listFactForTest({
    generation: 10,
    entries: [
      makeEntry('f1', 'first', 'd1', 'd1'),
      makeEntry('a2', 'add', 'd2', 'd1'),
    ],
  });
}

function patsListFact(): rules.ListFact {
  return listFactForTest({
    generation: 20,
    entries: [
      makeEntry('g1', 'first', 'p1', 'p1'),
      makeEntry('g2', 'add', 'p2', 'p1'),
    ],
  });
}

function recordFact(
  number: number,
  hash: string,
  kind: rules.RecordKind,
  user: string,
): rules.RecordFact {
  const [device, generation] =
    user === 'me' ? ['d2', 10] : ['p1', 20];
  return recordFactForTest({
    number,
    hash,
    kind,
    user,
    device,
    generation,
    bytes: hash,
  });
}

async function runEvent(
  state: rules.State,
  event: rules.Event,
): Promise<rules.State> {
  return (await saveNoCount(rules.apply(state, event))).state;
}

async function readyState(): Promise<rules.State> {
  let state = rules.newState('me', 'd1', 's-d1');
  state = await runEvent(state, {
    type: 'lists',
    user: 'me',
    lists: [mineListFact()],
    now: 1000,
    clock: 1000,
  });
  state = await runEvent(state, {
    type: 'lists',
    user: 'pat',
    lists: [patsListFact()],
    now: 1000,
    clock: 1000,
  });
  state = await runEvent(state, {
    type: 'records',
    chat: 'c',
    with: 'pat',
    chain: [recordFact(1, 'r1', 'on', 'pat')],
    rest: null,
  });
  return state;
}

function deepFreeze<T>(value: T): T {
  if (typeof value === 'object' && value !== null) {
    const object = value as Obj;
    for (const key of Object.keys(object)) deepFreeze(object[key]);
    Object.freeze(value);
  }
  return value;
}

describe('e2ee rules shared cases', () => {
  it('replays every case of rules.json', async () => {
    const failures: string[] = [];
    let replayed = 0;
    for (const ruleCase of rulesFile.cases) {
      replayed++;
      const name = `${ruleCase.table} / ${ruleCase.name}`;
      let state: rules.State;
      if (ruleCase.start && ruleCase.start.state !== undefined) {
        const result = rules.load(filled(ruleCase.start.state));
        if (!result.ok) {
          const got = {
            error: result.error === 'tooNew' ? 'too_new' : 'damaged',
          };
          if (compact(ruleCase.then) !== compact(got)) {
            failures.push(`${name}: load ${compact(got)}`);
          }
          continue;
        }
        state = result.state;
      } else {
        const start = ruleCase.start ?? {};
        const device = start.device ?? 'd1';
        state = rules.newState(
          start.user ?? 'me',
          device,
          start.seal ?? `s-${device}`,
        );
      }
      for (let i = 0; i < ruleCase.given.length; i++) {
        const step = ruleCase.given[i];
        const run = await runStep(state, step);
        state = run.state;
        if (compact(step.tasks) !== compact(open(state).todo)) {
          failures.push(
            `${name}: tasks after given step ${i}: ${compact(open(state).todo)}`,
          );
        }
      }
      let answer: unknown = null;
      if (ruleCase.when !== null && ruleCase.when !== undefined) {
        const run = await runStep(state, ruleCase.when);
        state = run.state;
        answer = run.answer;
      }
      const loaded = rules.load(JSON.parse(JSON.stringify(open(state))));
      if (
        !loaded.ok ||
        compact(open(loaded.state)) !== compact(open(state))
      ) {
        failures.push(`${name}: the state does not load again`);
      }
      if (compact(ruleCase.then.answer) !== compact(answer)) {
        failures.push(`${name}: answer ${compact(answer)}`);
      }
      if (compact(ruleCase.then.tasks) !== compact(open(state).todo)) {
        failures.push(`${name}: tasks ${compact(open(state).todo)}`);
      }
      if (compact(ruleCase.then.state) !== compact(open(state))) {
        failures.push(`${name}: state ${compact(open(state))}`);
      }
    }
    expect(replayed).toBe(rulesFile.cases.length);
    expect(replayed).toBe(639);
    expect(failures.join('\n')).toBe('');
  });

  it('replays every written run with its state hash', async () => {
    const failures: string[] = [];
    let replayed = 0;
    for (const path of Object.keys(runModules).sort()) {
      replayed++;
      const life = JSON.parse(runModules[path]) as RunLife;
      let state = rules.newState(
        life.start.user,
        life.start.device,
        life.start.seal,
      );
      for (let i = 0; i < life.steps.length; i++) {
        const step = life.steps[i];
        const args: Obj = Object.create(null) as Obj;
        for (const key of Object.keys(step)) {
          if (key !== 'answer' && key !== 'sha' && key !== 'state') {
            args[key] = step[key];
          }
        }
        const run = await runStep(state, args);
        state = run.state;
        open(state).saves += 1;
        const at = `${path} step ${i} ${step.type}`;
        if (compact(run.answer) !== compact(step.answer)) {
          failures.push(`${at}: answer ${compact(run.answer)}`);
        }
        if (sha256Hex(compact(open(state))) !== step.sha) {
          failures.push(`${at}: sha ${sha256Hex(compact(open(state)))}`);
        }
        if (step.state !== undefined && compact(step.state) !== compact(open(state))) {
          failures.push(`${at}: state`);
        }
      }
      if (compact(life.end) !== compact(open(state))) {
        failures.push(`${path}: state at the end`);
      }
    }
    expect(replayed).toBe(Object.keys(runModules).length);
    expect(replayed).toBe(40);
    expect(failures.join('\n')).toBe('');
  });
});

describe('e2ee rules details', () => {
  it('never changes the state it was given', async () => {
    const state = await readyState();
    const given = open(state);
    const before = compact(given);
    deepFreeze(given);
    const seen = rules.seen(state, 'c', 'pat');
    const event: rules.Event = {
      type: 'write',
      message: 'm',
      chat: 'c',
      with: 'pat',
      seen,
    };
    deepFreeze(event);
    const written = await saveNoCount(rules.apply(state, event));
    expect(compact(given)).toBe(before);
    expect(compact(open(written.state))).not.toBe(before);
    const outState = written.state;
    const outGiven = open(outState);
    const outBefore = compact(outGiven);
    deepFreeze(outGiven);
    const gate = await saveNoCount(rules.outgoing(outState, 'm', 2000));
    expect(compact(outGiven)).toBe(outBefore);
    expect(gate.value.kind).toBe('send');
  });

  it('uses up unsaved and plans, and gives a failed save back', async () => {
    const base = rules.newState('me', 'd1', 's-d1');
    const unsaved = rules.apply(base, {
      type: 'keys_readable',
      readable: false,
    });
    const failed = await unsaved.save(async () => {
      throw new Error('disk full');
    });
    expect(failed.ok).toBe(false);
    if (!failed.ok) expect(failed.error).toBeInstanceOf(Error);
    let calls = 0;
    const saved = await unsaved.save(async (_text, number, stored) => {
      calls++;
      expect(number).toBe(1);
      expect(stored).toBe(0);
    });
    expect(calls).toBe(1);
    expect(saved.ok).toBe(true);
    if (saved.ok) {
      expect(rules.own(saved.state).unreadable).toBe(true);
      expect(saved.value).toEqual({ type: 'none' });
      expect(open(saved.state).saves).toBe(1);
    }
    await expect(unsaved.save(async () => {})).rejects.toThrow();

    let state = await readyState();
    state = await runEvent(state, {
      type: 'write',
      message: 'm',
      chat: 'c',
      with: 'pat',
      seen: rules.seen(state, 'c', 'pat'),
    });
    const out = await saveNoCount(rules.outgoing(state, 'm', 2000));
    state = out.state;
    expect(out.value.kind).toBe('send');
    if (out.value.kind !== 'send') return;
    const plan = out.value.plan;
    expect(plan.sealed()).toBe(true);
    expect(plan.key()).toBeNull();
    expect(plan.sealTo().length).toBe(4);
    expect(rules.stillGood(state, plan, 2000)).toBe(true);
    const first = rules.release(state, plan, 2000);
    expect(first.ok).toBe(false);
    expect(rules.stillGood(state, plan, 2000)).toBe(true);
    state = (await saveNoCount(rules.keyMade(state, plan, 'k1'))).state;
    const released = rules.release(state, plan, 2000);
    expect(released.ok).toBe(true);
    if (released.ok) {
      expect(released.release.message()).toBe('m');
      expect(released.release.key()).toBe('k1');
    }
    expect(() => plan.message()).toThrow();
    expect(() => rules.stillGood(state, plan, 2000)).toThrow();
    expect(() => rules.keyMade(state, plan, 'k2')).toThrow();
    expect(() => rules.release(state, plan, 2000)).toThrow();
  });

  it('gives the state out only after the put resolved', async () => {
    const base = rules.newState('me', 'd1', 's-d1');
    const unsaved = rules.apply(base, {
      type: 'keys_readable',
      readable: false,
    });
    let finish: () => void = () => {};
    let text = '';
    let done = false;
    const saving = unsaved
      .save((given) => {
        text = given;
        return new Promise<void>((resolve) => {
          finish = resolve;
        });
      })
      .then((result) => {
        done = true;
        return result;
      });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(done).toBe(false);
    expect((JSON.parse(text) as { saves: number }).saves).toBe(1);
    await expect(unsaved.save(async () => {})).rejects.toThrow('being saved');
    expect(done).toBe(false);
    finish();
    const saved = await saving;
    expect(saved.ok).toBe(true);
    if (saved.ok) expect(open(saved.state).saves).toBe(1);
    await expect(unsaved.save(async () => {})).rejects.toThrow('already saved');
  });

  it('sends the same number again after a put that failed', async () => {
    const unsaved = rules.apply(rules.newState('me', 'd1', 's-d1'), {
      type: 'keys_readable',
      readable: false,
    });
    const seen: [string, number, number][] = [];
    const rejected = new Error('rejected');
    const thrown = new Error('thrown');
    const puts: rules.Put[] = [
      () => Promise.reject(rejected),
      () => {
        throw thrown;
      },
      () => Promise.resolve(),
    ];
    const results: rules.SaveResult<rules.Answer>[] = [];
    for (const put of puts) {
      results.push(
        await unsaved.save((text, number, stored) => {
          seen.push([text, number, stored]);
          return put(text, number, stored);
        }),
      );
    }
    expect(results.map((result) => result.ok)).toEqual([false, false, true]);
    const [first, second] = results;
    if (first.ok || second.ok) return;
    expect(first.error).toBe(rejected);
    expect(second.error).toBe(thrown);
    expect(first.unsaved).toBe(unsaved);
    expect(second.unsaved).toBe(unsaved);
    expect(seen.map(([, number, stored]) => [number, stored])).toEqual([
      [1, 0],
      [1, 0],
      [1, 0],
    ]);
    expect(seen[2][0]).toBe(seen[0][0]);
  });

  it('writes a text that reads back as the state it gives out', async () => {
    let state = await readyState();
    state = await runEvent(state, {
      type: 'write',
      message: '__proto__',
      chat: 'toJSON',
      with: 'pat',
      seen: rules.seen(state, 'toJSON', 'pat'),
    });
    state = await runEvent(state, { type: 'bad_seal', key: '\ud83d' });
    let text = '';
    const result = await rules
      .apply(state, { type: 'bad_seal', key: 'k' })
      .save(async (given) => {
        text = given;
      });
    if (!result.ok) throw result.error;
    const loaded = rules.load(JSON.parse(text));
    expect(loaded.ok).toBe(true);
    if (loaded.ok) expect(open(loaded.state)).toStrictEqual(open(result.state));
  });

  it('gives out copies: changing one leaves the state as it was', async () => {
    let state = await readyState();
    state = await runEvent(state, {
      type: 'write',
      message: 'm',
      chat: 'c',
      with: 'pat',
      seen: rules.seen(state, 'c', 'pat'),
    });
    state = await runEvent(state, { type: 'bad_seal', key: 'k' });
    const before = compact(open(state));
    const spoil = (value: unknown): void => {
      if (typeof value !== 'object' || value === null) return;
      const object = value as { [key: string]: unknown };
      for (const key of Object.keys(object)) {
        spoil(object[key]);
        const held = object[key];
        if (typeof held === 'string') object[key] = 'spoilt';
        if (typeof held === 'number') object[key] = 99;
        if (typeof held === 'boolean') object[key] = !held;
      }
      if (Array.isArray(value)) value.length = 0;
    };
    const given = [
      rules.own(state),
      rules.chat(state, 'c'),
      rules.person(state, 'me'),
      rules.person(state, 'pat'),
      rules.draft(state, 'm'),
      rules.todo(state),
      rules.seen(state, 'c', 'pat'),
      rules.mode(state, 'c'),
      rules.note(state),
      rules.addedBy(state, 'd1'),
    ];
    expect(open(state).todo.length).toBeGreaterThan(0);
    given.forEach(spoil);
    expect(compact(open(state))).toBe(before);

    const out = await saveNoCount(rules.outgoing(state, 'm', 2000));
    expect(out.value.kind).toBe('send');
    if (out.value.kind !== 'send') return;
    const plan = out.value.plan;
    const read = () => compact([plan.record(), plan.heads(), plan.sealTo()]);
    const planned = read();
    spoil(plan.record());
    spoil(plan.heads());
    spoil(plan.sealTo());
    expect(read()).toBe(planned);
    expect(compact(open(out.state))).toBe(before);
  });

  it('is safe for __proto__, constructor and toString as ids', async () => {
    let state = rules.newState('me', 'd1', 's-d1');
    const list = listFactForTest({
      generation: 10,
      entries: [
        makeEntry('f1', 'first', 'constructor', '__proto__'),
      ],
    });
    state = await runEvent(state, {
      type: 'lists',
      user: '__proto__',
      lists: [list],
      now: 1000,
      clock: 1000,
    });
    expect(
      Object.prototype.hasOwnProperty.call(open(state).people, '__proto__'),
    ).toBe(true);
    expect(open(state).people['__proto__'].lists.length).toBe(1);
    expect(open(state).people['constructor']).toBeUndefined();
    expect(open(state).people['toString']).toBeUndefined();
    expect(Object.getPrototypeOf(open(state).people)).toBeNull();
    expect(({}).toString).toBe(Object.prototype.toString);
    const seen = rules.seen(state, '__proto__', 'constructor');
    state = await runEvent(state, {
      type: 'write',
      message: '__proto__',
      chat: '__proto__',
      with: 'constructor',
      seen,
    });
    expect(
      Object.prototype.hasOwnProperty.call(open(state).outbox, '__proto__'),
    ).toBe(true);
    expect(
      Object.prototype.hasOwnProperty.call(open(state).chats, '__proto__'),
    ).toBe(true);
    state = await runEvent(state, { type: 'bad_seal', key: '__proto__' });
    expect(
      Object.prototype.hasOwnProperty.call(open(state).own.bad_seals, '__proto__'),
    ).toBe(true);
    expect(rules.own(state).bad_seals['__proto__']).toBe(1);
    const loaded = rules.load(JSON.parse(JSON.stringify(open(state))));
    expect(loaded.ok).toBe(true);
    if (loaded.ok) {
      expect(compact(open(loaded.state))).toBe(compact(open(state)));
      expect(
        Object.prototype.hasOwnProperty.call(open(loaded.state).people, '__proto__'),
      ).toBe(true);
      expect(Object.getPrototypeOf(open(loaded.state).people)).toBeNull();
    }
  });

  it('refuses newer, damaged and over-large saved states', async () => {
    const base = JSON.parse(
      JSON.stringify(open(rules.newState('me', 'd1', 's-d1'))),
    ) as Obj;

    const fresh = rules.load(base);
    expect(fresh.ok).toBe(true);
    if (fresh.ok) {
      expect(compact(open(fresh.state))).toBe(
        compact(open(rules.newState('me', 'd1', 's-d1'))),
      );
    }

    const newer = { ...base, v: 4 };
    const tooNew = rules.load(newer);
    expect(tooNew).toEqual({ ok: false, error: 'tooNew' });

    const damagedValues: Obj[] = [
      { ...base, v: 1 },
      { ...base, v: '2' },
      { ...base, v: null },
      { ...base, saves: 9007199254740992 },
      { ...base, next_task: -1 },
      { ...base, next_task: 1.5 },
      { ...base, extra: 9007199254740992 },
    ];
    for (const damaged of damagedValues) {
      expect(rules.load(damaged)).toEqual({ ok: false, error: 'damaged' });
    }
    const withExtra = rules.load({ ...base, extra: 'ignored' });
    expect(withExtra.ok).toBe(true);
    if (withExtra.ok) {
      expect(compact(open(withExtra.state))).toBe(compact(base));
    }

    const missing = JSON.parse(JSON.stringify(base)) as Obj;
    delete missing.own;
    expect(rules.load(missing)).toEqual({ ok: false, error: 'damaged' });

    const noSaves = JSON.parse(JSON.stringify(base)) as Obj;
    const ownObject = noSaves.own as Obj;
    delete ownObject.starting;
    expect(rules.load(noSaves)).toEqual({ ok: false, error: 'damaged' });

    const maxed = JSON.parse(JSON.stringify(base)) as Obj;
    maxed.next_task = rules.MAX_NUMBER;
    maxed.saves = rules.MAX_NUMBER;
    expect(rules.load(maxed).ok).toBe(true);
  });

  it('types facts and plans as branded', async () => {
    // @ts-expect-error a list fact is made only by ListFact's constructor
    const list: rules.ListFact = { generation: 1, entries: [] };
    // @ts-expect-error a record fact is made only by readRecords
    const record: rules.RecordFact = { number: 1, hash: 'h', kind: 'on', user: 'me', device: 'd1', generation: 10, bytes: '' };
    // @ts-expect-error a header fact is made only by HeaderFact.of
    const header: rules.HeaderFact = { chat: 'c', with: 'pat', user: 'me', device: 'd1', heads: {}, record: { number: 1, hash: 'h' } };
    // @ts-expect-error a note fact is made only by NoteFact.of
    const note: rules.NoteFact = { chats: [], people: [] };
    // @ts-expect-error a consent fact is made only by ConsentFact.of
    const consent: rules.ConsentFact = { device: 'd3', identity: 'f1' };
    void list;
    void record;
    void header;
    void note;
    void consent;
    expect(typeof planTypeChecks).toBe('function');
  });
});

function planTypeChecks(real: rules.Plan): void {
  // @ts-expect-error Plan is a type only
  new rules.Plan();
  // @ts-expect-error a plan cannot be built by hand
  const made: rules.Plan = { message: () => 'm', sealed: () => false, key: () => null, record: () => null, heads: () => null, sealTo: () => [] };
  // @ts-expect-error a plan cannot be copied by hand
  const copy: rules.Plan = { ...real };
  void made;
  void copy;
}
