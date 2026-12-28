/**
 * What the app reads from a state. Each takes the handle and leaves it usable;
 * what comes out is a copy.
 */
import { checkHead, checkNumber, checkSeals, checkText } from './checks';
import { finishing as finishingData, mode as modeOfData, type Mode } from './chat';
import { realFact, type ConsentFact, type Note } from './facts';
import { makeHandle, readState, type State } from './handle';
import {
  isAppDevice as isAppDeviceData,
  isAppDeviceAt as isAppDeviceAtData,
  mayHandOver as mayHandOverData,
  mayRepair as mayRepairData,
  nobodyCanRead as nobodyCanReadData,
  devicesOffer as devicesOfferData,
  type DevicesOffer,
  opening as openingData,
  seen as seenData,
  type Opening,
  type Seals,
  type Seen,
} from './outgoing';
import { askAbout as askAboutData, note as noteData, noteOwed as noteOwedData, type Ask } from './own';
import * as data from './state';
import type {
  Chat,
  Draft,
  Head,
  Id,
  Mark,
  Own,
  Person,
  Record,
  StoppedBy,
  Task,
} from './types';

export function newState(user: Id, device: Id, seal: Mark): State {
  checkText(user, 'user');
  checkText(device, 'device');
  checkText(seal, 'seal');
  return makeHandle(data.newState(user, device, seal));
}

export function own(state: State): Own {
  return data.own(readState(state));
}

export function devicesOffer(state: State, user: Id): DevicesOffer | null {
  checkText(user, 'user');
  return devicesOfferData(readState(state), user);
}

export function chat(state: State, chatId: Id): Chat | null {
  checkText(chatId, 'chat');
  return data.chatOf(readState(state), chatId);
}

/** The chats this device knows of. */
export function chatIds(state: State): Id[] {
  return Object.keys(readState(state).chats);
}

/** Whether this device can't tell yet if a chat it knows of is encrypted. */
export function finishing(state: State, chatId: Id): boolean {
  checkText(chatId, 'chat');
  const found = readState(state);
  const entry = data.chatOf(found, chatId);
  return entry !== null && finishingData(found, entry);
}

/** The messages being sent. */
export function drafts(state: State): Id[] {
  return Object.keys(readState(state).outbox);
}

/** What `finishing` says of a chat nothing is known of yet. */
export function finishingUnknown(state: State): boolean {
  return finishingData(readState(state), { was_on: false, let_go: false } as Chat);
}

export function person(state: State, user: Id): Person | null {
  checkText(user, 'user');
  return data.personOf(readState(state), user);
}

export function draft(state: State, message: Id): Draft | null {
  checkText(message, 'message');
  return data.draftOf(readState(state), message);
}

export function todo(state: State): readonly Task[] {
  return data.todo(readState(state));
}

export function stoppedBy(state: State): StoppedBy | null {
  return data.stoppedBy(readState(state));
}

export function addedBy(state: State, device: Id): Id[] {
  checkText(device, 'device');
  return data.addedBy(readState(state), device);
}

export function counts(state: State, record: Record): boolean {
  checkText(record.kind, 'record.kind');
  checkText(record.user, 'record.user');
  checkText(record.device, 'record.device');
  checkNumber(record.generation, 'record.generation');
  return data.counts(readState(state), record);
}

export function mode(state: State, chatId: Id): Mode {
  checkText(chatId, 'chat');
  return modeOfData(readState(state), chatId);
}

export function seen(state: State, chatId: Id, withId: Id): Seen {
  checkText(chatId, 'chat');
  checkText(withId, 'with');
  return seenData(readState(state), chatId, withId);
}

export function askAbout(state: State, device: Id, consent: ConsentFact): Ask {
  checkText(device, 'device');
  realFact('consent', consent);
  return askAboutData(readState(state), device, consent);
}

export function note(state: State): Note {
  return noteData(readState(state));
}

export function noteOwed(state: State): boolean {
  return noteOwedData(readState(state));
}

export function nobodyCanRead(state: State, user: Id): boolean {
  checkText(user, 'user');
  return nobodyCanReadData(readState(state), user);
}

export function mayHandOver(state: State, ownHead: Head, target: Id): boolean {
  checkHead(ownHead, 'head');
  checkText(target, 'target');
  return mayHandOverData(readState(state), ownHead, target);
}

export function mayRepair(state: State, ownHead: Head, target: Id): boolean {
  checkHead(ownHead, 'head');
  checkText(target, 'target');
  return mayRepairData(readState(state), ownHead, target);
}

export function isAppDevice(state: State, user: Id, device: Id): boolean {
  checkText(user, 'user');
  checkText(device, 'device');
  return isAppDeviceData(readState(state), user, device);
}

export function isAppDeviceAt(
  state: State,
  user: Id,
  head: Head,
  device: Id,
): boolean {
  checkText(user, 'user');
  checkHead(head, 'head');
  checkText(device, 'device');
  return isAppDeviceAtData(readState(state), user, head, device);
}

export function opening(state: State, key: Mark, found: Seals): Opening {
  checkText(key, 'key');
  checkSeals(found);
  return openingData(readState(state), key, found);
}
