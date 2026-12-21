/**
 * The channel admin's pure parts (#848 C4, U3a part 2): rights from the community's actions (the server's gates), the
 * protected general channel, name and webhook-name validation, the save's PATCH body, the presets over the shared
 * builder (changed, pickable roles, missing actions, default posters, the Custom summary), and the member search.
 */
import { describe, expect, it } from 'vitest';
import { detectPreset } from '@semaphore-chat/shared';
import {
  buildDraft,
  canDeleteChannel,
  canTurnOffAttach,
  chooseCard,
  channelAdminRights,
  channelNameError,
  channelPath,
  channelSaveMessage,
  channelUpdateBody,
  defaultPosters,
  personMatches,
  presetChanged,
  presetDraftFrom,
  presetMissing,
  selectableRole,
  summarizeOverwrites,
  webhookNameError,
} from '../../data/channelAdmin';
import { communitySettingsAccess } from '../../data/communitySettings';

const held = (...actions: string[]) => new Set(actions);
const NONE = held();
const httpError = (status: number) => Object.assign(new Error('http'), { status, response: { status } });

const ROLES = [
  { id: 'r-admin', name: 'Admin', position: 1, actions: ['MANAGE_CHANNEL_PERMISSIONS', 'CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'] },
  { id: 'r-mod', name: 'Moderator', position: 5, actions: ['MANAGE_CHANNEL_PERMISSIONS', 'CREATE_MESSAGE'] },
  { id: 'r-host', name: 'Host', position: 10, actions: ['CREATE_MESSAGE'] },
  { id: 'r-member', name: 'Member', position: 100, actions: ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'] },
];

describe('channelAdminRights', () => {
  it('follows each server gate, one action each', () => {
    expect(channelAdminRights(NONE)).toEqual({ create: false, update: false, remove: false, addMember: false, removeMember: false, webhooks: false });
    expect(channelAdminRights(held('CREATE_CHANNEL'))).toMatchObject({ create: true, update: false, remove: false });
    expect(channelAdminRights(held('UPDATE_CHANNEL')).update).toBe(true);
    expect(channelAdminRights(held('DELETE_CHANNEL')).remove).toBe(true);
    expect(channelAdminRights(held('CREATE_MEMBER')).addMember).toBe(true);
    expect(channelAdminRights(held('DELETE_MEMBER')).removeMember).toBe(true);
    expect(channelAdminRights(held('MANAGE_WEBHOOKS')).webhooks).toBe(true);
  });

  it('the instance OWNER may do everything', () => {
    expect(Object.values(channelAdminRights('all')).every(Boolean)).toBe(true);
  });

  it('is part of the community settings access', () => {
    expect(communitySettingsAccess(held('CREATE_CHANNEL', 'DELETE_CHANNEL'), NONE).channels).toMatchObject({ create: true, remove: true, update: false });
  });
});

describe('canDeleteChannel', () => {
  it('needs DELETE_CHANNEL, and keeps the default general channel', () => {
    expect(canDeleteChannel({ name: 'clips' }, { remove: true })).toBe(true);
    expect(canDeleteChannel({ name: 'clips' }, { remove: false })).toBe(false);
    expect(canDeleteChannel({ name: 'general' }, { remove: true })).toBe(false);
    expect(canDeleteChannel({ name: 'General' }, { remove: true })).toBe(true);
  });
});

describe('channel names', () => {
  it('is required, trimmed, and at most 100 characters; anything else is kept as typed', () => {
    expect(channelNameError('')).toMatch(/Enter a name/);
    expect(channelNameError('   ')).toMatch(/Enter a name/);
    expect(channelNameError('Game Night 🎲')).toBeNull();
    expect(channelNameError(`  ${'a'.repeat(100)}  `)).toBeNull();
    expect(channelNameError('a'.repeat(101))).toMatch(/at most 100/);
  });

  it('says a taken name for the server’s 409, and words for the rest', () => {
    expect(channelSaveMessage(httpError(409), 'create')).toMatch(/already exists/);
    expect(channelSaveMessage(httpError(403), 'create')).toMatch(/can't create/);
    expect(channelSaveMessage({ status: 403 }, 'save')).toMatch(/can't change/);
    expect(channelSaveMessage(new Error('offline'), 'create')).toBe("Couldn't create the channel. Try again.");
    expect(channelSaveMessage(new Error('offline'), 'save')).toBe("Couldn't save the channel. Try again.");
  });

  it('a refused save shows the server’s own message', () => {
    const refused = { status: 403, data: { message: 'Only moderators can make this channel private.' } };
    expect(channelSaveMessage(refused, 'save')).toBe('Only moderators can make this channel private.');
  });

  it('a channel’s route', () => {
    expect(channelPath('c-1', 'ch-1')).toBe('/community/c-1/channel/ch-1');
  });
});

describe('channelUpdateBody', () => {
  const base = { name: 'clips', isPrivate: false };
  it('sends only what changed from the base the editor opened with', () => {
    expect(channelUpdateBody({ name: 'clips', isPrivate: false }, base)).toBeNull();
    expect(channelUpdateBody({ name: '  clips  ', isPrivate: false }, base)).toBeNull();
    expect(channelUpdateBody({ name: ' Clips ', isPrivate: false }, base)).toEqual({ name: 'Clips' });
    expect(channelUpdateBody({ name: 'clips', isPrivate: true }, base)).toEqual({ isPrivate: true });
    expect(channelUpdateBody({ name: 'best-clips', isPrivate: true }, base)).toEqual({ name: 'best-clips', isPrivate: true });
  });
});

describe('presets', () => {
  const owner = { bestPosition: null, held: 'all' as const };
  const mod = { bestPosition: 5, held: held('CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION', 'MANAGE_CHANNEL_PERMISSIONS') };

  it('a draft starts from the stored preset and is changed only when it writes something different', () => {
    const stored = detectPreset([]);
    const draft = presetDraftFrom(stored);
    expect(draft).toEqual({ card: 'NORMAL', postRoleIds: [], membersCanAttach: true });
    expect(presetChanged(draft, stored)).toBe(false);
    expect(presetChanged({ ...draft, membersCanAttach: false }, stored)).toBe(true);
    expect(presetChanged({ ...draft, card: 'READ_ONLY' }, stored)).toBe(true);
    expect(presetChanged({ ...draft, card: 'CUSTOM' }, stored)).toBe(false);
    expect(presetChanged({ ...draft, card: 'MODS_ONLY' }, stored)).toBe(false);
  });

  it('the attach switch belongs to Normal: a read-only kind does not carry "off" over to it', () => {
    const readOnly = presetDraftFrom({ preset: 'READ_ONLY', postRoleIds: ['a'], membersCanAttach: false });
    expect(readOnly.membersCanAttach).toBe(true);
    expect(chooseCard({ ...readOnly, membersCanAttach: false }, 'NORMAL', ['a']).membersCanAttach).toBe(true);
    // Normal's own "off" stays
    const off = presetDraftFrom({ preset: 'NORMAL', postRoleIds: [], membersCanAttach: false });
    expect(off.membersCanAttach).toBe(false);
    expect(chooseCard(off, 'NORMAL', []).membersCanAttach).toBe(false);
  });

  it('a read-only draft changes with its posters, in any order', () => {
    const stored = { preset: 'READ_ONLY' as const, postRoleIds: ['a', 'b'], membersCanAttach: false };
    expect(presetChanged({ card: 'READ_ONLY', postRoleIds: ['b', 'a'], membersCanAttach: false }, stored)).toBe(false);
    expect(presetChanged({ card: 'READ_ONLY', postRoleIds: ['a'], membersCanAttach: false }, stored)).toBe(true);
    expect(presetChanged({ card: 'ANNOUNCEMENT', postRoleIds: ['a', 'b'], membersCanAttach: false }, stored)).toBe(true);
  });

  it('roles strictly below the user are pickable; every role for the OWNER', () => {
    expect(selectableRole({ position: 5 }, mod)).toBe(false);
    expect(selectableRole({ position: 1 }, mod)).toBe(false);
    expect(selectableRole({ position: 10 }, mod)).toBe(true);
    expect(selectableRole({ position: 1 }, owner)).toBe(true);
  });

  it('a preset that denies an action the user lacks is unavailable, with which', () => {
    expect(presetMissing('READ_ONLY', mod)).toEqual([]);
    expect(presetMissing('READ_ONLY', { held: held('CREATE_MESSAGE') })).toEqual(['ATTACH_FILES', 'CREATE_REACTION']);
    expect(presetMissing('ANNOUNCEMENT', owner)).toEqual([]);
    expect(presetMissing('NORMAL', { held: NONE })).toEqual([]);
  });

  it('Members can attach files turns off only for someone who holds ATTACH_FILES', () => {
    expect(canTurnOffAttach(mod)).toBe(true);
    expect(canTurnOffAttach(owner)).toBe(true);
    expect(canTurnOffAttach({ held: held('CREATE_MESSAGE') })).toBe(false);
  });

  it('default posters: the roles below the user that manage permissions', () => {
    expect(defaultPosters(ROLES, mod)).toEqual([]);
    expect(defaultPosters(ROLES, owner)).toEqual(['r-admin', 'r-mod']);
    expect(defaultPosters(ROLES, { bestPosition: 1 })).toEqual(['r-mod']);
  });

  it('builds the shared overwrites: posters allowed, roles at or above the user kept automatically', () => {
    const built = buildDraft({ card: 'READ_ONLY', postRoleIds: ['r-host'], membersCanAttach: true }, ROLES, mod);
    expect(built?.overwrites[0]).toEqual({ targetType: 'EVERYONE', roleId: null, allow: [], deny: ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'] });
    expect(built?.overwrites.map((o) => o.roleId)).toEqual([null, 'r-admin', 'r-mod', 'r-host']);
    expect(built?.autoAllowedRoleIds).toEqual(['r-admin', 'r-mod']);
    expect(buildDraft({ card: 'NORMAL', postRoleIds: [], membersCanAttach: true }, ROLES, mod)?.overwrites).toEqual([]);
    expect(buildDraft({ card: 'CUSTOM', postRoleIds: [], membersCanAttach: true }, ROLES, mod)).toBeNull();
    // What it writes is what detectPreset reads back.
    const detected = detectPreset(built?.overwrites ?? []);
    expect(detected.preset).toBe('READ_ONLY');
    expect(detected.postRoleIds).toContain('r-host');
  });

  it('summarises a custom set in plain words', () => {
    expect(
      summarizeOverwrites(
        [
          { targetType: 'EVERYONE', roleId: null, allow: [], deny: ['SPEAK'] },
          { targetType: 'ROLE', roleId: 'r-host', allow: ['SPEAK', 'VIDEO'], deny: [] },
          { targetType: 'ROLE', roleId: 'gone', allow: [], deny: ['VIDEO'] },
        ],
        ROLES,
      ),
    ).toEqual(["@everyone: can't speak in voice", 'Host: can speak in voice, use video', "Deleted role: can't use video"]);
  });
});

describe('personMatches', () => {
  const person = { name: 'Zoë Ångström', username: 'zoe_a' };
  it('matches the name or username, ignoring case and accents; an empty search matches everyone', () => {
    expect(personMatches(person, '')).toBe(true);
    expect(personMatches(person, 'zoe')).toBe(true);
    expect(personMatches(person, 'ANGSTROM')).toBe(true);
    expect(personMatches(person, 'zoe_a')).toBe(true);
    expect(personMatches(person, 'samira')).toBe(false);
  });
});

describe('webhookNameError', () => {
  it('is required and at most 80 characters', () => {
    expect(webhookNameError(' ')).toMatch(/Enter a name/);
    expect(webhookNameError('CI bot')).toBeNull();
    expect(webhookNameError('a'.repeat(81))).toMatch(/at most 80/);
  });
});
