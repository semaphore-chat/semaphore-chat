/** The rules on top of the shared ones (data/channelAccessDraft.ts). */
import { describe, expect, it } from 'vitest';
import { controlLock, hidesFromActor, rolesAboveToAllow, setRowState, type LockContext } from '../../data/channelAccessDraft';

const VIEW = 'READ_CHANNEL';
const allow = (roleId: string) => ({ targetType: 'ROLE' as const, roleId, allow: [VIEW], deny: [] as string[] });
const higher = { id: 'r-admin', name: 'Admin', position: 10, actions: [VIEW] };
const mine = { id: 'r-mine', name: 'Mine', position: 50, actions: [VIEW] };
const top = { id: 'r-top', name: 'Top', position: 1, actions: [] };

const context = (over: Partial<LockContext> = {}): LockContext => ({
  actor: { bestPosition: 50, held: new Set([VIEW]) },
  roles: [top, higher, mine],
  storedRows: [allow('r-admin')],
  canView: true,
  isPrivate: true,
  ...over,
});

describe('controlLock', () => {
  it('an allow that is all a higher role has cannot be taken away', () => {
    expect(controlLock(context(), higher, VIEW)).toEqual({
      disabled: true,
      blocked: [],
      reason: 'Only someone above this role can take this away.',
    });
  });

  it('can be taken away when the role keeps it anyway, or by the top role or the owner', () => {
    const open = { disabled: false, blocked: ['deny'], reason: "You can't deny this to a role at or above yours." };
    expect(controlLock(context({ isPrivate: false }), higher, VIEW)).toEqual(open);
    expect(controlLock(context({ roles: [higher, mine], actor: { bestPosition: 10, held: new Set([VIEW]) } }), higher, VIEW).disabled).toBe(false);
    expect(controlLock(context({ actor: { bestPosition: null, held: 'all' } }), higher, VIEW)).toEqual({ disabled: false, blocked: [] });
  });

  it('an allow the role does not need is not locked on a private channel', () => {
    const sends = { ...higher, actions: [VIEW, 'CREATE_MESSAGE'] };
    const storedRows = [{ targetType: 'ROLE' as const, roleId: 'r-admin', allow: ['CREATE_MESSAGE'], deny: [] }];
    const actor = { bestPosition: 50, held: new Set([VIEW, 'CREATE_MESSAGE']) };
    expect(controlLock(context({ storedRows, actor, roles: [top, sends, mine] }), sends, 'CREATE_MESSAGE').disabled).toBe(false);
    // Still locked where the allow is all the role has
    expect(controlLock(context({ storedRows, actor }), higher, 'CREATE_MESSAGE').disabled).toBe(true);
  });

  it('View cannot be changed by someone who cannot see the channel', () => {
    expect(controlLock(context({ canView: false }), mine, VIEW).reason).toBe(
      'Only people who can see this channel can change who sees it.',
    );
  });
});

describe('rolesAboveToAllow', () => {
  const SEND = 'CREATE_MESSAGE';
  const admin = { id: 'r-admin', name: 'Admin', position: 10, actions: [VIEW, SEND] };
  const mod = { id: 'r-mod', name: 'Mod', position: 20, actions: [VIEW, SEND] };
  const crew = { id: 'r-crew', name: 'Crew', position: 50, actions: [VIEW, SEND] };
  const given = (storedRows: LockContext['storedRows'], over: Partial<LockContext> = {}) =>
    context({ actor: { bestPosition: 20, held: new Set([VIEW, SEND]) }, roles: [admin, mod, crew], storedRows, isPrivate: false, ...over });
  const offered = (of: LockContext, action = SEND) =>
    rolesAboveToAllow(of, setRowState(of.storedRows, crew, action, 'deny'), crew, action).map((r) => r.name);

  it('offers the allows when the lower role has the action now', () => {
    expect(offered(given([]))).toEqual(['Admin', 'Mod']);
    // On a private channel the other actions still go by the roles
    expect(offered(given([], { isPrivate: true }))).toEqual(['Admin', 'Mod']);
  });

  it('offers nothing when the lower role does not have it: an allow would give something new', () => {
    const readOnly = { targetType: 'EVERYONE' as const, roleId: null, allow: [], deny: [SEND] };
    expect(offered(given([readOnly]))).toEqual([]);
    const mute = { ...crew, actions: [VIEW] };
    const without = given([], { roles: [admin, mod, mute] });
    expect(rolesAboveToAllow(without, setRowState([], mute, SEND, 'deny'), mute, SEND)).toEqual([]);
  });

  it('View: only where the lower role sees the channel', () => {
    expect(offered(given([]), VIEW)).toEqual(['Admin', 'Mod']);
    expect(offered(given([], { isPrivate: true }), VIEW)).toEqual([]);
    expect(offered(given([allow('r-crew')], { isPrivate: true }), VIEW)).toEqual(['Admin', 'Mod']);
  });
});

describe('hidesFromActor', () => {
  const input = { rows: [], isPrivate: true, actorRoleIds: ['r-mine'], onList: false, owner: false };
  it.each([
    ['private, no allow, not listed', input, true],
    ['listed', { ...input, onList: true }, false],
    ['allowed by a role', { ...input, rows: [allow('r-mine')] }, false],
    ['the instance owner', { ...input, owner: true }, false],
    ['public', { ...input, isPrivate: false }, false],
    ['public with a deny on a role of mine', { ...input, isPrivate: false, rows: [{ ...allow('r-mine'), allow: [], deny: [VIEW] }] }, true],
  ])('%s', (_name, given, expected) => {
    expect(hidesFromActor(given)).toBe(expected);
  });
});
