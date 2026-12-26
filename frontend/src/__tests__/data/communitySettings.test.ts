/**
 * The community settings' pure parts (#848 C4, U3a): who may open which section (by the server's
 * gates), the menu's "any section" rule, name and description validation, the draft's change count, and the invites'
 * states and delete rule.
 */
import { describe, expect, it } from 'vitest';
import {
  communityDescriptionError,
  communityNameError,
  communitySettingsAccess,
  draftChanges,
  draftFrom,
  hasCommunitySettings,
  type CommunityDetails,
} from '../../data/communitySettings';
import { canDeleteInvite, inviteUrl, toCommunityInvite } from '../../data/communityInvites';
import type { InviteResponseDto } from '../../api-client/types.gen';

const NONE = new Set<string>();
const held = (...actions: string[]) => new Set(actions);

/** The default Member role's actions (backend default-roles.config). */
const MEMBER = held(
  'READ_COMMUNITY',
  'READ_CHANNEL',
  'READ_MEMBER',
  'READ_MESSAGE',
  'CREATE_MESSAGE',
  'ATTACH_FILES',
  'JOIN_CHANNEL',
  'SPEAK',
  'VIDEO',
  'SCREEN_SHARE',
  'CREATE_REACTION',
  'DELETE_REACTION',
  'READ_ALIAS_GROUP',
  'READ_ALIAS_GROUP_MEMBER',
  'CAPTURE_REPLAY',
  'READ_SOUNDBOARD_SOUND',
);

describe('communitySettingsAccess', () => {
  it('the instance owner may open everything and delete the community', () => {
    const access = communitySettingsAccess('all', 'all');
    expect(Object.values(access.sections).every(Boolean)).toBe(true);
    expect(access.deleteCommunity).toBe(true);
    expect(access.deleteAnyInvite).toBe(true);
  });

  it('a plain member manages nothing: no section, no settings in the menu', () => {
    const access = communitySettingsAccess(MEMBER, NONE);
    expect(Object.values(access.sections).some(Boolean)).toBe(false);
    expect(access.deleteCommunity).toBe(false);
    expect(hasCommunitySettings(access)).toBe(false);
  });

  it('each section follows its own gate, as the classic page', () => {
    const only = (...actions: string[]) =>
      Object.entries(communitySettingsAccess(held(...actions), NONE).sections)
        .filter(([, open]) => open)
        .map(([id]) => id);
    expect(only('UPDATE_COMMUNITY')).toEqual(['overview']);
    expect(only('CREATE_CHANNEL')).toEqual(['channels', 'private-channels']);
    expect(only('UPDATE_CHANNEL')).toEqual([]);
    expect(only('CREATE_INVITE')).toEqual(['invites']);
    expect(only('UPDATE_ROLE')).toEqual(['roles']);
    expect(only('MANAGE_EMOJIS')).toEqual(['custom-emoji']);
    expect(only('CREATE_SOUNDBOARD_SOUND')).toEqual(['soundboard']);
    expect(only('UPDATE_ALIAS_GROUP')).toEqual(['mention-groups']);
    expect(only('UPDATE_ALIAS_GROUP_MEMBER')).toEqual(['mention-groups']);
    expect(only('KICK_USER')).toEqual(['members']);
    expect(only('CREATE_MEMBER')).toEqual(['members']);
    expect(only('TIMEOUT_USER').sort()).toEqual(['members', 'moderation']);
    expect(only('VIEW_BAN_LIST')).toEqual(['moderation']);
  });

  it('setting the custom link needs both UPDATE_COMMUNITY and CREATE_INVITE', () => {
    const may = (...actions: string[]) => communitySettingsAccess(held(...actions), NONE).editCustomLink;
    expect(may('UPDATE_COMMUNITY', 'CREATE_INVITE')).toBe(true);
    expect(may('UPDATE_COMMUNITY')).toBe(false);
    expect(may('CREATE_INVITE')).toBe(false);
    expect(communitySettingsAccess('all', NONE).editCustomLink).toBe(true);
  });

  it('instance invite authority does not open Invites: the server needs the community’s CREATE_INVITE', () => {
    const access = communitySettingsAccess(NONE, held('CREATE_INSTANCE_INVITE', 'DELETE_INSTANCE_INVITE'));
    expect(access.sections.invites).toBe(false);
    expect(hasCommunitySettings(access)).toBe(false);
    expect(access.deleteInvite).toBe(false);
    expect(access.deleteAnyInvite).toBe(true);
    expect(communitySettingsAccess(held('DELETE_INVITE'), NONE).deleteInvite).toBe(true);
    expect(communitySettingsAccess(held('DELETE_INVITE'), NONE).deleteAnyInvite).toBe(false);
  });

  it('DELETE_COMMUNITY alone still offers the settings (its Delete community)', () => {
    const access = communitySettingsAccess(held('DELETE_COMMUNITY'), NONE);
    expect(access.deleteCommunity).toBe(true);
    expect(hasCommunitySettings(access)).toBe(true);
  });
});

describe('validation', () => {
  it('a name is required, two to a hundred characters, trimmed', () => {
    expect(communityNameError('')).toBe('Enter a name for the community.');
    expect(communityNameError('   ')).toBe('Enter a name for the community.');
    expect(communityNameError(' a ')).toBe('Use at least 2 characters.');
    expect(communityNameError('ab')).toBeNull();
    expect(communityNameError('x'.repeat(100))).toBeNull();
    expect(communityNameError('x'.repeat(101))).toBe('Use at most 100 characters.');
  });

  it('a description is at most 500 characters', () => {
    expect(communityDescriptionError('')).toBeNull();
    expect(communityDescriptionError('x'.repeat(500))).toBeNull();
    expect(communityDescriptionError('x'.repeat(501))).toBe('Use at most 500 characters.');
  });
});

describe('draftChanges', () => {
  const saved: CommunityDetails = { id: 'c-1', name: 'Couch Co-op', description: '', avatarFileId: 'f-1', bannerFileId: null };
  const file = new File(['x'], 'a.png', { type: 'image/png' });

  it('counts each field that differs', () => {
    const draft = draftFrom(saved);
    expect(draftChanges(draft, saved)).toBe(0);
    expect(draftChanges({ ...draft, name: 'Couch' }, saved)).toBe(1);
    expect(draftChanges({ ...draft, name: 'Couch', description: 'hi' }, saved)).toBe(2);
    expect(draftChanges({ ...draft, avatar: { kind: 'replace', file } }, saved)).toBe(1);
    expect(draftChanges({ ...draft, avatar: { kind: 'remove' } }, saved)).toBe(1);
  });

  it('removing a banner there is none is no change', () => {
    expect(draftChanges({ ...draftFrom(saved), banner: { kind: 'remove' } }, saved)).toBe(0);
  });
});

const invite = (overrides: Partial<InviteResponseDto> = {}): InviteResponseDto => ({
  id: 'i-1',
  code: 'abc123',
  createdById: 'u-1',
  maxUses: null,
  uses: 0,
  validUntil: null,
  createdAt: '2026-01-01T00:00:00.000Z',
  disabled: false,
  createdBy: { id: 'u-1', username: 'samira', displayName: 'Samira' },
  defaultCommunities: [],
  usages: [],
  ...overrides,
});

describe('community invites', () => {
  const now = Date.parse('2026-06-01T00:00:00.000Z');

  it('reads the state: active, expired, used up, turned off', () => {
    expect(toCommunityInvite(invite(), now).state).toBe('active');
    expect(toCommunityInvite(invite({ validUntil: '2026-05-31T23:59:00.000Z' }), now).state).toBe('expired');
    expect(toCommunityInvite(invite({ validUntil: '2026-06-02T00:00:00.000Z' }), now).state).toBe('active');
    expect(toCommunityInvite(invite({ maxUses: 5, uses: 5 }), now).state).toBe('usedUp');
    expect(toCommunityInvite(invite({ maxUses: 5, uses: 4 }), now).state).toBe('active');
    expect(toCommunityInvite(invite({ disabled: true, maxUses: 1, uses: 1 }), now).state).toBe('disabled');
  });

  it("names the creator by display name, else username, else nobody (a deleted account)", () => {
    expect(toCommunityInvite(invite(), now).creatorName).toBe('Samira');
    expect(toCommunityInvite(invite({ createdBy: { id: 'u-1', username: 'samira', displayName: null } }), now).creatorName).toBe('samira');
    expect(toCommunityInvite(invite({ createdBy: null, createdById: null }), now).creatorName).toBeNull();
  });

  it('carries every community the invite names', () => {
    expect(
      toCommunityInvite(
        invite({
          defaultCommunities: [
            { id: 'd-1', communityId: 'c-1' },
            { id: 'd-2', communityId: 'c-2' },
          ],
        }),
        now,
      ).communityIds,
    ).toEqual(['c-1', 'c-2']);
  });

  it('its creator may delete it; so may instance authority; community authority only when it names this community alone', () => {
    const onlyHere = { creatorId: 'u-1', communityIds: ['c-1'] };
    const alsoElsewhere = { creatorId: 'u-1', communityIds: ['c-1', 'c-2'] };
    const here = { community: true, instance: false };
    const anywhere = { community: false, instance: true };
    const none = { community: false, instance: false };
    expect(canDeleteInvite(onlyHere, 'u-1', 'c-1', none)).toBe(true);
    expect(canDeleteInvite(onlyHere, 'u-2', 'c-1', here)).toBe(true);
    expect(canDeleteInvite(alsoElsewhere, 'u-2', 'c-1', here)).toBe(false);
    expect(canDeleteInvite(alsoElsewhere, 'u-2', 'c-1', anywhere)).toBe(true);
    expect(canDeleteInvite(onlyHere, 'u-2', 'c-2', here)).toBe(false);
    expect(canDeleteInvite({ creatorId: null, communityIds: [] }, null, 'c-1', here)).toBe(false);
  });

  it('links to the join screen', () => {
    expect(inviteUrl('abc123')).toMatch(/\/#\/join\/abc123$/);
  });
});
