import { ConflictException } from '@nestjs/common';
import { RbacActions } from '@prisma/client';

/** How often a merged role edit starts over because the role changed. */
const MAX_RETRIES = 3;

/** The role's actions moved between the read and the write. */
export class RoleChangedException extends ConflictException {
  constructor() {
    super('The role changed, reload and try again');
  }
}

/**
 * Three-way merge of a role's actions: apply what the editor switched on and
 * off (`base` is what they opened with, `next` what they saved) to what is
 * stored now.
 */
export function mergeActions(
  current: RbacActions[],
  base: RbacActions[],
  next: RbacActions[],
): RbacActions[] {
  const removed = new Set(base.filter((a) => !next.includes(a)));
  const added = next.filter((a) => !base.includes(a));
  return [...new Set([...current, ...added])].filter((a) => !removed.has(a));
}

/**
 * The actions a role edit would store: `dto.actions` as sent, or merged with
 * the stored ones when the editor also said what it started from.
 */
export function actionsToStore(
  current: RbacActions[],
  dto: { actions?: RbacActions[]; baseActions?: RbacActions[] },
): RbacActions[] | undefined {
  if (!dto.actions || !dto.baseActions) return dto.actions;
  const merged = mergeActions(current, dto.baseActions, dto.actions);
  if (merged.length === 0) {
    throw new ConflictException(
      'Together with another change this would leave the role without permissions, reload and try again',
    );
  }
  return merged;
}

/**
 * What a role edit would store for a single-valued field: `next` as sent, or,
 * when the editor also said what it started from, nothing if it didn't change
 * it, and a 409 if someone else changed it to something else meanwhile.
 */
export function fieldToStore<T>(
  current: T,
  base: T | undefined,
  next: T | undefined,
): T | undefined {
  if (next === undefined || base === undefined) return next;
  if (next === base) return undefined;
  if (current !== base && current !== next) throw new RoleChangedElsewhere();
  return next;
}

/** Not retried: reading again would find the same conflict. */
export class RoleChangedElsewhere extends ConflictException {
  constructor() {
    super('The role changed, reload and try again');
  }
}

/**
 * Runs a role edit, again from the read if the role changed under it and
 * running it again is safe: its actions can be merged, or it sets none.
 * Actions without `baseActions` send the conflict to the caller.
 */
export async function retryRoleEdit<T>(
  dto: { actions?: RbacActions[]; baseActions?: RbacActions[] },
  edit: () => Promise<T>,
): Promise<T> {
  for (let attempt = 0; ; attempt++) {
    try {
      return await edit();
    } catch (error) {
      const retry =
        error instanceof RoleChangedException &&
        (dto.baseActions || !dto.actions) &&
        attempt < MAX_RETRIES;
      if (!retry) throw error;
    }
  }
}
