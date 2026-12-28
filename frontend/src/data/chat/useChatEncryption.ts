/**
 * A DM as far as encryption goes (#1576): what the device says of it, and the
 * taps. Every screen of an encrypted chat reads this.
 *
 * Headless: no UI imports.
 */
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import type { NoEngineAnswer } from '../../e2ee/chat/withoutEngine';
import type { DevicesOffer, Point } from '../../e2ee/rules';
import type { ChatView as DeviceChatView, E2eeSnapshot, TapAnswer } from '../../e2ee/device';
import { useE2eeSource, useE2eeView, type E2eeSource } from '../e2eeDevices';
import { usePublicSettings } from '../auth';
import { boxFor, detailsFor, encryptedChat, noEngineOf, type Box, type ChatKind, type Details } from './encryptionModel';
import * as words from './encryptionWords';

/**
 * "Write without encryption": the one place the choice is made. It is asked per
 * chat; `record` is the last one the screen showed, or null while this device
 * is finishing setup (with `engine` false: a browser where no engine can run).
 */
export function writeWithoutEncryption(
  source: E2eeSource,
  { chat, other, me, record, engine }: { chat: string; other: string; me: string; record: Point | null; engine: boolean },
): Promise<TapAnswer | null> {
  if (engine) return source.writeReadable(chat, other, record);
  source.allowWithoutEngine(me, chat);
  return Promise.resolve({ type: 'none' });
}

export interface ChatEncryption {
  readonly snapshot: E2eeSnapshot;
  readonly view: DeviceChatView | null;
  readonly box: Box;
  readonly details: Details | null;
  /** The header says "Encrypted". */
  readonly marked: boolean;
  /** What can be done in this chat; read in one place per control. */
  readonly can: { readonly files: boolean; readonly gif: boolean; readonly react: boolean };
  /** A tap is under way. */
  readonly busy: boolean;
  turn(on: boolean): Promise<void>;
  cancelTurn(): Promise<void>;
  /**
   * For what was shown: a changed list answers `stale` and nothing is taken. `message`: the unsent one it was
   * pressed under, which is not asked about these devices again.
   */
  useServerDevices(offer: DevicesOffer, message?: string): Promise<void>;
  /** For what is drawn: a changed chat answers `stale` and nothing is chosen. */
  writeReadable(): Promise<void>;
  thatWasMe(): Promise<void>;
  /** A notice of this chat was seen. */
  dismiss(id: number): void;
  /** Looks again: at this device, and at the chat's records. */
  again(): void;
}

/**
 * `other` is the other member of two, `kind` null while the DM is not known.
 * `onFailed`: a tap that did nothing, with what to say of it.
 */
export function useChatEncryption({
  chat,
  other,
  me,
  kind,
  onFailed,
}: {
  chat: string;
  other: string | null;
  me: string;
  kind: ChatKind | null;
  onFailed?: (message: string) => void;
}): ChatEncryption {
  const source = useE2eeSource();
  const snapshot = useE2eeView();
  const need = useSyncExternalStore(source.subscribe, source.need);
  const settingOn = usePublicSettings()?.encryptedDms === true;
  // Only a chat held with the person shown
  const held = snapshot.chats[chat];
  const view = held && (other === null || held.with === other) ? held : null;

  const opens = need === 'engine' && kind !== null && !kind.isGroup && other !== null;
  useEffect(() => {
    if (opens) source.openChat(chat, other);
  }, [opens, source, chat, other]);

  const noEngine = need === 'engine' ? noEngineOf(snapshot) : null;
  const [answer, setAnswer] = useState<{ chat: string; value: NoEngineAnswer | null }>();
  /** Counted up to ask a browser without an engine anew. */
  const [asked, setAsked] = useState(0);
  useEffect(() => {
    if (!noEngine || !me) return;
    let current = true;
    void source.withoutEngine(noEngine, me, chat, chat).then((value) => {
      if (current) setAnswer({ chat, value });
    });
    return () => {
      current = false;
    };
  }, [source, noEngine, me, chat, asked]);
  const withoutEngine = answer?.chat === chat ? answer.value : undefined;

  const box = boxFor({ need, snapshot, view, kind, withoutEngine });
  const details = detailsFor({ settingOn, need, snapshot, view, kind, chat });
  const encrypted = need === 'engine' && encryptedChat(view);

  const [busy, setBusy] = useState(false);
  const failed = useRef(onFailed);
  failed.current = onFailed;
  const tap = useCallback(async (send: () => Promise<TapAnswer | null>) => {
    setBusy(true);
    try {
      const result = await send();
      if (result === null || result.type === 'refused') failed.current?.(words.COULD_NOT_DO);
      // The chat moved on and is drawn anew: the person decides again
      else if (result.type === 'stale' || result.type === 'other_person') failed.current?.(words.CHANGED_MEANWHILE);
    } catch {
      failed.current?.(words.COULD_NOT_DO);
    } finally {
      setBusy(false);
    }
  }, []);

  const drawn = box.kind === 'asked' ? box.asked.record : null;
  return {
    snapshot,
    view,
    box,
    details,
    marked: need === 'engine' && !!view && view.mode !== 'readable',
    can: { files: !encrypted, gif: !encrypted, react: !encrypted },
    busy,
    turn: (on) => (other === null ? Promise.resolve() : tap(() => source.turn(chat, other, on))),
    cancelTurn: () => (other === null ? Promise.resolve() : tap(() => source.cancelTurn(chat, other))),
    writeReadable: async () => {
      if (other === null) return;
      await tap(() => writeWithoutEncryption(source, { chat, other, me, record: drawn, engine: !noEngine }));
      if (noEngine) setAsked((n) => n + 1);
    },
    thatWasMe: () => tap(() => source.thatWasMe()),
    useServerDevices: (offer, message) => tap(() => source.useServerDevices(offer, message)),
    dismiss: (id) => void source.dismiss(id),
    again: () => {
      if (noEngine) {
        window.location.reload();
        return;
      }
      source.again();
    },
  };
}
