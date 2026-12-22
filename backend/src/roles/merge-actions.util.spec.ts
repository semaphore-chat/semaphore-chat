import { ConflictException } from '@nestjs/common';
import { RbacActions as A } from '@prisma/client';
import {
  actionsToStore,
  mergeActions,
  retryRoleEdit,
  RoleChangedException,
} from './merge-actions.util';

const [READ, SEND, BAN, KICK] = [
  A.READ_MESSAGE,
  A.CREATE_MESSAGE,
  A.BAN_USER,
  A.KICK_USER,
];

describe('mergeActions', () => {
  it.each<[string, A[], A[], A[], A[]]>([
    ['nothing changed meanwhile', [READ], [READ], [SEND], [SEND]],
    ['both added', [READ, SEND], [READ], [READ, BAN], [READ, SEND, BAN]],
    ['one added, one removed', [READ, SEND], [READ], [BAN], [SEND, BAN]],
    ['kept off what was removed', [READ], [READ, BAN], [READ, BAN], [READ]],
    ['both added the same', [READ, BAN], [READ], [READ, BAN], [READ, BAN]],
    ['both removed the same', [READ], [READ, BAN], [READ], [READ]],
    ['rename only', [READ, KICK], [READ], [READ], [READ, KICK]],
  ])('%s', (_name, current, base, next, expected) => {
    expect(mergeActions(current, base, next).sort()).toEqual(expected.sort());
  });
});

describe('actionsToStore', () => {
  it('stores what was sent when there is no base', () => {
    expect(actionsToStore([READ], { actions: [SEND] })).toEqual([SEND]);
    expect(actionsToStore([READ], { baseActions: [SEND] })).toBeUndefined();
  });

  it('409s when the merge leaves nothing', () => {
    expect(() =>
      actionsToStore([READ], {
        baseActions: [READ, SEND],
        actions: [SEND],
      }),
    ).toThrow(ConflictException);
  });
});

describe('retryRoleEdit', () => {
  it.each<[string, { actions?: A[]; baseActions?: A[] }, number]>([
    ['merged actions', { actions: [SEND], baseActions: [READ] }, 2],
    ['no actions', {}, 2],
    ['actions without a base', { actions: [SEND] }, 1],
  ])('%s', async (_name, dto, runs) => {
    const edit = jest
      .fn()
      .mockRejectedValueOnce(new RoleChangedException())
      .mockResolvedValue('saved');

    await retryRoleEdit(dto, edit).catch(() => undefined);

    expect(edit).toHaveBeenCalledTimes(runs);
  });
});
