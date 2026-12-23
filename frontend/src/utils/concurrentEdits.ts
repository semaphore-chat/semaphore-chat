/**
 * Two admins editing at once. A role save sends the actions the editor opened with (`baseActions`), so the server
 * applies only what this user changed, and the name only when it changed; a channel permissions save sends the
 * `revision` it started from, and the server refuses it (409) if the stored set moved meanwhile.
 */

/** The server merged someone else's change into a role this user saved. */
export const MERGED_ROLE_MESSAGE = "Saved. Changes made in the meantime were kept.";

/**
 * A channel permissions save was refused; the stored set has been reloaded under the user's draft. The editors show
 * it under this ("Now saved:"), with "Use theirs" to take it. This one is for an editor that sends its whole draft
 * again (the classic one).
 */
export const OVERWRITES_CHANGED_MESSAGE =
  "Someone else changed this channel's permissions. Saving again replaces their changes with yours.";

/** The same for an editor that has merged the two (`rebaseDraft`): saving again keeps both. */
export const OVERWRITES_MERGED_MESSAGE =
  "Someone else changed this channel's permissions. Your changes are now on top of theirs: check them, then save again.";

/** The same, when the merge left the user nothing to save. */
export const OVERWRITES_NOTHING_LEFT_MESSAGE =
  "Someone else changed this channel's permissions, and nothing of yours is left to save.";

/** A role's name colour and whether it is shown as its own group; both absent on an older server. */
export interface RoleDisplay {
  colour?: string | null;
  hoist?: boolean;
}

/** The body of a role edit: what the editor opened with (`opened`) against what it holds now. */
export function roleUpdateBody<A extends string>(
  opened: { name: string; actions: readonly A[] } & RoleDisplay,
  draft: { name: string; actions: readonly A[] } & RoleDisplay,
): { name?: string; actions: A[]; baseActions: A[]; colour?: string | null; baseColour?: string | null; hoist?: boolean; baseHoist?: boolean } {
  const name = draft.name.trim();
  const baseColour = opened.colour ?? null;
  const baseHoist = opened.hoist ?? false;
  return {
    // Colour and grouping go only when changed, each with what it started from. A draft without them (Member, an
    // older server) sends neither.
    ...(draft.colour !== undefined && draft.colour !== baseColour && { colour: draft.colour, baseColour }),
    ...(draft.hoist !== undefined && draft.hoist !== baseHoist && { hoist: draft.hoist, baseHoist }),
    ...(name !== opened.name.trim() && { name }),
    actions: [...draft.actions],
    baseActions: [...opened.actions],
  };
}

/** Whether the saved role holds other actions than the ones sent, that is, a change by someone else was kept. */
export function keptOtherChanges(sent: readonly string[], saved: readonly string[]): boolean {
  const wanted = new Set(sent);
  const stored = new Set(saved);
  return wanted.size !== stored.size || [...wanted].some((action) => !stored.has(action));
}

/** The `expectedRevision` field of a permissions save: left out when the server gave no `revision` (older servers). */
export function expectedRevisionField(revision: string | undefined): { expectedRevision?: string } {
  return revision === undefined ? {} : { expectedRevision: revision };
}
