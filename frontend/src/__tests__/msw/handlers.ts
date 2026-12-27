import { http, HttpResponse } from 'msw';
import { MAX_MESSAGE_LENGTH } from '../../../../shared/src/messageLimits';
import type {
  AppearanceSettingsResponseDto,
  BulkPresenceResponseDto,
  ChannelDto,
  ConnectionInfoResponseDto,
  DmGroupResponseDto,
  LoginResponseDto,
  PaginatedMembershipsResponseDto,
  PaginatedMessagesResponseDto,
  PublicSettingsResponseDto,
  SuccessMessageDto,
  ThreadRepliesResponseDto,
  UnreadCountDto,
  UserEntity,
} from '../../api-client/types.gen';

const BASE_URL = 'http://localhost:3000';

/** Default channel messages response */
const channelMessagesResponse: PaginatedMessagesResponseDto = {
  messages: [
    {
      id: 'msw-msg-1',
      channelId: 'ch-msw',
      directMessageGroupId: null,
      authorId: 'user-1',
      spans: [],
      attachments: [],
      pendingAttachments: 0,
      reactions: [],
      replyCount: 0,
      lastReplyAt: null,
      pinned: false,
      pinnedAt: null,
      pinnedBy: null,
      sentAt: '2025-01-01T00:00:00Z',
      editedAt: null,
      deletedAt: null,
      linkPreviews: null,
      parentMessageId: null,
      replyToId: null,
      replyTo: null,
      webhook: null,
    },
  ],
  continuationToken: undefined,
};

/** Default DM messages response */
const dmMessagesResponse: PaginatedMessagesResponseDto = {
  messages: [
    {
      id: 'msw-dm-1',
      channelId: null,
      directMessageGroupId: 'dm-msw',
      authorId: 'user-2',
      spans: [],
      attachments: [],
      pendingAttachments: 0,
      reactions: [],
      replyCount: 0,
      lastReplyAt: null,
      pinned: false,
      pinnedAt: null,
      pinnedBy: null,
      sentAt: '2025-01-01T00:00:00Z',
      editedAt: null,
      deletedAt: null,
      linkPreviews: null,
      parentMessageId: null,
      replyToId: null,
      replyTo: null,
      webhook: null,
    },
  ],
  continuationToken: undefined,
};

/** Default thread replies response */
const threadRepliesResponse: ThreadRepliesResponseDto = {
  replies: [
    {
      id: 'msw-reply-1',
      channelId: 'ch-msw',
      directMessageGroupId: null,
      authorId: 'user-1',
      spans: [],
      attachments: [],
      pendingAttachments: 0,
      reactions: [],
      replyCount: 0,
      lastReplyAt: null,
      pinned: false,
      pinnedAt: null,
      pinnedBy: null,
      sentAt: '2025-01-01T00:00:00Z',
      editedAt: null,
      deletedAt: null,
      parentMessageId: 'parent-msw',
    } as never,
  ],
  continuationToken: undefined,
};

/** Auth handlers */
const authHandlers = [
  http.post(`${BASE_URL}/api/auth/login`, async ({ request }) => {
    const body = await request.json() as { username: string; password: string };
    if (body.username === 'invalid') {
      return HttpResponse.json({ message: 'Invalid credentials' }, { status: 401 });
    }
    return HttpResponse.json<LoginResponseDto>({
      accessToken: 'mock-access-token',
      refreshToken: 'mock-refresh-token',
    });
  }),
];

/** User handlers */
const userHandlers = [
  http.post(`${BASE_URL}/api/users`, () => {
    return HttpResponse.json<UserEntity>({
      id: 'new-user-1',
      username: 'newuser',
      displayName: null,
      role: 'USER',
      avatarUrl: null,
      bannerUrl: null,
      lastSeen: null,
      bio: null,
      status: null,
    });
  }),

  // No custom invite link (community settings > Invites).
  http.get(`${BASE_URL}/api/invite/custom/:communityId`, ({ params }) =>
    HttpResponse.json({ communityId: String(params.communityId), name: null, uses: 0, allowsSignUp: false }),
  ),

  http.get(`${BASE_URL}/api/users/profile`, () => {
    return HttpResponse.json<UserEntity>({
      id: 'current-user-1',
      username: 'testuser',
      displayName: 'Test User',
      role: 'USER',
      avatarUrl: null,
      bannerUrl: null,
      lastSeen: null,
      bio: null,
      status: null,
    });
  }),

  // The appearance settings every screen reads (theme, loading pictures from other sites).
  http.get(`${BASE_URL}/api/appearance-settings`, () => {
    return HttpResponse.json<AppearanceSettingsResponseDto>({
      id: 'appearance-msw',
      userId: 'current-user-1',
      themeMode: 'dark',
      accentColor: 'purple',
      intensity: 'minimal',
      baseColor: '#8e75ff',
      darkTheme: null,
      lightTheme: null,
      customDark: null,
      customLight: null,
      customBaseColor: '#8e75ff',
      customIntensity: 'minimal',
      matchSystem: false,
      loadRemoteContent: true,
      createdAt: '2025-01-01T00:00:00Z',
      updatedAt: '2025-01-01T00:00:00Z',
    });
  }),
];

/** Membership handlers */
const membershipHandlers = [
  // Paginated envelope: { members, continuationToken? } — mirrors the
  // messages continuationToken pattern.
  http.get(`${BASE_URL}/api/membership/community/:communityId`, () => {
    return HttpResponse.json<PaginatedMembershipsResponseDto>({
      members: [
        {
          id: 'membership-1',
          userId: 'current-user-1',
          communityId: 'community-1',
          joinedAt: '2025-01-01T00:00:00Z',
          roles: [],
          user: {
            id: 'current-user-1',
            username: 'testuser',
            displayName: 'Test User',
            avatarUrl: null,
            status: null,
            role: 'USER',
            bannerUrl: null,
            lastSeen: null,
            bio: null,
          },
        },
      ],
      continuationToken: undefined,
    });
  }),
];

/**
 * Effective channel permissions (useChannelPermissions). The default answers
 * 503 so the hook fails open (every capability allowed) whatever channel ids
 * a test uses; tests about permissions install their own handler with
 * `server.use(...)` returning the channels' capabilities.
 */
export const channelPermissionsUnavailableHandler = http.get(
  `${BASE_URL}/api/channels/community/:communityId/permissions/me`,
  () => new HttpResponse(null, { status: 503 }),
);

/** Channel handlers */
const channelHandlers = [
  channelPermissionsUnavailableHandler,
  http.get(`${BASE_URL}/api/channels/community/:communityId`, () => {
    return HttpResponse.json<ChannelDto[]>([
      {
        id: 'ch-1',
        name: 'general',
        communityId: 'community-1',
        type: 'TEXT',
        isPrivate: false,
        createdAt: '2025-01-01T00:00:00Z',
        position: 0,
        slowmodeSeconds: 0,
        voiceBitrateKbps: null,
        preset: 'NORMAL',
      },
      {
        id: 'ch-2',
        name: 'voice-chat',
        communityId: 'community-1',
        type: 'VOICE',
        isPrivate: false,
        createdAt: '2025-01-01T00:00:00Z',
        position: 1,
        slowmodeSeconds: 0,
        voiceBitrateKbps: null,
        preset: 'NORMAL',
      },
    ]);
  }),
];

/** DM handlers */
const dmHandlers = [
  http.get(`${BASE_URL}/api/direct-messages`, () => {
    return HttpResponse.json<DmGroupResponseDto[]>([]);
  }),

  http.post(`${BASE_URL}/api/direct-messages`, () => {
    return HttpResponse.json<DmGroupResponseDto>({
      id: 'new-dm-1',
      name: null,
      isGroup: false,
      createdAt: new Date().toISOString(),
      members: [],
    });
  }),

  http.get(`${BASE_URL}/api/direct-messages/:id`, ({ params }) => {
    return HttpResponse.json<DmGroupResponseDto>({
      id: params.id as string,
      name: null,
      isGroup: false,
      createdAt: '2025-01-01T00:00:00Z',
      members: [
        {
          id: 'member-1',
          userId: 'current-user-1',
          joinedAt: '2025-01-01T00:00:00Z',
          user: { id: 'current-user-1', username: 'testuser', displayName: 'Test User', avatarUrl: null },
        },
        {
          id: 'member-2',
          userId: 'other-user-1',
          joinedAt: '2025-01-01T00:00:00Z',
          user: { id: 'other-user-1', username: 'otheruser', displayName: 'Other User', avatarUrl: null },
        },
      ],
    });
  }),

  http.get(`${BASE_URL}/api/livekit/connection-info`, () => {
    return HttpResponse.json<ConnectionInfoResponseDto>({ url: 'ws://localhost:7880' });
  }),
];

/** Instance handlers */
const instanceHandlers = [
  http.get(`${BASE_URL}/api/instance/settings/public`, () => {
    return HttpResponse.json<PublicSettingsResponseDto>({
      name: 'Semaphore Chat',
      registrationMode: 'OPEN',
      maxFileSizeBytes: 524288000,
      passwordResetEnabled: false,
      desktopBrowserLogin: true,
      appBrowserLogin: true,
      deviceLinkNotes: true,
      apiLevel: 1,
      passwordSignIn: true,
      deviceLinkSignIn: true,
      encryptedDms: false,
      oidc: null,
      attachmentTypeCaps: { imageBytes: 524288000, videoBytes: 524288000, audioBytes: 524288000, documentBytes: 524288000 },
      maxMessageLength: MAX_MESSAGE_LENGTH,
      gifSearchEnabled: false,
    });
  }),
];

/** Moderation handlers */
const moderationHandlers = [
  http.post(`${BASE_URL}/api/moderation/ban/:communityId/:userId`, () => {
    return HttpResponse.json<SuccessMessageDto>({ success: true, message: 'ok' });
  }),

  http.post(`${BASE_URL}/api/moderation/timeout/:communityId/:userId`, () => {
    return HttpResponse.json<SuccessMessageDto>({ success: true, message: 'ok' });
  }),

  http.post(`${BASE_URL}/api/moderation/kick/:communityId/:userId`, () => {
    return HttpResponse.json<SuccessMessageDto>({ success: true, message: 'ok' });
  }),
];

/**
 * Background queries most screens fire (unread badges, presence dots). Without
 * handlers they fell through to the real network, which fails in CI; under
 * msw 3 those failed passthrough requests broke unrelated queries in the same
 * test (DirectMessageList). Empty results: no unread counts, nobody online.
 */
const backgroundHandlers = [
  http.get(`${BASE_URL}/api/read-receipts/unread-counts`, () => {
    return HttpResponse.json<UnreadCountDto[]>([]);
  }),

  http.get(`${BASE_URL}/api/presence/users/:userIds`, () => {
    return HttpResponse.json<BulkPresenceResponseDto>({ presence: {}, idleUserIds: [] });
  }),

  // Community presence answers 404 by default, so screens that don't test the
  // endpoint keep the page-based "N online" fallback instead of a made-up count.
  http.get(`${BASE_URL}/api/presence/community/:communityId`, () => {
    return HttpResponse.json(
      { statusCode: 404, message: 'Not Found', error: 'Not Found' },
      { status: 404 },
    );
  }),
];

// Role styles and online members (#1285): none by default.
const roleStylesHandlers = [
  http.get(`${BASE_URL}/api/roles/community/:communityId/styles`, () => HttpResponse.json({ statusCode: 404 }, { status: 404 })),
  http.get(`${BASE_URL}/api/membership/community/:communityId/online`, () => HttpResponse.json({ statusCode: 404 }, { status: 404 })),
];

export const handlers = [
  ...roleStylesHandlers,
  // A server older than the list of channel overrides (#1444): no channel is dimmed. Tests of muting override it.
  http.get(`${BASE_URL}/api/notifications/channel-overrides`, () => new HttpResponse(null, { status: 404 })),
  http.get(`${BASE_URL}/api/messages/channel/:channelId`, () => {
    return HttpResponse.json<PaginatedMessagesResponseDto>(channelMessagesResponse);
  }),

  http.get(`${BASE_URL}/api/messages/group/:groupId`, () => {
    return HttpResponse.json<PaginatedMessagesResponseDto>(dmMessagesResponse);
  }),

  http.get(`${BASE_URL}/api/threads/:parentMessageId/replies`, () => {
    return HttpResponse.json<ThreadRepliesResponseDto>(threadRepliesResponse);
  }),

  ...authHandlers,
  ...userHandlers,
  ...membershipHandlers,
  ...channelHandlers,
  ...dmHandlers,
  ...instanceHandlers,
  ...moderationHandlers,
  ...backgroundHandlers,
];
