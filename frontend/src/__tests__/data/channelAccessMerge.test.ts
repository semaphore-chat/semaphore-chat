/** A draft moved onto what someone else saved meanwhile (`rebaseDraft`): neither change is lost. */
import { describe, expect, it } from 'vitest';
import type { PresetOverwrite, PresetRole } from '@semaphore-chat/shared';
import {
  accessChanged,
  accessDraftFrom,
  accessDraftFromRows,
  draftSet,
  rebaseDraft,
  setRowState,
  type AccessDraft,
} from '../../data/channelAccessDraft';
import { chooseCard, detectEditorPreset, type PresetActor } from '../../data/channelAdmin';

const SEND = 'CREATE_MESSAGE';
const ATTACH = 'ATTACH_FILES';
const REACT = 'CREATE_REACTION';
const PIN = 'PIN_MESSAGE';
const VIEW = 'READ_CHANNEL';
const POSTING = [SEND, ATTACH, REACT];
const owner: PresetActor = { bestPosition: null, held: 'all' };
const role = (id: string, position = 50): PresetRole => ({ id, name: id, position, actions: [...POSTING, VIEW] });
const crew = role('crew');
const mods = role('mods', 40);
const ROLES = [mods, crew];

const everyone = (deny: string[], allow: string[] = []): PresetOverwrite => ({ targetType: 'EVERYONE', roleId: null, allow, deny });
const of = (roleId: string, allow: string[], deny: string[] = []): PresetOverwrite => ({ targetType: 'ROLE', roleId, allow, deny });

const base = (rows: PresetOverwrite[], roles: PresetRole[] = ROLES) => ({
  stored: detectEditorPreset(rows, roles, owner),
  rows,
  roles,
});
type Base = ReturnType<typeof base>;

/** The rows a save of the rebased draft would write, and whether there is anything to save. */
function rebase(draft: AccessDraft, from: Base, to: Base) {
  const next = rebaseDraft(draft, from, to, owner);
  return {
    next,
    rows: draftSet(next, to.stored, to.rows, to.roles, owner).rows,
    dirty: accessChanged(next, to.stored, to.rows, to.roles, owner),
  };
}
const edited = (rows: PresetOverwrite[]) => accessDraftFromRows(rows, ROLES, owner);

describe('rebaseDraft', () => {
  it('keeps both changes to different actions of one role', () => {
    const from = base([]);
    const to = base([of('crew', [], [ATTACH])]);
    expect(rebase(edited([of('crew', [], [SEND])]), from, to).rows).toEqual([of('crew', [], [ATTACH, SEND])]);
  });

  it('takes the draft where it differs from the old base, inherit counting as a value', () => {
    const from = base([everyone([SEND, ATTACH]), of('crew', [PIN])]);
    // The user lifts Send and allows crew to React; they unpin crew meanwhile and flip Send to an allow
    const mine = edited([everyone([ATTACH]), of('crew', [PIN, REACT])]);
    const to = base([everyone([ATTACH], [SEND])]);
    expect(rebase(mine, from, to).rows).toEqual([everyone([ATTACH]), of('crew', [REACT])]);
  });

  it('does not write back entries the user never touched', () => {
    const from = base([everyone([SEND]), of('crew', [SEND])]);
    const mine = edited([everyone([SEND]), of('crew', [SEND]), of('mods', [PIN])]);
    expect(rebase(mine, from, base([])).rows).toEqual([of('mods', [PIN])]);
  });

  it('drops the row of a deleted role and keeps the row of a new one', () => {
    const fresh = role('fresh', 60);
    const from = base([of('mods', [PIN])]);
    const mine = edited([of('mods', [PIN, SEND]), of('crew', [PIN])]);
    const to = base([of('fresh', [], [SEND])], [crew, fresh]);
    expect(rebase(mine, from, to).rows).toEqual([of('fresh', [], [SEND]), of('crew', [PIN])]);
  });

  it('keeps a stored row of a role the list does not have yet', () => {
    const to = base([of('unknown', [], [SEND])]);
    const { next } = rebase(edited([of('crew', [PIN])]), base([]), to);
    expect(next.rows).toEqual([of('unknown', [], [SEND]), of('crew', [PIN])]);
  });

  it('detects the preset again from the merged rows', () => {
    const from = base([]);
    const mine = edited([everyone([SEND])]);
    const to = base([everyone([ATTACH, REACT])]);
    expect(rebase(mine, from, to).next.card).toBe('READ_ONLY');
  });

  it('applies only what a picked preset changed from the old base', () => {
    const from = base([everyone([SEND])]);
    const stored = accessDraftFrom(from.stored, from.rows);
    const mine: AccessDraft = { view: stored.view, ...chooseCard(stored, 'ANNOUNCEMENT', []) };
    // Announcement added Attach and left Send; they lifted Send and denied crew Pin meanwhile
    const to = base([of('crew', [], [PIN])]);
    expect(rebase(mine, from, to).rows).toEqual([of('crew', [], [PIN]), everyone([ATTACH])]);
  });

  it('merges who can see it with the rest', () => {
    const from = base([]);
    const mine: AccessDraft = { ...accessDraftFrom(from.stored, from.rows), view: setRowState([], crew, VIEW, 'allow') };
    const to = base([of('mods', [VIEW])]);
    expect(rebase(mine, from, to).rows).toEqual([of('mods', [VIEW]), of('crew', [VIEW])]);
  });

  it('is clean when nothing the user changed is left', () => {
    const to = base([everyone([SEND]), of('mods', [PIN])]);
    const same = rebase(edited([everyone([SEND])]), base([]), to);
    expect(same.dirty).toBe(false);
    expect(same.next.rows).toBeUndefined();
    const untouched = rebase(accessDraftFrom(base([]).stored, []), base([]), to);
    expect(untouched.dirty).toBe(false);
    expect(untouched.rows).toEqual(to.rows);
  });
});
