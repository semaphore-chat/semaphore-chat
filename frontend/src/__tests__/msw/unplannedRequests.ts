/**
 * A request no handler expects fails the test that sent it.
 *
 * msw's `onUnhandledFrame: 'error'` only fails the request, and components
 * catch failed requests, so the test would still pass. Here every such request
 * is also written down, and `expectNoUnplannedRequests()` (run after each test
 * by setup.ts) throws with the method, the URL and the test.
 */
import type { SharedOptions } from 'msw';
import type { SetupServer } from 'msw/node';
import { expect } from 'vitest';

type UnhandledFrameHandler = Extract<NonNullable<SharedOptions['onUnhandledFrame']>, (...args: never[]) => unknown>;

// Taken before any test can fake the timers.
const realSetTimeout = globalThis.setTimeout;
const nextTick = () => new Promise<void>((resolve) => void realSetTimeout(resolve, 0));

let unplanned: string[] = [];
/** Requests msw has not finished with, and the test each was sent from. */
const sentBy = new Map<string, string>();

const currentTest = () => expect.getState().currentTestName ?? '(outside a test)';

/** `server.listen()`'s handler for requests and sockets nothing matches. */
export const onUnplanned: UnhandledFrameHandler = ({ frame }) => {
  const data = frame.data as { id?: string; request?: Request; connection?: { client: { url: URL } } };
  const what = data.request ? `${data.request.method} ${data.request.url}` : `WebSocket ${data.connection?.client.url}`;
  unplanned.push(`${what}\n    sent by: ${(data.id && sentBy.get(data.id)) || currentTest()}`);
  // Throwing fails the request, so it never reaches the real network.
  throw new Error(`Unplanned request: ${what}`);
};

export function watchRequests(server: SetupServer): void {
  server.events.on('request:start', ({ requestId }) => {
    sentBy.set(requestId, currentTest());
  });
  server.events.on('request:end', ({ requestId }) => {
    sentBy.delete(requestId);
  });
}

/**
 * Waits for requests just sent to be matched (or not), so that one a test
 * leaves running is reported against that test, not the next one. A request
 * still unfinished after that is in a handler that is slow on purpose.
 */
async function settle(): Promise<void> {
  for (let tick = 0; tick < 3 || (tick < 20 && sentBy.size > 0); tick++) await nextTick();
}

export async function expectNoUnplannedRequests(): Promise<void> {
  await settle();
  sentBy.clear();
  if (unplanned.length === 0) return;
  const seen = unplanned;
  unplanned = [];
  throw new Error(
    `Unplanned request(s): no MSW handler matches.\n  ${seen.join('\n  ')}\n` +
      'Add a handler in the test with server.use(...), or fix the code that sends the request.',
  );
}
