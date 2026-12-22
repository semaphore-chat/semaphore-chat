/**
 * The shared editor rules (shared/src/permissions), run here because shared
 * has no test runner of its own. The fixture is read by the Rust client too.
 */
import { readFileSync } from 'fs';
import { join } from 'path';
import { RbacActions } from '@prisma/client';
import {
  buildPresetOverwrites,
  BuildPresetInput,
  CHANNEL_ACTION_GROUPS,
  CHANNEL_ACTIONS,
  detectPreset,
  lockFor,
  LockInput,
  mergeView,
  OverrideState,
  OverwriteTargetRef,
  PresetOverwrite,
  resultForRole,
  splitView,
  stateOf,
  withKeptAllows,
  withState,
} from '@semaphore-chat/shared';
import {
  CHANNEL_SCOPED_ACTIONS,
  effectiveForRole,
} from '@/roles/channel-permissions.util';

interface Case {
  name: string;
  input: Record<string, never>;
  expected: unknown;
}

const fixture = JSON.parse(
  readFileSync(
    join(
      __dirname,
      '../../../shared/src/permissions/__fixtures__/overwrites.json',
    ),
    'utf8',
  ),
) as Record<string, Case[]>;

const functions: Record<string, (i: Record<string, never>) => unknown> = {
  stateOf: (i) => stateOf(i.rows, i.target, i.action),
  withState: (i) => withState(i.rows, i.target, i.action, i.state),
  lockFor: (i) => lockFor(i as unknown as LockInput),
  withKeptAllows: (i) => withKeptAllows(i.rows, i.stored, i.roles, i.actor),
  resultForRole: (i) => resultForRole(i.role, i.rows, i.isPrivate),
  splitView: (i) => splitView(i.rows),
  mergeView: (i) => mergeView(i.rows, i.view),
  detectPreset: (i) => detectPreset(i.rows),
  buildPresetOverwrites: (i) =>
    buildPresetOverwrites(i as unknown as BuildPresetInput).overwrites,
};

describe('shared channel overwrite rules', () => {
  it('has fixture cases for every function', () => {
    expect(Object.keys(fixture).sort()).toEqual(Object.keys(functions).sort());
  });

  describe.each(Object.keys(functions))('%s', (name) => {
    it.each(fixture[name])('$name', ({ input, expected }) => {
      expect(functions[name](input)).toEqual(expected);
    });
  });

  it('lists the same channel actions as the engine', () => {
    expect([...CHANNEL_ACTIONS].sort()).toEqual(
      [...CHANNEL_SCOPED_ACTIONS].sort(),
    );
    const offered = CHANNEL_ACTION_GROUPS.flatMap((g) => g.actions);
    expect(new Set(offered).size).toBe(offered.length);
  });

  // Seeded, so a failure repeats
  let seed = 7;
  const random = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
  const pick = <T>(list: readonly T[]) => list[random(list.length)];
  const states: OverrideState[] = ['allow', 'inherit', 'deny'];
  const targets: OverwriteTargetRef[] = [
    { targetType: 'EVERYONE' },
    { targetType: 'ROLE', roleId: 'a' },
    { targetType: 'ROLE', roleId: 'b' },
  ];

  it('stateOf reads back what withState set, and nothing else moves', () => {
    let rows: PresetOverwrite[] = [];
    for (let step = 0; step < 500; step++) {
      const target = pick(targets);
      const action = pick(CHANNEL_ACTIONS);
      const state = pick(states);
      const others = targets.flatMap((t) =>
        CHANNEL_ACTIONS.filter((a) => t !== target || a !== action).map(
          (a) => [t, a, stateOf(rows, t, a)] as const,
        ),
      );
      rows = withState(rows, target, action, state);
      expect(stateOf(rows, target, action)).toBe(state);
      for (const [t, a, was] of others) expect(stateOf(rows, t, a)).toBe(was);
      expect(rows.every((r) => r.allow.length + r.deny.length > 0)).toBe(true);
    }
  });

  // View waits for the engine to resolve it
  it('resultForRole agrees with the engine on every action but View', () => {
    const actions = CHANNEL_ACTIONS.filter((a) => a !== 'READ_CHANNEL');
    for (let run = 0; run < 100; run++) {
      const role = {
        id: 'a',
        actions: actions.filter(() => random(2)) as RbacActions[],
      };
      let rows: PresetOverwrite[] = [];
      for (let i = 0; i < 8; i++) {
        rows = withState(rows, pick(targets), pick(actions), pick(states));
      }
      const engine = effectiveForRole(
        role,
        rows.map((r) => ({
          targetType: r.targetType,
          roleId: r.roleId,
          userId: null,
          allow: r.allow as RbacActions[],
          deny: r.deny as RbacActions[],
        })),
      );
      expect(
        resultForRole(role, rows, false)
          .filter((a) => a !== 'READ_CHANNEL')
          .sort(),
      ).toEqual([...engine].sort());
    }
  });
});
