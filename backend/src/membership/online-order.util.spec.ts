import { compareOnline, OnlineCandidate } from './online-order.util';

describe('compareOnline', () => {
  const who = (
    userId: string,
    name: string,
    position?: number,
    roleId = 'r',
  ): OnlineCandidate => ({
    userId,
    name,
    group: position === undefined ? undefined : { position, roleId },
  });

  it.each<[string, OnlineCandidate, OnlineCandidate]>([
    ['higher group before lower', who('b', 'z', 1), who('a', 'a', 2)],
    ['grouped before ungrouped', who('b', 'z', 99), who('a', 'a')],
    [
      'equal positions: lower role id, whatever the name',
      who('b', 'z', 5, 'r1'),
      who('a', 'a', 5, 'r2'),
    ],
    ['same group: by name', who('b', 'ann', 1), who('a', 'bob', 1)],
    ['ungrouped: by name, ignoring case', who('b', 'ann'), who('a', 'Bob')],
    ['same name: by user id', who('a', 'ann'), who('b', 'Ann')],
  ])('%s', (_name, first, second) => {
    expect(compareOnline(first, second)).toBeLessThan(0);
    expect(compareOnline(second, first)).toBeGreaterThan(0);
  });
});
