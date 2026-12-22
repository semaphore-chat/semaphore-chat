import {
  ChannelPreset,
  OverwriteTarget,
  RbacActions as A,
} from '@prisma/client';
import { overwritesRevision } from './overwrites-revision.util';

const everyone = {
  targetType: OverwriteTarget.EVERYONE,
  roleId: null,
  allow: [],
  deny: [A.CREATE_MESSAGE, A.ATTACH_FILES],
};
const role = {
  targetType: OverwriteTarget.ROLE,
  roleId: 'role-1',
  allow: [A.CREATE_MESSAGE],
  deny: [],
};
const revision = (
  rows: Parameters<typeof overwritesRevision>[1],
  preset: ChannelPreset = ChannelPreset.NORMAL,
) => overwritesRevision(preset, rows);

describe('overwritesRevision', () => {
  it('ignores row and action order', () => {
    expect(revision([everyone, role])).toBe(
      revision([role, { ...everyone, deny: [...everyone.deny].reverse() }]),
    );
  });

  it('changes when a row goes away, as when its role is deleted', () => {
    expect(revision([everyone])).not.toBe(revision([everyone, role]));
  });

  it('changes with the preset and with a row’s actions', () => {
    const before = revision([everyone]);
    expect(revision([everyone], ChannelPreset.READ_ONLY)).not.toBe(before);
    expect(revision([{ ...everyone, deny: [A.CREATE_MESSAGE] }])).not.toBe(
      before,
    );
  });
});
