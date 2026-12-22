import { defineScreen } from '../fixtures/screenStory';
import { http, HttpResponse } from 'msw';
import { bigCommunityScenario } from '../fixtures/scenarios';

export const Settings = defineScreen(bigCommunityScenario, '/settings');

/** The Settings page with "Load pictures and previews from other sites" off (the Privacy section). */
export const SettingsRemoteContentOff = defineScreen({ ...bigCommunityScenario, loadRemoteContent: false }, '/settings');
SettingsRemoteContentOff.meta = { viewports: ['desktop', 'phone'] };

/** The notification settings row as the story fixtures serve it, with a field or two changed. */
const notificationSettings = (overrides: Record<string, unknown>) =>
  http.get('/api/notifications/settings', () =>
    HttpResponse.json({
      id: 'notif-settings-1',
      userId: bigCommunityScenario.me.id,
      desktopEnabled: true,
      playSound: true,
      soundType: 'default',
      doNotDisturb: false,
      defaultChannelLevel: 'mentions',
      dmNotifications: true,
      friendRequestNotifications: true,
      ...overrides,
    }));

/** Friend request alerts turned off. */
export const SettingsFriendRequestsOff = defineScreen(bigCommunityScenario, '/settings');
SettingsFriendRequestsOff.msw = [notificationSettings({ friendRequestNotifications: false }), ...(SettingsFriendRequestsOff.msw ?? [])];
SettingsFriendRequestsOff.meta = { viewports: ['desktop', 'phone'] };

/** A server without the friend request setting: no switch for it. */
export const SettingsNoFriendRequestSetting = defineScreen(bigCommunityScenario, '/settings');
SettingsNoFriendRequestSetting.msw = [notificationSettings({ friendRequestNotifications: undefined }), ...(SettingsNoFriendRequestSetting.msw ?? [])];
SettingsNoFriendRequestSetting.meta = { viewports: ['desktop', 'phone'] };

/** The Friends page as a clicked friend request alert opens it: on the pending requests. */
export const FriendsPendingFromAlert = defineScreen(bigCommunityScenario, '/friends?tab=pending');
