import { ClientEvents, ServerEvents } from '@semaphore-chat/shared';
import type { Server } from 'http';
import type { AddressInfo } from 'net';
import type { Server as IoServer } from 'socket.io';
import { io, Socket } from 'socket.io-client';
import * as request from 'supertest';
import type { AuthenticatedSocket } from '@/common/utils/socket.utils';
import { RoomsService } from '@/rooms/rooms.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { PresenceService } from '@/presence/presence.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';

/**
 * Idle presence derived by the server from the idle flag clients send:
 * - one idle socket and one active socket stay online;
 * - once every socket has been idle past the grace, a heartbeat broadcasts
 *   userOnline{status:'idle'};
 * - one socket going active again broadcasts userOnline{status:'online'}.
 */
describe('Idle presence (e2e)', () => {
  const GRACE_MS = 400;
  let previousGrace: string | undefined;
  let app: E2eApp;
  let url: string;
  let ownerToken: string;
  let targetId: string;
  let targetToken: string;
  let communityId: string;
  let watcher: Socket;
  const sockets: Socket[] = [];
  const received: { event: string; payload: unknown }[] = [];

  const http = () => request(app.getHttpServer());
  const auth = (token: string) => `Bearer ${token}`;

  async function connect(token: string, record: boolean): Promise<Socket> {
    const client = io(url, {
      transports: ['websocket'],
      reconnection: false,
      auth: { token: `Bearer ${token}` },
    });
    if (record) {
      client.onAny((event: string, payload: unknown) => {
        received.push({ event, payload });
      });
    }
    await new Promise<void>((resolve, reject) => {
      client.once('connect', () => resolve());
      client.once('connect_error', reject);
    });
    sockets.push(client);
    return client;
  }

  async function subscribe(client: Socket): Promise<void> {
    const server: IoServer = app.get(WebsocketService)['server'];
    await app
      .get(RoomsService)
      .joinAllUserRooms(
        server.of('/').sockets.get(client.id!) as AuthenticatedSocket,
      );
  }

  async function waitForEvent(
    event: string,
    match: (payload: Record<string, unknown>) => boolean,
    from = 0,
  ): Promise<{ index: number; payload: Record<string, unknown> }> {
    const deadline = Date.now() + 5000;
    for (;;) {
      for (let i = from; i < received.length; i++) {
        const entry = received[i];
        if (
          entry.event === event &&
          match(entry.payload as Record<string, unknown>)
        ) {
          return {
            index: i,
            payload: entry.payload as Record<string, unknown>,
          };
        }
      }
      if (Date.now() > deadline)
        throw new Error(`timed out waiting for ${event}`);
      await new Promise((r) => setTimeout(r, 10));
    }
  }

  const presenceOnline = (client: Socket, idle: boolean) =>
    client
      .timeout(5000)
      .emitWithAck(ClientEvents.PRESENCE_ONLINE, { idle }) as Promise<string>;

  async function createUser(
    username: string,
    joinCommunity: boolean,
  ): Promise<{ id: string; token: string }> {
    const creds = { username, password: 'Password123!' };
    const { id } = await registerUser(app, creds);
    const { accessToken } = await loginUser(app, username, creds.password);
    if (joinCommunity) {
      await http()
        .post('/api/membership')
        .set('Authorization', auth(ownerToken))
        .send({ userId: id, communityId })
        .expect(201);
    }
    return { id, token: accessToken };
  }

  beforeAll(async () => {
    previousGrace = process.env.PRESENCE_IDLE_GRACE_MS;
    process.env.PRESENCE_IDLE_GRACE_MS = String(GRACE_MS);

    app = await createE2eApp();
    await app.listen(0, '127.0.0.1');
    const server = app.getHttpServer() as unknown as Server;
    url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
    await resetDatabase(app);
    await seedInstanceInvite(app);

    const ownerCreds = { username: 'pi-owner', password: 'Password123!' };
    const targetCreds = { username: 'pi-target', password: 'Password123!' };
    await registerUser(app, ownerCreds);
    targetId = (await registerUser(app, targetCreds)).id;
    ownerToken = (
      await loginUser(app, ownerCreds.username, ownerCreds.password)
    ).accessToken;
    targetToken = (
      await loginUser(app, targetCreds.username, targetCreds.password)
    ).accessToken;

    const community = await http()
      .post('/api/community')
      .set('Authorization', auth(ownerToken))
      .send({ name: 'Idle Presence', description: 'e2e' })
      .expect(201);
    communityId = (community.body as { id: string }).id;
    await http()
      .post('/api/membership')
      .set('Authorization', auth(ownerToken))
      .send({ userId: targetId, communityId })
      .expect(201);

    watcher = await connect(ownerToken, true);
    await subscribe(watcher);
  });

  afterAll(async () => {
    for (const socket of sockets) socket.close();
    await new Promise((r) => setTimeout(r, 100));
    await app?.close();
    if (previousGrace === undefined) {
      delete process.env.PRESENCE_IDLE_GRACE_MS;
    } else {
      process.env.PRESENCE_IDLE_GRACE_MS = previousGrace;
    }
  });

  it('shows idle only after every socket is idle past the grace and online again on activity', async () => {
    // Watcher is in the same community so it receives the target's presence.
    const idleSocket = await connect(targetToken, false);
    const activeSocket = await connect(targetToken, false);

    // First socket connects already idle: the grace keeps the user online.
    await expect(presenceOnline(idleSocket, true)).resolves.toBe('ACK');
    const firstOnline = await waitForEvent(
      ServerEvents.USER_ONLINE,
      (p) => p.userId === targetId && p.status === 'online',
    );
    expect(firstOnline.payload).toMatchObject({
      userId: targetId,
      status: 'online',
    });

    // A second, active socket keeps the user online as well.
    await expect(presenceOnline(activeSocket, false)).resolves.toBe('ACK');
    const whileMixed = await http()
      .get(`/api/presence/user/${targetId}`)
      .set('Authorization', auth(ownerToken))
      .expect(200);
    expect(whileMixed.body).toEqual({
      userId: targetId,
      isOnline: true,
      status: 'online',
    });

    // Both sockets idle; wait past the grace, then the next heartbeat flips the status.
    await expect(presenceOnline(activeSocket, true)).resolves.toBe('ACK');
    await new Promise((r) => setTimeout(r, GRACE_MS + 200));
    await expect(presenceOnline(idleSocket, true)).resolves.toBe('ACK');
    const idleEvent = await waitForEvent(
      ServerEvents.USER_ONLINE,
      (p) => p.userId === targetId && p.status === 'idle',
      firstOnline.index + 1,
    );
    expect(idleEvent.payload).toMatchObject({
      userId: targetId,
      status: 'idle',
    });

    const single = await http()
      .get(`/api/presence/user/${targetId}`)
      .set('Authorization', auth(ownerToken))
      .expect(200);
    expect(single.body).toEqual({
      userId: targetId,
      isOnline: true,
      status: 'idle',
    });

    const bulk = await http()
      .get('/api/presence/users/bulk')
      .set('Authorization', auth(ownerToken))
      .expect(200);
    const bulkBody = bulk.body as {
      presence: Record<string, boolean>;
      idleUserIds: string[];
    };
    expect(bulkBody.presence[targetId]).toBe(true);
    expect(bulkBody.idleUserIds).toContain(targetId);

    const multi = await http()
      .get(`/api/presence/users/${targetId}`)
      .set('Authorization', auth(ownerToken))
      .expect(200);
    const multiBody = multi.body as {
      presence: Record<string, boolean>;
      idleUserIds: string[];
    };
    expect(multiBody.presence[targetId]).toBe(true);
    expect(multiBody.idleUserIds).toContain(targetId);

    const community = await http()
      .get(`/api/presence/community/${communityId}`)
      .set('Authorization', auth(ownerToken))
      .expect(200);
    const communityBody = community.body as {
      onlineUserIds: string[];
      idleUserIds: string[];
      onlineCount: number;
    };
    expect(communityBody.onlineUserIds).toContain(targetId);
    expect(communityBody.idleUserIds).toContain(targetId);
    expect(communityBody.onlineCount).toBe(communityBody.onlineUserIds.length);

    // One socket going active again flips the user back to online at once.
    await expect(presenceOnline(idleSocket, false)).resolves.toBe('ACK');
    const onlineAgain = await waitForEvent(
      ServerEvents.USER_ONLINE,
      (p) => p.userId === targetId && p.status === 'online',
      idleEvent.index + 1,
    );
    expect(onlineAgain.payload).toMatchObject({
      userId: targetId,
      status: 'online',
    });

    const afterActive = await http()
      .get(`/api/presence/user/${targetId}`)
      .set('Authorization', auth(ownerToken))
      .expect(200);
    expect(afterActive.body).toEqual({
      userId: targetId,
      isOnline: true,
      status: 'online',
    });
  });

  it('broadcasts idle when the last active socket disconnects and only an idle socket remains', async () => {
    const target = await createUser('pi-drop-active', true);
    const from = received.length;

    const idleSocket = await connect(target.token, false);
    const activeSocket = await connect(target.token, false);
    await expect(presenceOnline(idleSocket, true)).resolves.toBe('ACK');
    await waitForEvent(
      ServerEvents.USER_ONLINE,
      (p) => p.userId === target.id && p.status === 'online',
      from,
    );
    await expect(presenceOnline(activeSocket, false)).resolves.toBe('ACK');

    await new Promise((r) => setTimeout(r, GRACE_MS + 200));
    activeSocket.close();

    const idleEvent = await waitForEvent(
      ServerEvents.USER_ONLINE,
      (p) => p.userId === target.id && p.status === 'idle',
      from,
    );
    expect(idleEvent.payload).toMatchObject({
      userId: target.id,
      status: 'idle',
    });

    idleSocket.close();
  });

  it('sends exactly one userOnline before the grace ends when one socket is active and one idle', async () => {
    const target = await createUser('pi-mixed', true);
    const from = received.length;

    const idleSocket = await connect(target.token, false);
    const activeSocket = await connect(target.token, false);
    await expect(presenceOnline(idleSocket, true)).resolves.toBe('ACK');
    await waitForEvent(
      ServerEvents.USER_ONLINE,
      (p) => p.userId === target.id && p.status === 'online',
      from,
    );
    await expect(presenceOnline(activeSocket, false)).resolves.toBe('ACK');
    await new Promise((r) => setTimeout(r, 100));

    const onlineEvents = received
      .slice(from)
      .filter(
        (entry) =>
          entry.event === String(ServerEvents.USER_ONLINE) &&
          (entry.payload as Record<string, unknown>).userId === target.id,
      );
    expect(onlineEvents).toHaveLength(1);
    expect(onlineEvents[0].payload).toMatchObject({
      userId: target.id,
      status: 'online',
    });

    idleSocket.close();
    activeSocket.close();
  });

  it('hides a target’s idle state from a user with no shared community, DM or friendship', async () => {
    const target = await createUser('pi-hidden-idle', true);
    const stranger = await createUser('pi-stranger', false);
    const idleSocket = await connect(target.token, false);

    await expect(presenceOnline(idleSocket, true)).resolves.toBe('ACK');
    await new Promise((r) => setTimeout(r, GRACE_MS + 200));
    await expect(presenceOnline(idleSocket, true)).resolves.toBe('ACK');

    const asOwner = await http()
      .get(`/api/presence/user/${target.id}`)
      .set('Authorization', auth(ownerToken))
      .expect(200);
    expect(asOwner.body).toEqual({
      userId: target.id,
      isOnline: true,
      status: 'idle',
    });

    const single = await http()
      .get(`/api/presence/user/${target.id}`)
      .set('Authorization', auth(stranger.token))
      .expect(200);
    expect(single.body).toEqual({
      userId: target.id,
      isOnline: false,
      status: 'offline',
    });

    const bulk = await http()
      .get('/api/presence/users/bulk')
      .set('Authorization', auth(stranger.token))
      .expect(200);
    const bulkBody = bulk.body as {
      presence: Record<string, boolean>;
      idleUserIds: string[];
    };
    expect(bulkBody.presence[target.id]).toBeFalsy();
    expect(bulkBody.idleUserIds).not.toContain(target.id);

    idleSocket.close();
  });

  it('reports changed once for a real status change and not again', async () => {
    const target = await createUser('pi-changed', true);
    const presence = app.get(PresenceService);
    const idleSocket = await connect(target.token, false);

    await expect(presenceOnline(idleSocket, true)).resolves.toBe('ACK');
    await new Promise((r) => setTimeout(r, GRACE_MS + 200));

    await expect(presence.updateStatus(target.id)).resolves.toEqual({
      changed: true,
      status: 'idle',
    });
    await expect(presence.updateStatus(target.id)).resolves.toEqual({
      changed: false,
      status: 'idle',
    });

    idleSocket.close();
  });
});
