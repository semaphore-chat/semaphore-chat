/**
 * What comes in from the app is checked before anything changes: whole numbers,
 * strings, booleans, and null where null is meant. A bad value is a TypeError.
 */
import { realFact } from './facts';
import type { Seen, Seals } from './outgoing';
import { MAX_NUMBER, type Event, type Head, type Point } from './types';

function bad(name: string): never {
  throw new TypeError(`bad ${name}`);
}

export function checkNumber(value: unknown, name: string): void {
  if (
    typeof value !== 'number' ||
    !Number.isInteger(value) ||
    value < 0 ||
    value > MAX_NUMBER
  ) {
    bad(name);
  }
}

export function checkText(value: unknown, name: string): void {
  if (typeof value !== 'string') bad(name);
}

function checkFlag(value: unknown, name: string): void {
  if (typeof value !== 'boolean') bad(name);
}

function checkObject(value: unknown, name: string): void {
  if (typeof value !== 'object' || value === null) bad(name);
}

export function checkHead(head: Head, name: string): void {
  checkObject(head, name);
  checkNumber(head.generation, `${name}.generation`);
  checkNumber(head.number, `${name}.number`);
  checkText(head.hash, `${name}.hash`);
}

function checkPoint(point: Point, name: string): void {
  checkObject(point, name);
  checkNumber(point.number, `${name}.number`);
  checkText(point.hash, `${name}.hash`);
}

function checkSeen(seen: Seen): void {
  checkObject(seen, 'seen');
  checkFlag(seen.encrypted, 'seen.encrypted');
  checkObject(seen.restarts, 'seen.restarts');
  for (const count of Object.values(seen.restarts)) {
    checkNumber(count, 'seen.restarts');
  }
}

export function checkSeals(found: Seals): void {
  checkObject(found, 'found');
  checkFlag(found.author_known, 'found.author_known');
  checkFlag(found.sealed, 'found.sealed');
  checkFlag(found.too_new, 'found.too_new');
  checkFlag(found.damaged, 'found.damaged');
}

export function checkEvent(event: Event): void {
  checkObject(event, 'event');
  switch (event.type) {
    case 'lists':
      checkText(event.user, 'user');
      for (const list of event.lists) realFact('list', list);
      checkNumber(event.now, 'now');
      checkNumber(event.clock, 'clock');
      return;
    case 'bad_list':
      checkText(event.user, 'user');
      checkFlag(event.too_new, 'too_new');
      return;
    case 'header':
      realFact('header', event.header);
      return;
    case 'note':
      realFact('note', event.note);
      return;
    case 'records':
      checkText(event.chat, 'chat');
      checkText(event.with, 'with');
      for (const record of event.chain) realFact('record', record);
      if (
        event.rest !== null &&
        event.rest !== 'unchecked' &&
        event.rest !== 'too_new'
      ) {
        bad('rest');
      }
      return;
    case 'tap_turn':
      checkText(event.chat, 'chat');
      checkText(event.with, 'with');
      checkFlag(event.on, 'on');
      return;
    case 'tap_cancel_turn':
      checkText(event.chat, 'chat');
      checkText(event.with, 'with');
      return;
    case 'tap_write_readable':
      checkText(event.chat, 'chat');
      checkText(event.with, 'with');
      if (event.record !== null) checkPoint(event.record, 'record');
      return;
    case 'keys':
      checkText(event.device, 'device');
      checkText(event.seal, 'seal');
      return;
    case 'keys_readable':
      checkFlag(event.readable, 'readable');
      return;
    case 'tap_yes':
      checkText(event.device, 'device');
      realFact('consent', event.consent_for);
      checkFlag(event.history, 'history');
      return;
    case 'tap_no':
    case 'tap_remove':
    case 'tap_send_history':
      checkText(event.device, 'device');
      return;
    case 'tap_sign_out':
    case 'tap_sign_out_keep':
    case 'tap_sign_out_delete':
    case 'tap_that_was_me':
    case 'cancel_start_over':
      return;
    case 'tap_start_over':
      checkFlag(event.proven, 'proven');
      checkFlag(event.sealed, 'sealed');
      checkNumber(event.now, 'now');
      checkNumber(event.clock, 'clock');
      return;
    case 'tap_make_recovery':
      checkText(event.device, 'device');
      checkFlag(event.native, 'native');
      return;
    case 'recovery':
      checkText(event.device, 'device');
      realFact('consent', event.consent_for);
      return;
    case 'bad_seal':
      checkText(event.key, 'key');
      return;
    case 'did':
      checkNumber(event.id, 'id');
      return;
    case 'failed':
      checkNumber(event.id, 'id');
      checkText(event.why, 'why');
      return;
    case 'write':
      checkText(event.message, 'message');
      checkText(event.chat, 'chat');
      checkText(event.with, 'with');
      checkSeen(event.seen);
      return;
    case 'tap_send':
      checkText(event.message, 'message');
      checkSeen(event.seen);
      return;
    case 'tap_retry':
    case 'done':
      checkText(event.message, 'message');
      return;
    case 'tap_use_server_devices':
      checkText(event.user, 'user');
      if (event.head !== null) checkHead(event.head, 'head');
      for (const claim of event.claims) checkHead(claim, 'claims');
      checkFlag(event.claims_over, 'claims_over');
      if (event.offered !== null) checkHead(event.offered, 'offered');
      if (event.message !== null) checkText(event.message, 'message');
      return;
    case 'refused':
      checkText(event.message, 'message');
      if (event.why !== 'stale' && event.why !== 'encrypted') bad('why');
      return;
    default:
      bad('event');
  }
}
