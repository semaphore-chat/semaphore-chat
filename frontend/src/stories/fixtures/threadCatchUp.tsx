/**
 * An open thread that misses replies during a disconnect (#839), for stories. A reply arrives live on the window
 * event `story:live-reply`; `story:reconnect` then runs the app's reconnect handling, with the server now holding the
 * missed replies too. `browser-tests/thread-reconnect.spec.ts` sends both; on screen the story is just the thread.
 */
import { useEffect } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { http, HttpResponse, type HttpHandler } from 'msw';
import { handleReconnect } from '../../socket-hub/handlers/reconnectHandlers';
import { handleNewThreadReply } from '../../socket-hub/handlers/threadHandlers';
import { createMessage } from '../../__tests__/test-utils/factories';
import type { Message } from '../../types/message.type';
import { byOperation } from '../../utils/operationKey';

/** `authorId`: who wrote the replies. */
export function threadCatchUp(authorId: string) {
  const reply = (n: number) =>
    createMessage({
      id: `missed-${n}`,
      authorId,
      sentAt: new Date(Date.UTC(2026, 0, 1) + n * 60_000).toISOString(),
      spans: [{ type: 'PLAINTEXT', text: `reply ${n}` }] as Message['spans'],
    });
  const loaded = Array.from({ length: 30 }, (_, i) => reply(i + 1));
  const missed = Array.from({ length: 6 }, (_, i) => reply(i + 31));
  const live = reply(37);
  let reconnected = false;

  const handler: HttpHandler = http.get('/api/threads/:id/replies', () =>
    HttpResponse.json({ replies: reconnected ? [...loaded, ...missed, live] : loaded }),
  );

  function Events(): null {
    const queryClient = useQueryClient();
    useEffect(() => {
      reconnected = false;
      const onLive = () => {
        // The thread that is open: the only one read.
        const [query] = queryClient.getQueryCache().findAll({ queryKey: byOperation('threadsControllerGetReplies') });
        const { path } = query.queryKey[0] as { path: { parentMessageId: string } };
        void handleNewThreadReply({ parentMessageId: path.parentMessageId, reply: live } as never, queryClient);
      };
      const onReconnect = () => {
        reconnected = true;
        handleReconnect(queryClient);
      };
      window.addEventListener('story:live-reply', onLive);
      window.addEventListener('story:reconnect', onReconnect);
      return () => {
        window.removeEventListener('story:live-reply', onLive);
        window.removeEventListener('story:reconnect', onReconnect);
      };
    }, [queryClient]);
    return null;
  }

  return { handler, Events };
}
