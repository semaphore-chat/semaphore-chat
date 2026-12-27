/** A tap in a tab that follows is carried out by the tab that does the work. */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { Browser, eventually, FakeServer, listed, until, waiting, yes } from './fakes';

let server: FakeServer;
let browsers: Browser[];
let channels: BroadcastChannel[];
/** Everything said between the tabs. */
let said: { type: string; [key: string]: unknown }[];

beforeEach(() => {
  server = new FakeServer();
  browsers = [];
  channels = [];
  said = [];
});

afterEach(async () => {
  await Promise.all(browsers.map((one) => one.close()));
  for (const channel of channels) channel.close();
});

const browser = () => {
  const made = new Browser(server);
  browsers.push(made);
  return made;
};

/** A leading and a following tab of a listed browser, and a second browser that waits. */
async function setUp(tapTimeout?: number) {
  const one = browser();
  const session = server.signIn();
  const name = `forward-${session}-${Math.random()}`;
  const listener = new BroadcastChannel(name);
  listener.onmessage = (event) => said.push(event.data);
  channels.push(listener);
  const channel = () => new BroadcastChannel(name);
  const leader = one.tab(session, { channel });
  await until(leader, listed);
  const follower = one.tab(session, { channel, tapTimeout });
  await until(follower, (s) => s.phase === 'follower' && s.leader?.phase === 'listed');
  const other = browser();
  const second = other.tab(server.signIn());
  await until(second, waiting);
  await eventually(() => [...server.devices.values()].some((row) => row.status === 'waiting'));
  leader.nudge();
  const seen = await until(follower, (s) => s.leader?.waiting.length === 1);
  return { leader, follower, second, name, shown: seen.leader!.waiting[0] };
}

describe('taps from a following tab', () => {
  it('a yes is carried out by the leading tab and answered', async () => {
    const { follower, second, shown } = await setUp();
    expect(shown.sessionId).not.toBeNull();
    expect(await follower.yes(shown.id, shown.consent, true)).toEqual({ type: 'none' });
    await until(follower, (s) => s.leader?.devices.length === 2);
    expect(server.count('addEntries')).toBe(1);
    second.nudge();
    await until(second, listed);
    expect(follower.getSnapshot().leader!.devices.every((device) => device.sessionId !== null)).toBe(true);
    // A question and public signatures, nothing of a key or a note
    expect(said.map((message) => message.type)).toContain('tap');
    expect(JSON.stringify(said)).not.toMatch(/"(state|keys|note|private|entries)"/);
  });

  it('a no ends that session, and a dismiss is answered', async () => {
    const { follower, shown } = await setUp();
    expect(await follower.no(shown.id)).toEqual({ type: 'none' });
    await until(follower, (s) => s.leader?.waiting.length === 0);
    expect(await follower.dismiss(12345)).toEqual({ type: 'none' });
  });

  it('a yes for something else than what waits is refused', async () => {
    const { follower, shown } = await setUp();
    expect(await follower.yes(shown.id, 'another consent', true)).toEqual({ type: 'stale' });
    expect(await follower.yes('another device', shown.consent, true)).toEqual({ type: 'stale' });
    expect(server.count('addEntries')).toBe(0);
  });

  it('a tap sent twice is done once', async () => {
    const { leader, shown, name } = await setUp();
    const sender = new BroadcastChannel(name);
    channels.push(sender);
    const tap = {
      type: 'tap',
      request: 'once',
      tap: { what: 'yes', device: shown.id, consent: shown.consent, history: false },
    };
    sender.postMessage(tap);
    sender.postMessage(tap);
    await until(leader, (s) => s.devices.length === 2);
    await eventually(() => said.some((message) => message.type === 'answer'));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(said.filter((message) => message.type === 'answer')).toHaveLength(1);
    expect(server.count('addEntries')).toBe(1);
  });

  it('a leading tab that says nothing is given up on', async () => {
    const { leader, follower, shown } = await setUp(30);
    // Gone without letting go of the lock: it answers nothing
    (leader as unknown as { channel: BroadcastChannel }).channel.onmessage = null;
    expect(await follower.yes(shown.id, shown.consent, true)).toBeNull();
    expect(server.count('addEntries')).toBe(0);
  });

  it('a follower that stops answers its taps', async () => {
    const { leader, follower, shown } = await setUp(60_000);
    (leader as unknown as { channel: BroadcastChannel }).channel.onmessage = null;
    const tapped = follower.yes(shown.id, shown.consent, true);
    await follower.stop();
    expect(await tapped).toBeNull();
  });

  it('a yes with the consent shown is taken in the leading tab too', async () => {
    const { leader, shown } = await setUp();
    expect(await leader.yes(shown.id, 'another consent', true)).toEqual({ type: 'stale' });
    expect(await yes(leader, shown.id, true)).toEqual({ type: 'none' });
  });
});
