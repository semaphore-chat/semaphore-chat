import { createHash } from 'crypto';
import { ChannelPreset, OverwriteTarget, RbacActions } from '@prisma/client';

/**
 * A content hash of what a channel stores (preset plus overwrite rows), to
 * tell whether it changed between two reads. Row and action order don't count.
 */
export function overwritesRevision(
  preset: ChannelPreset,
  overwrites: {
    targetType: OverwriteTarget;
    roleId: string | null;
    allow: RbacActions[];
    deny: RbacActions[];
  }[],
): string {
  const rows = overwrites
    .map((o) =>
      JSON.stringify([
        o.targetType,
        o.roleId,
        [...o.allow].sort(),
        [...o.deny].sort(),
      ]),
    )
    .sort();
  return createHash('sha256')
    .update(JSON.stringify([preset, rows]))
    .digest('hex');
}
