/**
 * Applying events: the one entry point that changes a state, and the goals
 * that put the tasks to do in order after every event.
 */
import {
  actionLeaving,
  actionRank,
  mapDelete,
  mapGet,
  mapKeysSorted,
  sameValue,
  unreachable,
  type Action,
  type Answer,
  type Event,
  type StateData,
} from './types';
import { checkEvent } from './checks';
import { readState, takeState, type State } from './handle';
import {
  cloneState,
  dropTasks,
  readableKeys,
  isRemoving,
  removingActive,
  tell,
  task,
  vouches,
} from './state';
import { clonePoint, recordPoint } from './model';
import { tapCancelTurn, tapTurn, tapWriteReadable, records } from './chat';
import { header } from './header';
import { badList, lists } from './person';
import {
  badSeal,
  keysMade,
  leave,
  recovery,
  takeNote,
  tapMakeRecovery,
  tapNo,
  tapRemove,
  refusals,
  tapSendHistory,
  tapSignOut,
  tapStartOver,
  cancelStartOver,
  tapYes,
} from './own';
import {
  doneEvent,
  refusedEvent,
  retryEvent,
  tapSendEvent,
  tapUseServerDevicesEvent,
  writeEvent,
} from './outgoing';
import { makeUnsaved, type Unsaved } from './save';

function did(state: StateData, id: number): void {
  state.todo = state.todo.filter((item) => item.id !== id);
}

function failed(state: StateData, id: number, why: string): void {
  const item = state.todo.find((candidate) => candidate.id === id);
  if (item === undefined) return;
  const action = item.do;
  did(state, id);
  if (action.type === 'add_entry') {
    mapDelete(state.own.adding, action.device);
  } else if (action.type === 'sign_record') {
    const chat = mapGet(state.chats, action.chat);
    if (chat !== undefined) chat.turning = null;
    if (action.on) {
      tell(state, {
        type: 'could_not_turn_on',
        chat: action.chat,
        why,
      });
    } else {
      tell(state, { type: 'could_not_turn_off', chat: action.chat });
    }
  } else if (
    action.type === 'hand_back_records' &&
    why === 'signer_unknown' &&
    readableKeys(state)
  ) {
    const entry = mapGet(state.chats, action.chat);
    const from = action.from;
    if (
      entry !== undefined &&
      Number.isInteger(from) &&
      from >= 0 &&
      from <= entry.records.length
    ) {
      const after =
        from === 0 ? null : recordPoint(entry.records[from - 1]);
      entry.turning = { on: true, after, instead: true };
    }
  }
}

/** 2.2: no note for a device that is being removed or got a No. */
function dropUnwantedNotes(state: StateData): void {
  state.todo = state.todo.filter(
    (item) =>
      item.do.type !== 'write_note' ||
      (!isRemoving(state, item.do.device) &&
        !state.own.refused.includes(item.do.device)),
  );
}

/** 2.2, "Goals make tasks": at the end of every event. */
function goals(state: StateData): void {
  refusals(state);
  dropUnwantedNotes(state);
  const wanted: Action[] = [];
  if (readableKeys(state)) {
    for (const device of removingActive(state)) {
      wanted.push({ type: 'remove_entry', device });
    }
    if (vouches(state)) {
      for (const device of mapKeysSorted(state.own.adding)) {
        wanted.push({ type: 'add_entry', device });
      }
    }
    for (const chatId of mapKeysSorted(state.chats)) {
      const entry = mapGet(state.chats, chatId);
      if (
        entry !== undefined &&
        entry.turning !== null &&
        entry.rest === null
      ) {
        wanted.push({
          type: 'sign_record',
          chat: chatId,
          on: entry.turning.on,
          after:
            entry.turning.after === null
              ? null
              : clonePoint(entry.turning.after),
        });
      }
    }
  }
  if (
    state.own.starting !== null &&
    state.own.status === 'unstarted' &&
    !state.todo.some((item) => item.do.type === 'new_keys')
  ) {
    wanted.push({
      type: 'start_list',
      generation: state.own.starting,
      proof: true,
    });
  }
  dropTasks(state, (action) => {
    const managed =
      action.type === 'remove_entry' ||
      action.type === 'add_entry' ||
      action.type === 'sign_record' ||
      (action.type === 'start_list' && action.proof);
    return managed && !wanted.some((item) => sameValue(item, action));
  });
  for (const action of wanted) task(state, action);
  state.todo.sort(
    (a, b) =>
      actionRank(a.do) - actionRank(b.do) || a.id - b.id,
  );
  if (state.own.status === 'removed') {
    dropTasks(state, (action) => !actionLeaving(action));
  }
}

/** A send or a tap that names somebody else than the one the chat is held with. */
function namesAnother(state: StateData, event: Event): boolean {
  if (
    event.type !== 'tap_turn' &&
    event.type !== 'tap_cancel_turn' &&
    event.type !== 'tap_write_readable' &&
    event.type !== 'write'
  ) {
    return false;
  }
  const held = mapGet(state.chats, event.chat)?.with ?? '';
  return held !== '' && held !== event.with;
}

function dispatch(state: StateData, event: Event): Answer {
  if (namesAnother(state, event)) return { type: 'other_person' };
  switch (event.type) {
    case 'lists':
      lists(state, event.user, event.lists, event.now, event.clock);
      break;
    case 'bad_list':
      badList(state, event.user, event.too_new);
      break;
    case 'header':
      header(state, event.header);
      break;
    case 'note':
      takeNote(state, event.note);
      break;
    case 'records':
      records(state, event.chat, event.with, event.chain, event.rest);
      break;
    case 'tap_turn':
      tapTurn(state, event.chat, event.with, event.on);
      break;
    case 'tap_cancel_turn':
      tapCancelTurn(state, event.chat, event.with);
      break;
    case 'tap_write_readable':
      return tapWriteReadable(
        state,
        event.chat,
        event.with,
        event.record,
      );
    case 'keys':
      keysMade(state, event.device, event.seal);
      break;
    case 'keys_readable':
      state.own.unreadable = !event.readable;
      break;
    case 'tap_yes':
      return tapYes(
        state,
        event.device,
        event.consent_for,
        event.history,
      );
    case 'tap_no':
      tapNo(state, event.device);
      break;
    case 'tap_remove':
      return tapRemove(state, event.device);
    case 'tap_send_history':
      tapSendHistory(state, event.device);
      break;
    case 'tap_sign_out':
      return tapSignOut(state);
    case 'tap_sign_out_keep':
      return { type: 'sign_out' };
    case 'tap_sign_out_delete':
      leave(state, state.own.status === 'listed');
      break;
    case 'tap_that_was_me':
      if (state.own.status === 'stopped') {
        task(state, { type: 'new_keys', keep_old: true });
      }
      break;
    case 'cancel_start_over':
      cancelStartOver(state);
      break;
    case 'tap_start_over':
      return tapStartOver(
        state,
        event.proven,
        event.sealed,
        event.now,
        event.clock,
      );
    case 'tap_make_recovery':
      return tapMakeRecovery(state, event.device, event.native);
    case 'recovery':
      return recovery(state, event.device, event.consent_for);
    case 'bad_seal':
      badSeal(state, event.key);
      break;
    case 'did':
      did(state, event.id);
      break;
    case 'failed':
      failed(state, event.id, event.why);
      break;
    case 'write':
      writeEvent(
        state,
        event.message,
        event.chat,
        event.with,
        event.seen,
      );
      break;
    case 'tap_send':
      tapSendEvent(state, event.message, event.seen);
      break;
    case 'tap_retry':
      retryEvent(state, event.message);
      break;
    case 'tap_use_server_devices':
      return tapUseServerDevicesEvent(
        state,
        event.user,
        event.head,
        event.claims,
        event.claims_over,
        event.offered,
        event.message,
      );
    case 'refused':
      refusedEvent(state, event.message, event.why);
      break;
    case 'done':
      doneEvent(state, event.message);
      break;
    default:
      return unreachable(event);
  }
  return { type: 'none' };
}

/** Use up the state, apply an event, and give a new one once saved. */
export function apply(state: State, event: Event): Unsaved<Answer> {
  readState(state);
  checkEvent(event);
  const working = cloneState(takeState(state));
  const answer = dispatch(working, event);
  goals(working);
  return makeUnsaved(working, answer);
}
