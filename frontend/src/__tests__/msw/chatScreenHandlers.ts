/**
 * What an open conversation asks for besides its messages. Not defaults: a chat
 * test adds them with `server.use(...chatScreenHandlers)`. The people are the
 * ones those tests seed (`me`, `u-aiko`).
 */
import { http, HttpResponse } from 'msw';
import type {
  AliasGroupSummaryDto,
  ChannelDto,
  ChannelNotificationOverrideDto,
  CustomEmojiDto,
  DmPeerReadDto,
  PinnedMessageDto,
  UserEntity,
  UserNotificationSettingsDto,
} from '../../api-client/types.gen';

const API = 'http://localhost:3000/api';
const AT = '2025-01-01T00:00:00Z';

const person = (id: string, displayName: string): UserEntity => ({
  id,
  username: displayName.toLowerCase(),
  displayName,
  role: 'USER',
  avatarUrl: null,
  bannerUrl: null,
  lastSeen: null,
  bio: null,
  status: null,
});

const settings: UserNotificationSettingsDto = {
  id: 'settings-msw',
  userId: 'me',
  desktopEnabled: true,
  playSound: true,
  soundType: 'default',
  doNotDisturb: false,
  dndStartTime: null,
  dndEndTime: null,
  dndTimezone: null,
  defaultChannelLevel: 'mentions',
  dmNotifications: true,
  friendRequestNotifications: true,
  createdAt: AT,
  updatedAt: AT,
};

export const chatScreenHandlers = [
  http.get(`${API}/users/me`, () => HttpResponse.json<UserEntity>(person('me', 'Me'))),
  http.get(`${API}/users/u-aiko`, () => HttpResponse.json<UserEntity>(person('u-aiko', 'Aiko'))),
  http.get(`${API}/alias-groups/community/c-1`, () => HttpResponse.json<AliasGroupSummaryDto[]>([])),
  http.get(`${API}/channels/community/c-1/mentionable`, () => HttpResponse.json<ChannelDto[]>([])),
  http.get(`${API}/custom-emoji/community/c-1`, () => HttpResponse.json<CustomEmojiDto[]>([])),
  http.get(`${API}/moderation/pins/ch-1`, () => HttpResponse.json<PinnedMessageDto[]>([])),
  http.get(`${API}/notifications/settings`, () => HttpResponse.json<UserNotificationSettingsDto>(settings)),
  // null: the reader has no override for the channel.
  http.get(`${API}/notifications/channels/ch-1/override`, () => HttpResponse.json<ChannelNotificationOverrideDto | null>(null)),
  http.get(`${API}/read-receipts/dm-peer-reads/dm-a`, () => HttpResponse.json<DmPeerReadDto[]>([])),
];
