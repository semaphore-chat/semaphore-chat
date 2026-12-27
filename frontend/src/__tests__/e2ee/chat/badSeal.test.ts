// @vitest-environment node
/** A tab's report of a seal it could not open: the leading tab looks itself, and counts each seal once. */
import { e2ee } from '@semaphore-chat/shared';
import { afterAll, beforeAll, expect, it } from 'vitest';
import { eventually, listed, until } from '../device/fakes';
import { makeWorld, type World } from './sealedFixture';

let world: World;
beforeAll(async () => {
  world = await makeWorld();
});
afterAll(() => world.close());

it('counts a seal that fails here, once, however many tabs report it, and no other report', async () => {
  const made = await world.makeKey();
  const stored = world.keys.get(made.ref)!;
  const good = stored.seals[0].sealed;
  const bytes = e2ee.base64UrlToBytes(good)!;
  bytes[bytes.length - 1] ^= 1;
  const broken = e2ee.bytesToBase64Url(bytes);
  bytes[bytes.length - 1] ^= 2;
  const another = e2ee.bytesToBase64Url(bytes);
  const seals = new Map([[stored.seals[0].device, broken]]);
  world.server.keys.push({ ref: made.ref, header: stored.header, seals });

  const channels: BroadcastChannel[] = [];
  const channel = () => {
    const one = new BroadcastChannel('bad-seal');
    channels.push(one);
    return one;
  };
  const session = world.server.signIn();
  const leader = world.mine.tab(session, { channel });
  await until(leader, listed);
  const follower = world.mine.tab(session, { channel });
  await until(follower, (s) => s.phase === 'follower' && s.leader !== null);
  const noted = async () => JSON.parse((await world.mine.record())!.state).own.bad_seals;

  // A key there is none of, and bytes that are not the server's seal for this device
  follower.badSeal('A'.repeat(43), 'seal');
  follower.badSeal(made.ref, good);
  // What the server has for this device does not open
  follower.badSeal(made.ref, broken);
  await eventually(async () => (await noted())[made.ref] === 1);
  leader.badSeal(made.ref, broken);
  follower.badSeal(made.ref, broken);
  // A seal that opens is never counted, whatever a tab says
  seals.set(stored.seals[0].device, good);
  leader.badSeal(made.ref, good);
  seals.set(stored.seals[0].device, another);
  leader.badSeal(made.ref, another);
  await eventually(async () => (await noted())[made.ref] >= 2);
  expect(await noted()).toEqual({ [made.ref]: 2 });
  for (const one of channels) one.close();
});
