/**
 * Which role gives a name its colour and a person their group (#1285). The table is shared with the native
 * clients' core, so both pick the same winner.
 */
import { describe, expect, it } from 'vitest';
import winners from '../../../../native/fixtures/cache/role-winner.json';
import type { RoleStyleDto } from '../../api-client/types.gen';
import { indexRoleStyles } from '../../data/roleStyles';

interface Case {
  name: string;
  roles: RoleStyleDto[];
  expect: Record<string, { colour: string | null; group: string | null }>;
}

const table = winners as unknown as { cases: Case[] };

describe('role winner table', () => {
  it.each(table.cases)('$name', ({ roles, expect: expected }) => {
    const styles = indexRoleStyles({ roles });
    for (const [userId, want] of Object.entries(expected)) {
      expect({ userId, colour: styles.colourOf(userId), group: styles.groupOf(userId)?.id ?? null }).toEqual({
        userId,
        ...want,
      });
    }
  });
});
