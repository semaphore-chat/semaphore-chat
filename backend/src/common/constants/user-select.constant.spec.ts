import { SENSITIVE_USER_FIELDS } from '@/test-utils';
import { PUBLIC_USER_SELECT } from './user-select.constant';

describe('PUBLIC_USER_SELECT', () => {
  // Some endpoints (the moderation lists) return these rows as plain objects,
  // so nothing after the select would hide a sensitive field
  it('selects no sensitive field', () => {
    const sensitive: readonly string[] = SENSITIVE_USER_FIELDS;

    expect(
      Object.keys(PUBLIC_USER_SELECT).filter((key) => sensitive.includes(key)),
    ).toEqual([]);
  });
});
