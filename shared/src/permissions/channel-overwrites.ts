/**
 * Operations on a channel's override rows, shared by the presets and the
 * advanced editor (`channel-editor.ts`, which holds the editor's own rules).
 */
import type { PresetOverwrite } from './channel-presets';

export type OverrideState = 'allow' | 'inherit' | 'deny';

export const VIEW = 'READ_CHANNEL';

export type OverwriteTargetRef = { targetType: 'EVERYONE' } | { targetType: 'ROLE'; roleId: string };

interface TargetRow {
  targetType: string;
  roleId?: string | null;
}

export const isTarget = (row: TargetRow, target: TargetRow) =>
  row.targetType === target.targetType &&
  (target.targetType === 'EVERYONE' || row.roleId === target.roleId);

export function stateOf(
  rows: readonly PresetOverwrite[],
  target: OverwriteTargetRef,
  action: string,
): OverrideState {
  const row = rows.find((r) => isTarget(r, target));
  if (row?.allow.includes(action)) return 'allow';
  if (row?.deny.includes(action)) return 'deny';
  return 'inherit';
}

/**
 * New rows with one action of one target set. Other actions, including ones
 * the editor does not offer, stay; a row left empty is dropped.
 */
export function withState(
  rows: readonly PresetOverwrite[],
  target: OverwriteTargetRef,
  action: string,
  state: OverrideState,
): PresetOverwrite[] {
  const index = rows.findIndex((r) => isTarget(r, target));
  const old = rows[index];
  const next: PresetOverwrite = {
    targetType: target.targetType,
    roleId: target.targetType === 'ROLE' ? target.roleId : null,
    allow: (old?.allow ?? []).filter((a) => a !== action),
    deny: (old?.deny ?? []).filter((a) => a !== action),
  };
  if (state !== 'inherit') next[state].push(action);
  const result = [...rows];
  const empty = next.allow.length === 0 && next.deny.length === 0;
  if (index === -1) {
    if (!empty) result.push(next);
  } else if (empty) {
    result.splice(index, 1);
  } else {
    result[index] = next;
  }
  return result;
}

/** Separates the View entries from the rest; rows left empty are dropped. */
export function splitView<T extends { allow: readonly string[]; deny: readonly string[] }>(
  rows: readonly T[],
): { rows: T[]; view: T[] } {
  const keep = (row: T, wanted: (action: string) => boolean): T =>
    ({ ...row, allow: row.allow.filter(wanted), deny: row.deny.filter(wanted) }) as T;
  const notEmpty = (row: T) => row.allow.length > 0 || row.deny.length > 0;
  return {
    rows: rows.map((r) => keep(r, (a) => a !== VIEW)).filter(notEmpty),
    view: rows.map((r) => keep(r, (a) => a === VIEW)).filter(notEmpty),
  };
}

/** `rows` with its View entries replaced by those of `view`. */
export function mergeView(
  rows: readonly PresetOverwrite[],
  view: readonly PresetOverwrite[],
): PresetOverwrite[] {
  let result = splitView(rows).rows;
  for (const row of splitView(view).view) {
    const target = row as OverwriteTargetRef;
    result = withState(result, target, VIEW, stateOf(view, target, VIEW));
  }
  return result;
}
