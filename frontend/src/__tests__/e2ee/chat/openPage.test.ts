// @vitest-environment node
/** How long a page takes to open here; the browser test has the numbers that count. */
import { afterAll, beforeAll, expect, it } from 'vitest';
import { openMessages } from '../../../e2ee/chat/opener';
import { CHAT, makeWorld, useWorld, type World } from './sealedFixture';

let world: World;
beforeAll(async () => {
  world = await makeWorld();
});
afterAll(() => world.close());

it('opens a page of 50 well under a second', async () => {
  useWorld(world);
  const key = await world.makeKey();
  const rows = await Promise.all(Array.from({ length: 50 }, (_, n) => world.row(key, `message ${n}`)));
  const times: number[] = [];
  for (const id of ['cold', 'warm']) {
    const fresh = id === 'warm' ? rows.map((row) => ({ ...row })) : rows;
    const from = performance.now();
    const opened = await openMessages(CHAT, fresh);
    times.push(performance.now() - from);
    expect(opened.every((row) => row.sealedState?.state === 'open')).toBe(true);
  }
  // eslint-disable-next-line no-console -- the measured time is the point
  console.info(`open 50: cold ${times[0].toFixed(0)} ms, again ${times[1].toFixed(0)} ms`);
  expect(times[0]).toBeLessThan(1000);
});
