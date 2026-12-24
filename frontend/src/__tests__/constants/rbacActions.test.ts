import { describe, expect, it } from 'vitest';
import {
  RBAC_ACTIONS,
  PERMISSION_GROUPS,
  ACTION_LABELS,
  HIDDEN_ACTIONS,
} from '../../constants/rbacActions';

describe('permission groups', () => {
  it('shows every action it does not hide', () => {
    // Same source the role editor renders from
    const grouped = new Set<string>(Object.values(PERMISSION_GROUPS).flat());
    const missing = Object.values(RBAC_ACTIONS).filter(
      (action) => !grouped.has(action) && !(action in HIDDEN_ACTIONS),
    );

    expect(missing).toEqual([]);
  });

  it('groups CAPTURE_REPLAY under Voice', () => {
    expect(PERMISSION_GROUPS['Voice']).toContain(RBAC_ACTIONS.CAPTURE_REPLAY);
  });

  it('has a human-readable label for CAPTURE_REPLAY', () => {
    expect(ACTION_LABELS[RBAC_ACTIONS.CAPTURE_REPLAY]).toBe(
      'Capture voice replays',
    );
  });
});
