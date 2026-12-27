// @vitest-environment node
/** A seal a tab could not open reaches the rules once, from any tab. */
import { afterEach, it } from 'vitest';
import { Browser, eventually, FakeServer, listed, until } from '../device/fakes';

const KEY = 'A'.repeat(43);
let browser: Browser;
afterEach(() => browser.close());

it('counts one seal once, however many tabs report it', async () => {
  const server = new FakeServer();
  browser = new Browser(server);
  const session = server.signIn();
  const channels: BroadcastChannel[] = [];
  const channel = () => {
    const made = new BroadcastChannel('bad-seal');
    channels.push(made);
    return made;
  };
  const leader = browser.tab(session, { channel });
  await until(leader, listed);
  const follower = browser.tab(session, { channel });
  await until(follower, (s) => s.phase === 'follower' && s.leader !== null);

  const tries = async () => JSON.parse((await browser.record())!.state).own.bad_seals[KEY];
  follower.badSeal(KEY, 'seal-1');
  await eventually(async () => (await tries()) === 1);
  leader.badSeal(KEY, 'seal-1');
  follower.badSeal(KEY, 'seal-1');
  follower.badSeal(KEY, 'seal-2');
  await eventually(async () => (await tries()) === 2);
  for (const one of channels) one.close();
});
