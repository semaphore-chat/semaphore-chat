export interface OnlineCandidate {
  userId: string;
  /** Their highest role that is shown separately, if any */
  group?: { position: number; roleId: string };
  name: string;
}

const compare = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** Member list order: by group (rank, then role id), then name, then user id. */
export function compareOnline(a: OnlineCandidate, b: OnlineCandidate): number {
  const byRank =
    (a.group?.position ?? Infinity) - (b.group?.position ?? Infinity);
  return (
    // NaN when both are ungrouped (Infinity - Infinity)
    byRank ||
    0 ||
    compare(a.group?.roleId ?? '', b.group?.roleId ?? '') ||
    compare(a.name.toLowerCase(), b.name.toLowerCase()) ||
    compare(a.userId, b.userId)
  );
}
