/**
 * A click on a notification of the service worker's: the worker asks an open page to go to the conversation inside
 * the app, so nothing reloads. It can't tell from `Client.url`, which stays at what the document loaded with. A page
 * that does not answer (an older build, the sign-in screen) is navigated by the worker instead. No `window` here:
 * the worker imports this too.
 */

const OPEN_NOTIFICATION = 'OPEN_NOTIFICATION';
/** The longest the worker waits for a page to answer. */
export const PAGE_ANSWER_MS = 1000;

/** Worker side: whether `client` took the app to `hash` itself. */
export function askPageToOpen(client: Pick<Client, 'postMessage'>, hash: string): Promise<boolean> {
  return new Promise((resolve) => {
    const channel = new MessageChannel();
    const done = (answered: boolean) => {
      clearTimeout(timer);
      channel.port1.close();
      resolve(answered);
    };
    const timer = setTimeout(() => done(false), PAGE_ANSWER_MS);
    channel.port1.onmessage = () => done(true);
    client.postMessage({ type: OPEN_NOTIFICATION, hash }, [channel.port2]);
  });
}

/** Page side: takes the router where the worker asks. Returns how to stop. */
export function listenForNotificationOpen(navigate: (path: string) => void): () => void {
  const container = navigator.serviceWorker;
  if (!container?.addEventListener) return () => {};
  const onMessage = (event: MessageEvent<{ type?: string; hash?: string } | null>) => {
    const { type, hash } = event.data ?? {};
    if (type !== OPEN_NOTIFICATION || !hash?.startsWith('#/')) return;
    event.ports[0]?.postMessage(true);
    navigate(hash.slice(1));
  };
  container.addEventListener('message', onMessage);
  return () => container.removeEventListener('message', onMessage);
}
