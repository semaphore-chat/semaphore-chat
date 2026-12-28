/**
 * Messages written while encryption was being turned on are not sent by the engine: once the chat is encrypted,
 * each is tried once more. They are bound to go sealed (`dmSend`), so they can only go that way.
 *
 * Headless: no UI imports.
 */
import { useEffect, useRef } from 'react';
import type { ChatView } from '../../e2ee/device';
import type { Message } from '../../types/message.type';

export function useSendWhenOn(rows: readonly Message[], view: ChatView | null, send: (message: Message) => unknown): void {
  const on = view?.mode === 'encrypted' && view.turning === null;
  const tried = useRef(new Set<string>());
  useEffect(() => {
    if (!on) return;
    for (const row of rows) {
      const nonce = row.clientNonce;
      if (row.sendStatus !== 'failed' || row.sendBlocked?.why !== 'turning_on' || !nonce) continue;
      if (tried.current.has(nonce)) continue;
      tried.current.add(nonce);
      void send(row);
    }
  }, [on, rows, send]);
}
