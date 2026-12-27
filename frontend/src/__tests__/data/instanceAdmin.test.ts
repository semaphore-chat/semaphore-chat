/**
 * The instance admin pages' pure parts (#848 C4): who may open which page (each gate is the server's), the invite
 * states and filters, the settings draft's changes and the permission catalog's plain labels.
 */
import { describe, expect, it } from 'vitest';
import { hasInstanceAdmin, instanceAdminAccess, storageKindLabel } from '../../data/instanceAdmin';
import { inviteMatches, statusLabel, toAdminInvite, usesLabel, type AdminInvite } from '../../data/adminInvites';
import { draftFieldErrors, draftFromSettings, settingsChanges } from '../../data/adminSettings';
import { INSTANCE_ADMIN_ACTIONS, isDefaultInstanceRole, permissionCount } from '../../data/adminRoles';
import type { InstanceSettingsResponseDto, InviteResponseDto } from '../../api-client/types.gen';

const held = (...actions: string[]) => new Set(actions);
const NONE = new Set<string>();
const AT = '2026-01-01T00:00:00.000Z';
const NOW = Date.parse('2026-01-02T00:00:00.000Z');

const inviteDto = (overrides: Partial<InviteResponseDto> = {}): InviteResponseDto => ({
  id: 'i-1',
  code: 'abc123',
  createdById: 'u-1',
  maxUses: null,
  uses: 0,
  validUntil: null,
  createdAt: AT,
  disabled: false,
  createdBy: { id: 'u-1', username: 'ada', displayName: null },
  defaultCommunities: [],
  usages: [],
  ...overrides,
});

describe('instanceAdminAccess', () => {
  it('the instance owner may open every page and use every action', () => {
    const access = instanceAdminAccess('all');
    expect(Object.values(access.sections).every(Boolean)).toBe(true);
    expect(access.rights.users.roles).toBe(true);
    expect(access.rights.settings.write).toBe(true);
    expect(hasInstanceAdmin(access)).toBe(true);
  });

  it('a plain member opens nothing', () => {
    const access = instanceAdminAccess(NONE);
    expect(Object.values(access.sections).some(Boolean)).toBe(false);
    expect(hasInstanceAdmin(access)).toBe(false);
  });

  it('each page follows the permission its endpoint checks', () => {
    const pages = (...actions: string[]) =>
      Object.entries(instanceAdminAccess(held(...actions)).sections)
        .filter(([, open]) => open)
        .map(([id]) => id);
    expect(pages('READ_INSTANCE_STATS')).toEqual(['dashboard']);
    expect(pages('READ_USER')).toEqual(['users']);
    expect(pages('READ_ALL_COMMUNITIES')).toEqual(['communities']);
    expect(pages('READ_INSTANCE_INVITE')).toEqual(['invites']);
    expect(pages('READ_INSTANCE_SETTINGS')).toEqual(['roles', 'settings']);
    expect(pages('MANAGE_USER_STORAGE')).toEqual(['storage']);
  });

  it('the sign-in page is the owner’s alone, whatever actions someone holds', () => {
    expect(instanceAdminAccess('all').sections.signIn).toBe(true);
    const everything = held('READ_INSTANCE_SETTINGS', 'UPDATE_INSTANCE_SETTINGS', 'UPDATE_USER');
    expect(instanceAdminAccess(everything, { id: 'u', isOwner: false }).sections.signIn).toBe(false);
    expect(instanceAdminAccess(NONE, { id: 'u', isOwner: true }).rights.signIn.read).toBe(true);
  });

  it('an action without its page’s read permission opens nothing', () => {
    expect(instanceAdminAccess(held('BAN_USER')).sections.users).toBe(false);
    expect(instanceAdminAccess(held('DELETE_COMMUNITY')).sections.communities).toBe(false);
    expect(instanceAdminAccess(held('UPDATE_INSTANCE_SETTINGS')).sections.settings).toBe(false);
  });

  it('the users page’s actions follow their own permissions', () => {
    expect(instanceAdminAccess(held('READ_USER')).rights.users).toEqual({
      read: true,
      update: false,
      ban: false,
      remove: false,
      roles: false,
      actorIsOwner: false,
      actorId: null,
    });
    expect(instanceAdminAccess(held('READ_USER', 'BAN_USER')).rights.users.ban).toBe(true);
    expect(instanceAdminAccess(held('READ_USER', 'DELETE_USER')).rights.users.remove).toBe(true);
    expect(instanceAdminAccess(held('READ_USER', 'UPDATE_USER')).rights.users.update).toBe(true);
    // The roles dialog needs the roles list, the assigned users and the assignment itself.
    expect(instanceAdminAccess(held('READ_USER', 'UPDATE_USER')).rights.users.roles).toBe(false);
    expect(instanceAdminAccess(held('READ_USER', 'UPDATE_USER', 'READ_INSTANCE_SETTINGS')).rights.users.roles).toBe(true);
  });

  it('the invites page separates reading, creating and deleting', () => {
    expect(instanceAdminAccess(held('READ_INSTANCE_INVITE')).rights.invites).toEqual({
      read: true,
      create: false,
      remove: false,
    });
    expect(instanceAdminAccess(held('CREATE_INSTANCE_INVITE', 'DELETE_INSTANCE_INVITE')).rights.invites).toEqual({
      read: false,
      create: true,
      remove: true,
    });
  });

  it('the roles page separates editing from seeing members and assigning them', () => {
    expect(instanceAdminAccess(held('READ_INSTANCE_SETTINGS')).rights.roles).toEqual({
      read: true,
      write: false,
      readUsers: false,
      assign: false,
      actorId: null,
    });
    expect(instanceAdminAccess(held('READ_INSTANCE_SETTINGS', 'UPDATE_INSTANCE_SETTINGS', 'READ_USER', 'UPDATE_USER')).rights.roles).toEqual({
      read: true,
      write: true,
      readUsers: true,
      assign: true,
      actorId: null,
    });
  });

  it('carries who is acting into the owner-only and self rules', () => {
    const admin = instanceAdminAccess(held('READ_USER', 'UPDATE_USER', 'BAN_USER', 'DELETE_USER'), {
      id: 'u-me',
      isOwner: false,
    });
    expect(admin.rights.users.actorIsOwner).toBe(false);
    expect(admin.rights.users.actorId).toBe('u-me');
    expect(admin.rights.roles.actorId).toBe('u-me');

    const owner = instanceAdminAccess('all', { id: 'u-owner', isOwner: true });
    expect(owner.rights.users.actorIsOwner).toBe(true);
    expect(owner.rights.users.actorId).toBe('u-owner');
  });
});

describe('admin invites', () => {
  it('tells an active, expired, exhausted and disabled invite apart, and their usage', () => {
    expect(toAdminInvite(inviteDto(), NOW).state).toBe('active');
    expect(toAdminInvite(inviteDto({ validUntil: '2026-01-01T12:00:00.000Z' }), NOW).state).toBe('expired');
    expect(toAdminInvite(inviteDto({ maxUses: 2, uses: 2 }), NOW).state).toBe('exhausted');
    expect(toAdminInvite(inviteDto({ disabled: true }), NOW).state).toBe('disabled');
    expect(toAdminInvite(inviteDto(), NOW).usage).toBe('unused');
    expect(toAdminInvite(inviteDto({ uses: 1, maxUses: 5 }), NOW).usage).toBe('partial');
    expect(toAdminInvite(inviteDto({ uses: 5, maxUses: 5 }), NOW).usage).toBe('exhausted');
  });

  it('filters by status and usage together', () => {
    const active = toAdminInvite(inviteDto({ uses: 1, maxUses: 5 }), NOW);
    const unused = toAdminInvite(inviteDto(), NOW);
    expect(inviteMatches(active, { status: 'active', usage: 'partial' })).toBe(true);
    expect(inviteMatches(active, { status: 'expired', usage: 'all' })).toBe(false);
    expect(inviteMatches(unused, { status: 'all', usage: 'unused' })).toBe(true);
  });

  it('uses plain words for states and uses', () => {
    const invite: Pick<AdminInvite, 'uses' | 'maxUses'> = { uses: 3, maxUses: 10 };
    expect(usesLabel(invite)).toBe('3 of 10 uses');
    expect(usesLabel({ uses: 1, maxUses: null })).toBe('1 use');
    expect(statusLabel('exhausted')).toBe('Exhausted');
  });
});

const settings = (overrides: Partial<InstanceSettingsResponseDto> = {}): InstanceSettingsResponseDto => ({
  id: 'instance-1',
  name: 'Semaphore',
  description: null,
  registrationMode: 'INVITE_ONLY',
  defaultStorageQuotaBytes: 50 * 1024 ** 3,
  maxFileSizeBytes: 500 * 1024 ** 2,
  createdAt: AT,
  updatedAt: AT,
  vapidPublicKey: null,
  vapidSubject: null,
  passwordSignIn: true,
  deviceLinkSignIn: true,
  encryptedDms: false,
  ...overrides,
});

describe('admin settings', () => {
  it('starts the draft from the saved values and counts the changes', () => {
    const draft = draftFromSettings(settings());
    expect(draft).toEqual({
      name: 'Semaphore',
      description: '',
      registrationMode: 'INVITE_ONLY',
      defaultQuotaGb: 50,
      maxFileSizeMb: 500,
    });
    expect(settingsChanges(draft, settings())).toBe(0);
    expect(settingsChanges({ ...draft, name: 'Other' }, settings())).toBe(1);
    expect(settingsChanges({ ...draft, defaultQuotaGb: 25, maxFileSizeMb: 100 }, settings())).toBe(2);
  });

  it('names a quota below 1 GB and a largest upload outside 1 MB to 2047 MB', () => {
    const draft = { ...draftFromSettings(settings()), defaultQuotaGb: 0, maxFileSizeMb: 2048 };
    expect(draftFieldErrors(draft)).toEqual({
      defaultQuotaGb: 'At least 1 GB.',
      maxFileSizeMb: 'Between 1 MB and 2047 MB.',
    });
    expect(draftFieldErrors({ ...draft, name: ' ', defaultQuotaGb: 5, maxFileSizeMb: 5 })).toEqual({ name: 'Give the instance a name.' });
    expect(draftFieldErrors({ ...draft, name: 'x', defaultQuotaGb: 5, maxFileSizeMb: 2047 })).toEqual({});
  });
});

describe('the instance permission catalog', () => {
  it('shows every permission with a human label and a description, never the constant', () => {
    expect(INSTANCE_ADMIN_ACTIONS.length).toBeGreaterThan(0);
    for (const entry of INSTANCE_ADMIN_ACTIONS) {
      expect(entry.label).not.toBe(entry.action);
      expect(entry.label.length).toBeGreaterThan(3);
      expect(entry.description.endsWith('.')).toBe(true);
    }
  });

  it('keeps the default role apart and counts permissions in words', () => {
    expect(isDefaultInstanceRole({ name: 'Instance Admin' })).toBe(true);
    expect(isDefaultInstanceRole({ name: 'Moderator' })).toBe(false);
    expect(permissionCount(1)).toBe('1 permission');
    expect(permissionCount(4)).toBe('4 permissions');
  });
});

describe('storage kind labels', () => {
  it.each([
    ['USER_AVATAR', 'Profile pictures'],
    ['USER_BANNER', 'Profile banners'],
    ['COMMUNITY_AVATAR', 'Community icons'],
    ['COMMUNITY_BANNER', 'Community banners'],
    ['MESSAGE_ATTACHMENT', 'Message attachments'],
    ['CUSTOM_EMOJI', 'Custom emoji'],
    ['REPLAY_CLIP', 'Replay clips'],
    ['SOUNDBOARD_SOUND', 'Soundboard sounds'],
  ])('labels %s as "%s", matching the native dashboard', (kind, label) => {
    expect(storageKindLabel(kind)).toBe(label);
  });

  it('reads an unknown kind as capitalized words rather than its wire name', () => {
    expect(storageKindLabel('SOME_NEW_KIND')).toBe('Some new kind');
  });
});
