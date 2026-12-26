/**
 * "Mike's replay includes voices": who in the call you are in keeps its voices for a replay (`recordsVoices` in
 * voice presence; absent means no), and what of that has been shown.
 *
 * Once per person per call: a dismissed person stays dismissed until you leave that call, even if their replay
 * stops and starts again (the mark on them still shows it). A reconnect keeps the call, so nothing repeats. What
 * was dismissed and announced is kept here, apart from the screens, which come and go during a call.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useContext, useEffect, useMemo, useSyncExternalStore } from 'react';
import { VoiceSessionType, VoiceStateContext, type VoiceState } from '../contexts/VoiceContext';
import { useCallPresenceUsers, type PresenceCall } from '../hooks/useCallPresenceUsers';
import { useCurrentUser } from '../hooks/useCurrentUser';

export const OWN_REPLAY_LINE = 'Your replay includes voices';

export function replayLine(name: string): string {
  return `${name}'s replay includes voices`;
}

/** The sentence for a person's mark, or undefined when their app keeps no voices. */
export function replayMarkLine(
  person: { id: string; name: string; recordsVoices?: boolean },
  youId: string | null | undefined,
): string | undefined {
  if (!person.recordsVoices) return undefined;
  return person.id === youId ? OWN_REPLAY_LINE : replayLine(person.name);
}

export interface ReplayPerson {
  id: string;
  name: string;
}

interface Seen {
  callKey: string | null;
  /** The others in the call whose replay includes voices. */
  people: readonly ReplayPerson[];
  dismissed: ReadonlySet<string>;
  announced: ReadonlySet<string>;
}

const NOTHING: Seen = { callKey: null, people: [], dismissed: new Set(), announced: new Set() };
let seen: Seen = NOTHING;
const listeners = new Set<() => void>();

function set(next: Seen): void {
  seen = next;
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** For tests: forget what was shown. */
export function resetReplayNotice(): void {
  set(NOTHING);
}

/** The call you are in; a reconnect keeps it. */
function currentCall(state: VoiceState | null): PresenceCall | null {
  if (!state) return null;
  if (state.contextType === VoiceSessionType.Dm) {
    return state.currentDmGroupId ? { kind: 'dm', id: state.currentDmGroupId } : null;
  }
  return state.currentChannelId ? { kind: 'channel', id: state.currentChannelId } : null;
}

/**
 * What the notice says now, and putting it away. It reads only what the host found, so the pieces that show it
 * need no query or voice context of their own.
 */
export function useReplayNotice(): { people: readonly ReplayPerson[]; dismiss(): void } {
  const state = useSyncExternalStore(subscribe, () => seen);
  const people = useMemo(() => state.people.filter((person) => !state.dismissed.has(person.id)), [state]);
  const dismiss = useCallback(() => {
    set({ ...seen, dismissed: new Set([...seen.dismissed, ...seen.people.map((person) => person.id)]) });
  }, []);
  return { people, dismiss };
}

/**
 * Mounted once, above the screens: reads who in your call records voices, says each new person's sentence once
 * (`announce`, a polite screen-reader message), and forgets everything when the call is left.
 */
export function useReplayNoticeHost(announce: (text: string) => void): void {
  // Optional: outside the voice providers (a story, a piece's test) there is no call.
  const call = currentCall(useContext(VoiceStateContext));
  const callKey = call ? `${call.kind}:${call.id}` : null;
  const users = useCallPresenceUsers(call);
  const { user } = useCurrentUser();
  const youId = user?.id;
  const others = useMemo(
    () =>
      // Until your own id is known, nobody: you are never told about your own replay.
      youId
        ? users
            .filter((u) => u.recordsVoices === true && u.id !== youId)
            .map((u) => ({ id: u.id, name: u.displayName || u.username }))
        : [],
    [users, youId],
  );
  useEffect(() => {
    if (!callKey) {
      if (seen !== NOTHING) set(NOTHING);
      return;
    }
    const before = seen.callKey === callKey ? seen : { ...NOTHING, callKey };
    const fresh = others.filter((person) => !before.announced.has(person.id));
    set({
      ...before,
      people: others,
      announced: fresh.length ? new Set([...before.announced, ...fresh.map((person) => person.id)]) : before.announced,
    });
    if (fresh.length) announce(fresh.map((person) => replayLine(person.name)).join('. '));
  }, [callKey, others, announce]);
}
