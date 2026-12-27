import { createHash, randomBytes, randomUUID } from 'crypto';
import { JwtService } from '@nestjs/jwt';
import {
  ClientEvents,
  ServerEvents,
  type ChannelCreatedPayloadDto,
  type NewNotificationPayload,
  type VoiceChannelUserJoinedPayload,
} from '@semaphore-chat/shared';
import type { Server } from 'http';
import type { AddressInfo } from 'net';
import type { Server as IoServer } from 'socket.io';
import { io, Socket } from 'socket.io-client';
import * as request from 'supertest';
import type { AuthenticatedSocket } from '@/common/utils/socket.utils';
import { DatabaseService } from '@/database/database.service';
import { CustomEmojiService } from '@/custom-emoji/custom-emoji.service';
import { SoundboardService } from '@/soundboard/soundboard.service';
import { PresenceGateway } from '@/presence/presence.gateway';
import { RoomsService } from '@/rooms/rooms.service';
import { SENSITIVE_USER_FIELDS } from '@/test-utils/helpers/user-dto.helper';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import { WebsocketService } from '@/websocket/websocket.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  RegisteredUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import {
  declaredServerEvents,
  schemaErrors,
  serverEventComponent,
} from './helpers/wire-schema';

/**
 * The socket events outside messaging (those are in
 * message-wire-contract.e2e-spec.ts), driven through the app and validated
 * against socket-events.json with every object closed, plus the REST previews
 * of a message: notifications and the DM list.
 */
describe('Socket event contract (e2e)', () => {
  let app: E2eApp;
  let url: string;

  const names = ['owner', 'member', 'target', 'extra'] as const;
  type Who = (typeof names)[number];
  const token: Record<Who, string> = {} as never;
  const account: Record<Who, RegisteredUser> = {} as never;
  const socket: Partial<Record<Who, Socket>> = {};

  let communityId: string;
  let channelId: string;
  let dmId: string;
  let messageId: string;

  const http = () => request(app.getHttpServer());
  const auth = (who: Who) => `Bearer ${token[who]}`;
  const spans = (text: string) => [{ type: 'PLAINTEXT', text }];

  const events: { event: string; payload: unknown; who: string }[] = [];
  const handledDisconnects = new Set<string>();
  const opened: Socket[] = [];

  /** Bounded poll over what the sockets have received. */
  async function seen<T = Record<string, unknown>>(
    event: string,
    match: (payload: Record<string, unknown>) => boolean = () => true,
  ): Promise<T> {
    const deadline = Date.now() + 10000;
    for (;;) {
      const found = events.find(
        (e) => e.event === event && match(e.payload as Record<string, unknown>),
      );
      if (found) return found.payload as T;
      if (Date.now() > deadline) throw new Error(`no ${event} within 10s`);
      await new Promise((r) => setTimeout(r, 20));
    }
  }

  async function connect(who: string, accessToken: string): Promise<Socket> {
    const client = io(url, {
      transports: ['websocket'],
      reconnection: false,
      auth: { token: `Bearer ${accessToken}` },
    });
    client.onAny((event: string, payload: unknown) => {
      events.push({ event, payload, who });
    });
    await new Promise<void>((resolve, reject) => {
      client.once('connect', () => resolve());
      client.once('connect_error', reject);
    });
    opened.push(client);
    return client;
  }

  async function subscribe(client: Socket) {
    const server: IoServer = app.get(WebsocketService)['server'];
    await app
      .get(RoomsService)
      .joinAllUserRooms(
        server.of('/').sockets.get(client.id!) as AuthenticatedSocket,
      );
  }

  function expectConforms(component: string, label: string, body: unknown) {
    expect({ label, errors: schemaErrors(component, body) }).toEqual({
      label,
      errors: [],
    });
  }

  beforeAll(async () => {
    // eslint-disable-next-line @typescript-eslint/unbound-method -- called with the gateway as `this` below
    const handleDisconnect = PresenceGateway.prototype.handleDisconnect;
    jest
      .spyOn(PresenceGateway.prototype, 'handleDisconnect')
      .mockImplementation(async function (this: PresenceGateway, client) {
        try {
          await handleDisconnect.call(this, client);
        } finally {
          handledDisconnects.add(client.id);
        }
      });

    app = await createE2eApp();
    await app.listen(0, '127.0.0.1');
    const server = app.getHttpServer() as unknown as Server;
    url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
    await resetDatabase(app);
    await seedInstanceInvite(app);

    for (const who of names) {
      const creds = { username: `se-${who}`, password: 'Password123!' };
      account[who] = await registerUser(app, creds);
      token[who] = (
        await loginUser(app, creds.username, creds.password)
      ).accessToken;
    }

    const community = await http()
      .post('/api/community')
      .set('Authorization', auth('owner'))
      .send({ name: 'Events', description: 'e2e' })
      .expect(201);
    communityId = (community.body as { id: string }).id;
    for (const who of ['member', 'target'] as const) {
      await http()
        .post('/api/membership')
        .set('Authorization', auth('owner'))
        .send({ userId: account[who].id, communityId })
        .expect(201);
    }
    const channel = await http()
      .post('/api/channels')
      .set('Authorization', auth('owner'))
      .send({ name: 'events', communityId, type: 'TEXT', isPrivate: false })
      .expect(201);
    channelId = (channel.body as { id: string }).id;
    const dm = await http()
      .post('/api/direct-messages')
      .set('Authorization', auth('member'))
      .send({ userIds: [account.target.id], isGroup: false })
      .expect(201);
    dmId = (dm.body as { id: string }).id;
    const message = await http()
      .post('/api/messages')
      .set('Authorization', auth('member'))
      .send({ channelId, spans: spans('hello'), attachments: [] })
      .expect(201);
    messageId = (message.body as { id: string }).id;

    for (const who of ['owner', 'member', 'target'] as const) {
      socket[who] = await connect(who, token[who]);
      await subscribe(socket[who]);
    }
  });

  afterAll(async () => {
    for (const client of opened) {
      const socketId = client.id;
      client.close();
      const deadline = Date.now() + 5000;
      while (
        socketId &&
        !handledDisconnects.has(socketId) &&
        Date.now() < deadline
      ) {
        await new Promise((r) => setTimeout(r, 10));
      }
    }
    await app?.close();
    jest.restoreAllMocks();
  });

  it('presence: USER_ONLINE and USER_OFFLINE', async () => {
    // Presence only goes to people connected to the user (a shared
    // community, a DM, or an accepted friendship): make `extra` the owner's
    // friend for this test, so a watching socket is in the audience.
    const database = app.get(DatabaseService);
    const friendship = await database.friendship.create({
      data: {
        userAId: account.owner.id,
        userBId: account.extra.id,
        status: 'ACCEPTED',
      },
    });
    try {
      const extra = await connect('extra', token.extra);
      await extra.timeout(5000).emitWithAck(ClientEvents.PRESENCE_ONLINE, {});
      await seen(
        ServerEvents.USER_ONLINE,
        (p) => p.userId === account.extra.id,
      );

      extra.close();
      await seen(
        ServerEvents.USER_OFFLINE,
        (p) => p.userId === account.extra.id,
      );
    } finally {
      await database.friendship.delete({ where: { id: friendship.id } });
    }
  });

  it('typing: USER_TYPING', async () => {
    socket.target!.emit(ClientEvents.TYPING_START, { channelId });
    socket.target!.emit(ClientEvents.TYPING_STOP, { channelId });
    await seen(ServerEvents.USER_TYPING, (p) => p.isTyping === false);
  });

  it('read receipts: self-sync, and the DM room with who read it', async () => {
    socket.member!.emit(ClientEvents.MARK_AS_READ, {
      channelId,
      lastReadMessageId: messageId,
    });
    await seen(
      ServerEvents.READ_RECEIPT_UPDATED,
      (p) => p.lastReadMessageId === messageId,
    );

    const dmMessageId: unknown = await socket
      .member!.timeout(5000)
      .emitWithAck(ClientEvents.SEND_DM, {
        directMessageGroupId: dmId,
        spans: spans('a preview'),
        attachments: [],
      });
    socket.target!.emit(ClientEvents.MARK_AS_READ, {
      directMessageGroupId: dmId,
      lastReadMessageId: dmMessageId,
    });
    const receipt = await seen(
      ServerEvents.READ_RECEIPT_UPDATED,
      (p) => p.userId === account.target.id,
    );
    expect(receipt.username).toBe('se-target');
  });

  it('a mention: NEW_NOTIFICATION through the fan-out, then NOTIFICATION_READ', async () => {
    const id: unknown = await socket
      .member!.timeout(5000)
      .emitWithAck(ClientEvents.SEND_MESSAGE, {
        channelId,
        spans: [
          { type: 'USER_MENTION', userId: account.target.id, text: '@target' },
        ],
        attachments: [],
      });

    const payload = await seen<NewNotificationPayload>(
      ServerEvents.NEW_NOTIFICATION,
      (p) => p.messageId === id,
    );
    expect(payload.message?.spans[0].userId).toBe(account.target.id);

    await http()
      .post(`/api/notifications/${payload.notificationId}/read`)
      .set('Authorization', auth('target'))
      .expect(200);
    await seen(ServerEvents.NOTIFICATION_READ);
  });

  it('REST: the notification list', async () => {
    const res = await http()
      .get('/api/notifications')
      .set('Authorization', auth('target'))
      .expect(200);

    const { notifications } = res.body as {
      notifications: { message: { spans: unknown[] } }[];
    };
    expect(notifications.length).toBeGreaterThan(0);
    expect(notifications[0].message.spans.length).toBeGreaterThan(0);
    expectConforms('NotificationListResponseDto', 'notifications', res.body);
  });

  it('REST: the DM list, with its last message', async () => {
    const res = await http()
      .get('/api/direct-messages')
      .set('Authorization', auth('member'))
      .expect(200);

    const groups = res.body as { lastMessage: { spans: unknown[] } | null }[];
    expect(groups[0].lastMessage?.spans.length).toBeGreaterThan(0);
    for (const group of groups) {
      expectConforms('DmGroupResponseDto', 'DM list', group);
    }
  });

  it('voice in a channel: joined, updated, left', async () => {
    const voice = app.get(VoicePresenceService);
    const setType = (type: 'TEXT' | 'VOICE') =>
      app
        .get(DatabaseService)
        .channel.update({ where: { id: channelId }, data: { type } });
    await setType('VOICE');

    await voice.joinVoiceChannelDirect(channelId, account.member.id);
    const joined = await seen<VoiceChannelUserJoinedPayload>(
      ServerEvents.VOICE_CHANNEL_USER_JOINED,
    );
    expect(joined.user).not.toHaveProperty('sid');
    expect(joined.user.joinedAt).toEqual(expect.any(String));

    await voice.updateDeafenState(channelId, account.member.id, true);
    await seen(ServerEvents.VOICE_CHANNEL_USER_UPDATED);

    await voice.leaveVoiceChannel(channelId, account.member.id);
    await seen(ServerEvents.VOICE_CHANNEL_USER_LEFT);
    await setType('TEXT');
  });

  it('soundboard: a sound played and stopped', async () => {
    const database = app.get(DatabaseService);
    const voice = app.get(VoicePresenceService);
    const created = await http()
      .post('/api/channels')
      .set('Authorization', auth('owner'))
      .send({ name: 'sounds', communityId, type: 'VOICE', isPrivate: false })
      .expect(201);
    const voiceId = (created.body as { id: string }).id;
    await seen(ServerEvents.CHANNEL_CREATED);
    for (const who of ['owner', 'member'] as const) {
      await subscribe(socket[who]!);
    }
    const file = await database.file.create({
      data: {
        filename: 'contract-horn.mp3',
        mimeType: 'audio/mpeg',
        fileType: 'AUDIO',
        size: 10,
        checksum: 'contract-horn',
        resourceType: 'SOUNDBOARD_SOUND',
        storageType: 'LOCAL',
        storagePath: '/tmp/contract-horn.mp3',
      },
    });
    const sound = await database.soundboardSound.create({
      data: { communityId, name: 'contract-horn', fileId: file.id },
    });
    await voice.joinVoiceChannelDirect(voiceId, account.member.id);

    const res = await http()
      .post(`/api/soundboard/channel/${voiceId}/play`)
      .set('Authorization', auth('member'))
      .send({ soundId: sound.id })
      .expect(201);
    const { playId } = res.body as { playId: string };
    expectConforms('SoundboardSoundPlayedPayloadDto', 'play answer', res.body);
    expect(
      await seen(
        ServerEvents.SOUNDBOARD_SOUND_PLAYED,
        (p) => p.playId === playId,
      ),
    ).toEqual(res.body);

    await http()
      .post(`/api/soundboard/channel/${voiceId}/stop`)
      .set('Authorization', auth('member'))
      .send({ playId })
      .expect(204);
    expect(
      await seen(
        ServerEvents.SOUNDBOARD_SOUND_STOPPED,
        (p) => p.playId === playId,
      ),
    ).toEqual({ playId, channelId: voiceId, userId: account.member.id });

    await voice.leaveVoiceChannel(voiceId, account.member.id);
  });

  it('voice in a DM: call started, declined, joined, left, ended', async () => {
    const voice = app.get(VoicePresenceService);
    const decline = () =>
      http()
        .post(`/api/dm-groups/${dmId}/voice-presence/decline`)
        .set('Authorization', auth('member'));

    await voice['handleWebhookDmParticipantJoined'](dmId, account.target.id);
    await seen(ServerEvents.DM_VOICE_CALL_STARTED);

    // The decline is for the DM's members only
    await http()
      .post(`/api/dm-groups/${dmId}/voice-presence/decline`)
      .set('Authorization', auth('owner'))
      .expect(403);

    // member declines on one device: every member of the DM hears it
    await decline().expect(201);
    expect(
      await seen(
        ServerEvents.DM_VOICE_CALL_DECLINED,
        (p) => p.userId === account.member.id,
      ),
    ).toEqual({ dmGroupId: dmId, userId: account.member.id, isGroup: false });

    // Declining again is harmless and announces nothing new
    await decline().expect(201);

    // The decliner then answers on another device; you cannot decline a
    // call you are in
    await voice['handleWebhookDmParticipantJoined'](dmId, account.member.id);
    await seen(ServerEvents.DM_VOICE_USER_JOINED);
    await decline().expect(409);

    await http()
      .post(`/api/dm-groups/${dmId}/voice-presence/replay-voices`)
      .set('Authorization', auth('member'))
      .send({ recording: true })
      .expect(201);
    await seen(ServerEvents.DM_VOICE_USER_UPDATED);

    await voice.leaveDmVoice(dmId, account.target.id);
    await seen(ServerEvents.DM_VOICE_USER_LEFT);
    await voice.leaveDmVoice(dmId, account.member.id);
    await seen(ServerEvents.DM_VOICE_CALL_ENDED);

    // With no call left there is nothing to decline
    await decline().expect(409);
  });

  it('channels: created, updated, permissions, reordered, deleted', async () => {
    const created = await http()
      .post('/api/channels')
      .set('Authorization', auth('owner'))
      .send({ name: 'second', communityId, type: 'TEXT', isPrivate: false })
      .expect(201);
    const id = (created.body as { id: string }).id;
    const payload = await seen<ChannelCreatedPayloadDto>(
      ServerEvents.CHANNEL_CREATED,
      (p) => (p.channel as { id: string }).id === id,
    );
    expect(payload.channel.createdAt).toEqual(expect.any(String));

    await http()
      .patch(`/api/channels/${id}`)
      .set('Authorization', auth('owner'))
      .send({ name: 'renamed' })
      .expect(200);
    await seen(ServerEvents.CHANNEL_UPDATED);

    await http()
      .post(`/api/channels/${id}/move-up`)
      .set('Authorization', auth('owner'))
      .send({ communityId })
      .expect(200);
    await seen(ServerEvents.CHANNELS_REORDERED);

    await http()
      .patch(`/api/channels/${id}`)
      .set('Authorization', auth('owner'))
      .send({ isPrivate: true })
      .expect(200);
    await seen(ServerEvents.CHANNEL_PERMISSIONS_UPDATED);

    await http()
      .delete(`/api/channels/${id}`)
      .set('Authorization', auth('owner'))
      .expect(204);
    await seen(ServerEvents.CHANNEL_DELETED, (p) => p.channelId === id);
  });

  it('roles: created, updated, assigned, unassigned, deleted', async () => {
    const created = await http()
      .post(`/api/roles/community/${communityId}`)
      .set('Authorization', auth('owner'))
      .send({ name: 'Helper', actions: ['READ_MESSAGE'] })
      .expect(201);
    const roleId = (created.body as { id: string }).id;
    await seen(ServerEvents.ROLE_CREATED, (p) => p.roleId === roleId);

    await http()
      .put(`/api/roles/community/${communityId}/${roleId}`)
      .set('Authorization', auth('owner'))
      .send({ name: 'Helper 2', actions: ['READ_MESSAGE'] })
      .expect(200);
    await seen(ServerEvents.ROLE_UPDATED, (p) => p.roleId === roleId);

    await http()
      .post(`/api/roles/community/${communityId}/assign`)
      .set('Authorization', auth('owner'))
      .send({ userId: account.member.id, roleId })
      .expect(204);
    await seen(ServerEvents.ROLE_ASSIGNED, (p) => p.roleId === roleId);

    await http()
      .delete(
        `/api/roles/community/${communityId}/users/${account.member.id}/roles/${roleId}`,
      )
      .set('Authorization', auth('owner'))
      .expect(204);
    await seen(ServerEvents.ROLE_UNASSIGNED, (p) => p.roleId === roleId);

    await http()
      .delete(`/api/roles/community/${communityId}/${roleId}`)
      .set('Authorization', auth('owner'))
      .expect(204);
    await seen(ServerEvents.ROLE_DELETED, (p) => p.roleId === roleId);
  });

  it('instance roles: assigning one tells the user their own roles changed', async () => {
    const created = await http()
      .post('/api/roles/instance')
      .set('Authorization', auth('owner'))
      .send({ name: 'E2E Instance Role', actions: ['READ_USER'] })
      .expect(201);
    const roleId = (created.body as { id: string }).id;

    await http()
      .post(`/api/roles/instance/${roleId}/assign`)
      .set('Authorization', auth('owner'))
      .send({ userId: account.member.id })
      .expect(204);
    const assigned = await seen<{ userId: string; roleId: string }>(
      ServerEvents.INSTANCE_ROLES_UPDATED,
      (p) => p.roleId === roleId,
    );
    expect(assigned).toEqual({ userId: account.member.id, roleId });

    await http()
      .delete(`/api/roles/instance/${roleId}/users/${account.member.id}`)
      .set('Authorization', auth('owner'))
      .expect(204);
    await http()
      .delete(`/api/roles/instance/${roleId}`)
      .set('Authorization', auth('owner'))
      .expect(204);
  });

  it('friends: a request, its acceptance, a decline, a cancellation and a removal', async () => {
    const request = await http()
      .post(`/api/friends/request/${account.member.id}`)
      .set('Authorization', auth('owner'))
      .expect(201);
    const friendshipId = (request.body as { id: string }).id;
    const sent = await seen<{
      friendshipId: string;
      userAId: string;
      userBId: string;
    }>(
      ServerEvents.FRIEND_REQUEST_SENT,
      (p) => p.friendshipId === friendshipId,
    );
    expect(sent).toEqual({
      friendshipId,
      userAId: account.owner.id,
      userBId: account.member.id,
    });
    const alert = await seen(
      ServerEvents.FRIEND_REQUEST_NOTIFY,
      (p) => p.friendshipId === friendshipId,
    );
    expect(alert).toMatchObject({
      sender: { id: account.owner.id, username: 'se-owner' },
    });
    // The receiver's own sessions only, never the sender's
    const notify: string = ServerEvents.FRIEND_REQUEST_NOTIFY;
    expect(events.filter((e) => e.event === notify).map((e) => e.who)).toEqual([
      'member',
    ]);

    await http()
      .post(`/api/friends/accept/${friendshipId}`)
      .set('Authorization', auth('member'))
      .expect(201);
    await seen(
      ServerEvents.FRIEND_REQUEST_ACCEPTED,
      (p) => p.friendshipId === friendshipId,
    );

    const toDecline = await http()
      .post(`/api/friends/request/${account.extra.id}`)
      .set('Authorization', auth('target'))
      .expect(201);
    const declinedId = (toDecline.body as { id: string }).id;
    await http()
      .delete(`/api/friends/decline/${declinedId}`)
      .set('Authorization', auth('extra'))
      .expect(200);
    await seen(
      ServerEvents.FRIEND_REQUEST_DECLINED,
      (p) => p.friendshipId === declinedId,
    );

    const toCancel = await http()
      .post(`/api/friends/request/${account.owner.id}`)
      .set('Authorization', auth('extra'))
      .expect(201);
    const cancelledId = (toCancel.body as { id: string }).id;
    await http()
      .delete(`/api/friends/cancel/${cancelledId}`)
      .set('Authorization', auth('extra'))
      .expect(200);
    await seen(
      ServerEvents.FRIEND_REQUEST_CANCELLED,
      (p) => p.friendshipId === cancelledId,
    );

    await http()
      .delete(`/api/friends/${friendshipId}`)
      .set('Authorization', auth('member'))
      .expect(200);
    await seen(
      ServerEvents.FRIEND_REMOVED,
      (p) => p.friendshipId === friendshipId,
    );
  });

  it("block and unblock: told to the blocker's own sessions only", async () => {
    await http()
      .post(`/api/users/block/${account.target.id}`)
      .set('Authorization', auth('owner'))
      .expect(201);
    const blocked = await seen<{ blockedUserId: string; blocked: boolean }>(
      ServerEvents.USER_BLOCKS_CHANGED,
      (p) => p.blockedUserId === account.target.id && p.blocked === true,
    );
    expect(blocked).toEqual({
      blockedUserId: account.target.id,
      blocked: true,
    });

    await http()
      .delete(`/api/users/block/${account.target.id}`)
      .set('Authorization', auth('owner'))
      .expect(200);
    await seen(
      ServerEvents.USER_BLOCKS_CHANGED,
      (p) => p.blockedUserId === account.target.id && p.blocked === false,
    );

    const blocksChanged: string = ServerEvents.USER_BLOCKS_CHANGED;
    const heardBy = events
      .filter((e) => e.event === blocksChanged)
      .map((e) => e.who);
    expect(new Set(heardBy)).toEqual(new Set(['owner']));
  });

  it('DM groups: created, a member added, that member leaving', async () => {
    const created = await http()
      .post('/api/direct-messages')
      .set('Authorization', auth('owner'))
      .send({ userIds: [account.member.id], isGroup: true, name: 'Squad' })
      .expect(201);
    const groupId = (created.body as { id: string }).id;
    const createdEvent = await seen<{ groupId: string; memberIds: string[] }>(
      ServerEvents.DM_GROUP_CREATED,
      (p) => p.groupId === groupId,
    );
    expect([...createdEvent.memberIds].sort()).toEqual(
      [account.owner.id, account.member.id].sort(),
    );

    await http()
      .post(`/api/direct-messages/${groupId}/members`)
      .set('Authorization', auth('owner'))
      .send({ userIds: [account.target.id] })
      .expect(201);
    const added = await seen<{ groupId: string; userIds: string[] }>(
      ServerEvents.DM_GROUP_MEMBER_ADDED,
      (p) => p.groupId === groupId,
    );
    expect(added.userIds).toEqual([account.target.id]);

    await http()
      .delete(`/api/direct-messages/${groupId}/members/me`)
      .set('Authorization', auth('target'))
      .expect(204);
    await seen(
      ServerEvents.DM_GROUP_MEMBER_LEFT,
      (p) => p.groupId === groupId && p.userId === account.target.id,
    );
  });

  it('notification read state: a context read, a dismissal and read-all', async () => {
    const mention = (text: string) =>
      socket.member!.timeout(5000).emitWithAck(ClientEvents.SEND_MESSAGE, {
        channelId,
        spans: [{ type: 'USER_MENTION', userId: account.target.id, text }],
        attachments: [],
      });

    const mentioned: unknown = await mention('@target in context');
    const mentionedNotification = await seen<NewNotificationPayload>(
      ServerEvents.NEW_NOTIFICATION,
      (p) => p.messageId === mentioned,
    );

    // Reading the channel reads its mentions too.
    socket.target!.emit(ClientEvents.MARK_AS_READ, {
      channelId,
      lastReadMessageId: mentioned,
    });
    const contextRead = await seen(
      ServerEvents.NOTIFICATIONS_READ,
      (p) => p.scope === 'channel',
    );
    expect(contextRead).toEqual({ scope: 'channel', channelId });

    await http()
      .post(
        `/api/notifications/${mentionedNotification.notificationId}/dismiss`,
      )
      .set('Authorization', auth('target'))
      .expect(200);
    await seen(
      ServerEvents.NOTIFICATION_DISMISSED,
      (p) => p.notificationId === mentionedNotification.notificationId,
    );

    const unread: unknown = await mention('@target once more');
    await seen(ServerEvents.NEW_NOTIFICATION, (p) => p.messageId === unread);

    await http()
      .post('/api/notifications/read-all')
      .set('Authorization', auth('target'))
      .expect(200);
    await seen(ServerEvents.NOTIFICATIONS_READ, (p) => p.scope === 'all');
  });

  it("notification levels and settings: told to the user's own sessions only", async () => {
    // A second device of the user's.
    const device = await connect('target-device', token.target);
    await subscribe(device);
    const levels = ServerEvents.CHANNEL_NOTIFICATION_LEVEL_UPDATED as string;
    const saved = ServerEvents.NOTIFICATION_SETTINGS_UPDATED as string;
    const got = (who: string, event: string) =>
      events.filter((e) => e.who === who && e.event === event);
    const override = `/api/notifications/channels/${channelId}/override`;

    await http()
      .put(override)
      .set('Authorization', auth('target'))
      .send({ level: 'none' })
      .expect(200);
    await http()
      .delete(override)
      .set('Authorization', auth('target'))
      .expect(204);
    await http()
      .put('/api/notifications/settings')
      .set('Authorization', auth('target'))
      .send({ defaultChannelLevel: 'all' })
      .expect(200);

    // Each other user makes a change of their own: a socket delivers in
    // order, so once theirs is in, one of target's sent to them would be too.
    for (const who of ['owner', 'member'] as const) {
      await http()
        .put(override)
        .set('Authorization', auth(who))
        .send({ level: 'mentions' })
        .expect(200);
      await http()
        .put('/api/notifications/settings')
        .set('Authorization', auth(who))
        .send({ playSound: false })
        .expect(200);
    }
    await seen(saved, (p) => p.userId === account.member.id);
    await seen(saved, (p) => p.userId === account.owner.id);
    await seen(saved, (p) => p.userId === account.target.id);

    for (const who of ['target', 'target-device']) {
      const deadline = Date.now() + 10000;
      while (got(who, saved).length < 1 && Date.now() < deadline) {
        await new Promise((r) => setTimeout(r, 20));
      }
      expect(got(who, levels).map((e) => e.payload)).toEqual([
        { channelId, level: 'none' },
        { channelId, level: null },
      ]);
      expect(got(who, saved).map((e) => e.payload)).toEqual([
        expect.objectContaining({
          userId: account.target.id,
          defaultChannelLevel: 'all',
        }),
      ]);
    }
    for (const who of ['owner', 'member'] as const) {
      expect(got(who, levels).map((e) => e.payload)).toEqual([
        { channelId, level: 'mentions' },
      ]);
      expect(got(who, saved).map((e) => e.payload)).toEqual([
        expect.objectContaining({ userId: account[who].id }),
      ]);
    }
  });

  it('a profile change: USER_PROFILE_UPDATED', async () => {
    await http()
      .patch('/api/users/profile')
      .set('Authorization', auth('member'))
      .send({ displayName: 'Member' })
      .expect(200);
    const payload = await seen(ServerEvents.USER_PROFILE_UPDATED);
    expect(payload.displayName).toBe('Member');
  });

  it('membership and moderation: added, timed out, kicked, banned', async () => {
    socket.extra = await connect('extra', token.extra);
    await subscribe(socket.extra);
    await http()
      .post('/api/membership')
      .set('Authorization', auth('owner'))
      .send({ userId: account.extra.id, communityId })
      .expect(201);
    await seen(
      ServerEvents.MEMBER_ADDED_TO_COMMUNITY,
      (p) => p.userId === account.extra.id,
    );

    // A voluntary leave reaches the leaver's own sessions as its own event,
    // then they are added again for the kick below
    await http()
      .delete(`/api/membership/leave/${communityId}`)
      .set('Authorization', auth('extra'))
      .expect(204);
    await seen(
      ServerEvents.MEMBER_LEFT_COMMUNITY,
      (p) => p.userId === account.extra.id,
    );
    await http()
      .post('/api/membership')
      .set('Authorization', auth('owner'))
      .send({ userId: account.extra.id, communityId })
      .expect(201);

    await http()
      .post(`/api/moderation/timeout/${communityId}/${account.target.id}`)
      .set('Authorization', auth('owner'))
      .send({ durationSeconds: 60, reason: 'cool down' })
      .expect(200);
    await seen(ServerEvents.USER_TIMED_OUT);
    await http()
      .delete(`/api/moderation/timeout/${communityId}/${account.target.id}`)
      .set('Authorization', auth('owner'))
      .send({})
      .expect(200);
    await seen(ServerEvents.TIMEOUT_REMOVED);

    await http()
      .post(`/api/moderation/kick/${communityId}/${account.extra.id}`)
      .set('Authorization', auth('owner'))
      .send({})
      .expect(200);
    await seen(ServerEvents.USER_KICKED);

    await http()
      .post(`/api/moderation/ban/${communityId}/${account.target.id}`)
      .set('Authorization', auth('owner'))
      .send({ reason: 'enough' })
      .expect(200);
    await seen(ServerEvents.USER_BANNED);

    await http()
      .delete(`/api/moderation/ban/${communityId}/${account.target.id}`)
      .set('Authorization', auth('owner'))
      .send({})
      .expect(200);
    await seen(
      ServerEvents.USER_UNBANNED,
      (p) => p.userId === account.target.id,
    );
  });

  it('a private channel: its member is told it was added and removed', async () => {
    const created = await http()
      .post('/api/channels')
      .set('Authorization', auth('owner'))
      .send({ name: 'secret', communityId, type: 'TEXT', isPrivate: true })
      .expect(201);
    const id = (created.body as { id: string }).id;

    await http()
      .post('/api/channel-membership')
      .set('Authorization', auth('owner'))
      .send({ userId: account.member.id, channelId: id })
      .expect(201);
    const added = await seen(
      ServerEvents.PRIVATE_CHANNEL_ADDED,
      (p) => p.channelId === id,
    );
    expect(added).toEqual({ communityId, channelId: id });

    await http()
      .delete(`/api/channel-membership/channel/${id}/user/${account.member.id}`)
      .set('Authorization', auth('owner'))
      .expect(204);
    await seen(ServerEvents.PRIVATE_CHANNEL_REMOVED, (p) => p.channelId === id);
  });

  it('community assets: emoji, soundboard, alias groups and webhooks', async () => {
    const database = app.get(DatabaseService);

    // Emoji and soundboard reference an uploaded file; create the rows
    // directly since the upload step is not what this contract checks.
    const emojiFile = await database.file.create({
      data: {
        filename: 'blob.png',
        mimeType: 'image/png',
        fileType: 'IMAGE',
        size: 10,
        checksum: 'emoji-checksum',
        resourceType: 'CUSTOM_EMOJI',
        fileCommunityId: communityId,
        storagePath: 'test/blob.png',
        uploadedById: account.owner.id,
      },
    });
    const emoji = await app
      .get(CustomEmojiService)
      .createEmoji(
        communityId,
        { name: 'party_blob', fileId: emojiFile.id },
        account.owner.id,
      );
    await seen(
      ServerEvents.CUSTOM_EMOJI_CREATED,
      (p) => p.emojiId === emoji.id,
    );
    await app.get(CustomEmojiService).deleteEmoji(communityId, emoji.id);
    await seen(
      ServerEvents.CUSTOM_EMOJI_DELETED,
      (p) => p.emojiId === emoji.id,
    );

    const soundFile = await database.file.create({
      data: {
        filename: 'airhorn.mp3',
        mimeType: 'audio/mpeg',
        fileType: 'AUDIO',
        size: 10,
        checksum: 'sound-checksum',
        resourceType: 'SOUNDBOARD_SOUND',
        fileCommunityId: communityId,
        storagePath: 'test/airhorn.mp3',
        uploadedById: account.owner.id,
      },
    });
    const sound = await app
      .get(SoundboardService)
      .createSound(communityId, account.owner.id, {
        name: 'airhorn',
        fileId: soundFile.id,
      });
    await seen(
      ServerEvents.SOUNDBOARD_SOUND_CREATED,
      (p) => p.soundId === sound.id,
    );
    const entrance = await http()
      .put(`/api/soundboard/community/${communityId}/entrance`)
      .set('Authorization', auth('member'))
      .send({ soundId: sound.id })
      .expect(200);
    expectConforms('EntranceSoundDto', 'entrance answer', entrance.body);
    expect(
      await seen(
        ServerEvents.ENTRANCE_SOUND_UPDATED,
        (p) => p.communityId === communityId,
      ),
    ).toEqual(entrance.body);
    await app.get(SoundboardService).deleteSound(communityId, sound.id);
    await seen(
      ServerEvents.SOUNDBOARD_SOUND_DELETED,
      (p) => p.soundId === sound.id,
    );

    const group = await http()
      .post(`/api/alias-groups/community/${communityId}`)
      .set('Authorization', auth('owner'))
      .send({ name: 'team' })
      .expect(201);
    const groupId = (group.body as { id: string }).id;
    await seen(ServerEvents.ALIAS_GROUP_CREATED, (p) => p.groupId === groupId);

    await http()
      .put(`/api/alias-groups/${groupId}`)
      .set('Authorization', auth('owner'))
      .send({ name: 'team-two' })
      .expect(200);
    await seen(ServerEvents.ALIAS_GROUP_UPDATED, (p) => p.groupId === groupId);

    await http()
      .put(`/api/alias-groups/${groupId}/members`)
      .set('Authorization', auth('owner'))
      .send({ memberIds: [account.member.id] })
      .expect(204);
    await seen(
      ServerEvents.ALIAS_GROUP_MEMBERS_UPDATED,
      (p) => p.groupId === groupId,
    );

    await http()
      .delete(`/api/alias-groups/${groupId}`)
      .set('Authorization', auth('owner'))
      .expect(204);
    await seen(ServerEvents.ALIAS_GROUP_DELETED, (p) => p.groupId === groupId);

    const webhook = await http()
      .post(`/api/channels/${channelId}/webhooks`)
      .set('Authorization', auth('owner'))
      .send({ name: 'CI Bot' })
      .expect(201);
    const webhookId = (webhook.body as { id: string }).id;
    await seen(ServerEvents.WEBHOOK_CREATED, (p) => p.webhookId === webhookId);

    await http()
      .delete(`/api/channels/${channelId}/webhooks/${webhookId}`)
      .set('Authorization', auth('owner'))
      .expect(204);
    await seen(ServerEvents.WEBHOOK_DELETED, (p) => p.webhookId === webhookId);
  });

  it('a community: updated, deleted', async () => {
    const created = await http()
      .post('/api/community')
      .set('Authorization', auth('owner'))
      .send({ name: 'Short lived', description: 'e2e' })
      .expect(201);
    const id = (created.body as { id: string }).id;
    await subscribe(socket.owner!);

    await http()
      .patch(`/api/community/${id}`)
      .set('Authorization', auth('owner'))
      .send({ name: 'Renamed' })
      .expect(200);
    const updated = await seen(
      ServerEvents.COMMUNITY_UPDATED,
      (p) => p.communityId === id,
    );
    expect(updated.name).toBe('Renamed');

    await http()
      .delete(`/api/community/${id}`)
      .set('Authorization', auth('owner'))
      .expect(204);
    await seen(ServerEvents.COMMUNITY_DELETED, (p) => p.communityId === id);
  });

  it('a session: TOKEN_EXPIRING, then SESSION_TERMINATED', async () => {
    // The socket's expiry timer is armed when it authenticates, so the token
    // must still have a comfortable lifetime left by then. With a 2-second
    // token the connection alone could consume it: the token expires in
    // SESSION_TERMINATED without a warning (the warning is never earlier than
    // MIN_WARNING_DELAY_MS, 1s, after binding), or the handshake is refused
    // outright. 8 seconds leaves the connection ample room and keeps the
    // warning (1s after binding) well before expiry.
    const shortLived = app.get(JwtService).sign(
      {
        sub: account.owner.id,
        username: account.owner.username,
        role: account.owner.role,
        jti: randomUUID(),
      },
      { expiresIn: 8 },
    );

    // connect() attaches the listener before the socket connects and rejects
    // on connect_error, so a refused handshake fails here rather than as a
    // timeout waiting for events that were never going to arrive.
    await connect('short-lived', shortLived);

    const expiring = await seen(ServerEvents.TOKEN_EXPIRING);
    expect(typeof expiring.expiresAt).toBe('string');

    const ended = await seen(ServerEvents.SESSION_TERMINATED);
    expect(ended.reason).toBe('TOKEN_EXPIRED');
  });

  it('a desktop sign-in: DESKTOP_SIGN_IN to the other sessions', async () => {
    const verifier = randomBytes(32).toString('base64url');
    const challenge = createHash('sha256').update(verifier).digest('base64url');
    const authorized = await http()
      .post('/api/auth/desktop/authorize')
      .set('Authorization', auth('member'))
      .send({
        codeChallenge: challenge,
        codeChallengeMethod: 'S256',
        password: 'Password123!',
      })
      .expect(200);
    await http()
      .post('/api/auth/desktop/token')
      .set(
        'User-Agent',
        'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 SemaphoreChat/0.6.0 Chrome/140.0.0.0 Electron/39.0.0',
      )
      .set('X-Device-Id', randomUUID())
      .send({
        code: (authorized.body as { code: string }).code,
        codeVerifier: verifier,
      })
      .expect(200);

    const signedIn = await seen(ServerEvents.DESKTOP_SIGN_IN);
    expect(typeof signedIn.signedInAt).toBe('string');
  });

  it('the reauthenticate acknowledgement', async () => {
    const result: unknown = await socket
      .member!.timeout(5000)
      .emitWithAck(ClientEvents.REAUTHENTICATE, { token: auth('member') });
    expectConforms('ReauthenticateResultDto', 'reauth ok', result);
    expect(result).toMatchObject({ ok: true });

    const refused: unknown = await socket
      .member!.timeout(5000)
      .emitWithAck(ClientEvents.REAUTHENTICATE, { token: 'Bearer nonsense' });
    expectConforms('ReauthenticateResultDto', 'reauth refused', refused);
    expect(refused).toEqual({ ok: false, error: 'AUTH_FAILED' });
  });

  describe('everything the sockets received', () => {
    const declared = () => new Set(declaredServerEvents());

    it('every payload conforms to its declared schema', () => {
      const problems = events
        .filter((e) => declared().has(e.event))
        .flatMap((e) =>
          schemaErrors(serverEventComponent(e.event), e.payload).map(
            (error) => `${e.event}: ${error}`,
          ),
        );

      expect(problems).toEqual([]);
    });

    it('every event the server sends is declared', () => {
      const undeclared = new Set(
        events
          .map((e) => e.event)
          .filter((event) => !declared().has(event))
          // The ack of a voice or presence call goes back through Socket.IO
          .filter((event) => event !== 'exception'),
      );

      expect([...undeclared]).toEqual([]);
    });

    it('drove every declared event, except those it can name a reason for', () => {
      const elsewhere = new Set<string>([
        // message-wire-contract.e2e-spec.ts
        ServerEvents.NEW_MESSAGE,
        ServerEvents.NEW_DM,
        ServerEvents.UPDATE_MESSAGE,
        ServerEvents.DELETE_MESSAGE,
        ServerEvents.REACTION_ADDED,
        ServerEvents.REACTION_REMOVED,
        ServerEvents.NEW_THREAD_REPLY,
        ServerEvents.THREAD_REPLY_COUNT_UPDATED,
        ServerEvents.MESSAGE_PINNED,
        ServerEvents.MESSAGE_UNPINNED,
        // e2ee.service.spec.ts: emitted by the /e2ee device and list routes
        ServerEvents.E2EE_DEVICE_WAITING,
        ServerEvents.E2EE_DEVICE_ADDED,
        ServerEvents.E2EE_LIST_CHANGED,
        // dm-encryption.e2e-spec.ts: received by a socket, payload compared
        ServerEvents.DM_ENCRYPTION_CHANGED,
        // e2ee-reactions.e2e-spec.ts: received by a socket, payload compared
        ServerEvents.SEALED_REACTION_CHANGED,
      ]);
      const notDriven = new Set<string>([
        // Need a running replay recorder: the compiler checks these against the
        // generated types instead
        ServerEvents.REPLAY_BUFFER_STOPPED,
        ServerEvents.REPLAY_BUFFER_FAILED,
        ServerEvents.EGRESS_SEGMENTS_READY,
        // Need a replay recording and the clip job
        ServerEvents.REPLAY_CLIP_READY,
        ServerEvents.REPLAY_CLIP_FAILED,
      ]);
      const received = new Set(events.map((e) => e.event));
      const missing = declaredServerEvents().filter(
        (event) =>
          !received.has(event) &&
          !elsewhere.has(event) &&
          !notDriven.has(event),
      );

      // Named in the failure's object key so a missing event reads as itself
      // instead of an anonymous empty-array diff.
      expect({ eventsNotDriven: missing }).toEqual({ eventsNotDriven: [] });
    });

    it('nothing carries a sensitive user field', () => {
      const raw = JSON.stringify(events.filter((e) => declared().has(e.event)));
      const found = SENSITIVE_USER_FIELDS.filter(
        // Not a user's field on these payloads: a notification's own timestamp
        (field) => field !== 'createdAt' && raw.includes(`"${field}"`),
      );

      expect(found).toEqual([]);
    });
  });
});
