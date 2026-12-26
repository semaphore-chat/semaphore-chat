import type { Server } from 'http';
import type { AddressInfo } from 'net';
import { io, type Socket } from 'socket.io-client';
import {
  ClientEvents,
  SendAck,
  SOCKET_PROTOCOL_SEND_ACK,
} from '@semaphore-chat/shared';
import type { E2eApp } from './e2e-app';

const sockets = new WeakMap<E2eApp, Map<string, Promise<Socket>>>();

/**
 * One socket per user and app, kept until the app closes: the server limits
 * how often an address may connect.
 */
async function socketFor(app: E2eApp, authorization: string): Promise<Socket> {
  const open = sockets.get(app) ?? new Map<string, Promise<Socket>>();
  sockets.set(app, open);
  // Awaited only if there is one: replies sent at once share one connection
  const pending = open.get(authorization);
  if (pending) {
    const cached = await pending;
    if (cached.connected) return cached;
  }

  const connecting = (async () => {
    const server = app.getHttpServer() as unknown as Server;
    if (!server.listening) await app.listen(0, '127.0.0.1');
    const { port } = server.address() as AddressInfo;
    const client = io(`http://127.0.0.1:${port}`, {
      transports: ['websocket'],
      reconnection: false,
      auth: { token: authorization, protocol: SOCKET_PROTOCOL_SEND_ACK },
    });
    await new Promise<void>((resolve, reject) => {
      client.once('connect', () => resolve());
      client.once('connect_error', reject);
    });
    return client;
  })();
  open.set(authorization, connecting);
  return connecting;
}

/**
 * Send a thread reply the way clients do (`sendThreadReply`, which has no REST
 * twin) and resolve with its SendAck. `authorization` is the `Authorization`
 * header value the user's requests use.
 */
export async function threadReply(
  app: E2eApp,
  authorization: string,
  parentMessageId: string,
  body: object,
): Promise<SendAck> {
  const client = await socketFor(app, authorization);
  return (await client
    .timeout(10_000)
    .emitWithAck(ClientEvents.SEND_THREAD_REPLY, {
      attachments: [],
      ...body,
      parentMessageId,
    })) as SendAck;
}

/** The id of a thread reply that must have been accepted. */
export function replyId(ack: SendAck): string {
  if (!ack.ok) throw new Error(`thread reply refused: ${ack.error.message}`);
  return ack.messageId;
}
