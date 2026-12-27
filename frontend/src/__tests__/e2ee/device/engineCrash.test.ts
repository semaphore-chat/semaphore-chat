// @vitest-environment node
/**
 * A tab that dies: at every await on its store and on the server, before the
 * call and after it, the tab hangs for good and a new one has to finish.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import type { DeviceApi } from '../../../e2ee/device/api';
import type { DeviceEngine } from '../../../e2ee/device/engine';
import type { DeviceStore } from '../../../e2ee/device/store';
import { own } from '../../../e2ee/rules';
import {
  Browser,
  eventually,
  fakeLocks,
  FakeServer,
  listed,
  pairOf,
  removal,
  stored,
  until,
  USER,
  waiting,
  yes,
} from './fakes';

let server: FakeServer;
const browsers: Browser[] = [];

function browser(): Browser {
  const made = new Browser(server);
  browsers.push(made);
  return made;
}

async function cleanUp(): Promise<void> {
  await Promise.all(browsers.splice(0).map((one) => one.close()));
}

afterEach(cleanUp);

/** A tab of `of` that hangs at boundary number `at`: odd before a call, even after it. */
function dyingTab(of: Browser, session: string, at: number) {
  let seen = 0;
  const died = { yes: false, where: '' };
  const hang = (where: string) => {
    died.yes = true;
    died.where = where;
    return new Promise<never>(() => {});
  };
  const mortal = <T extends object>(target: T): T =>
    new Proxy(target, {
      get(from, name) {
        const value = Reflect.get(from, name) as unknown;
        if (typeof value !== 'function') return value;
        return async (...args: unknown[]) => {
          if (++seen === at) return hang(`before ${String(name)}`);
          const result: unknown = await (value as (...a: unknown[]) => unknown).apply(from, args);
          if (++seen === at) return hang(`after ${String(name)}`);
          return result;
        };
      },
    });
  const store = mortal<DeviceStore>(of.store);
  const api = mortal<DeviceApi>(server.api(() => session));
  // Its lock is its own: a dead tab's lock is free again
  const engine: DeviceEngine = of.tab(session, { store, api, locks: fakeLocks() });
  return { engine, died };
}

/** Resolves true when the tab died, false when it got through `done` alive. */
async function diesOr(died: { yes: boolean }, done: () => boolean | Promise<boolean>) {
  await eventually(async () => died.yes || (await done()));
  // What still runs after `done` has boundaries too
  for (let i = 0; i < 20 && !died.yes; i++) await new Promise((resolve) => setTimeout(resolve, 2));
  return died.yes;
}

/** Run `scenario` with the tab dying at each boundary in turn, until it gets through. */
async function atEveryAwait(scenario: (at: number) => Promise<string | null>): Promise<string[]> {
  const places: string[] = [];
  for (let at = 1; at < 200; at++) {
    server = new FakeServer();
    const where = await scenario(at);
    await cleanUp();
    if (where === null) return places;
    places.push(where);
  }
  throw new Error('the tab never got through');
}

describe('a tab that dies at each await', () => {
  it('while it makes its keys, registers and starts the list', { timeout: 60_000 }, async () => {
    const places = await atEveryAwait(async (at) => {
      const one = browser();
      const session = server.signIn();
      const { engine, died } = dyingTab(one, session, at);
      if (!(await diesOr(died, () => listed(engine.getSnapshot())))) return null;
      one.forget(engine);
      const before = (await one.record())?.keys?.sign.public;
      await until(one.tab(session, { locks: fakeLocks() }), listed);
      if (before) expect((await one.record())!.keys!.sign.public).toEqual(before);
      expect(server.newest()!.entries).toHaveLength(1);
      expect(server.devices.size).toBe(1);
      return died.where;
    });
    for (const call of ['put', 'register', 'createList']) {
      expect(places).toEqual(expect.arrayContaining([`before ${call}`, `after ${call}`]));
    }
  });

  it('while it adds a waiting device and writes its note', { timeout: 60_000 }, async () => {
    const places = await atEveryAwait(async (at) => {
      const { first, a, sessionA, b, device } = await pairOf(browser, server);
      await a.stop();
      const { engine, died } = dyingTab(first, sessionA, at);
      let tapped = false;
      const done = () => {
        if (!tapped && engine.getSnapshot().waiting.length === 1) {
          tapped = true;
          void yes(engine, device, false);
        }
        return server.notes.has(device);
      };
      if (!(await diesOr(died, done))) return null;
      first.forget(engine);
      const again = first.tab(sessionA, { locks: fakeLocks() });
      const seen = await until(again, (s) => s.devices.length === 2 || s.waiting.length === 1);
      // Asked again only when the yes was never stored
      if (seen.devices.length === 1 && !(device in own((await stored(first)).state).adding)) {
        await yes(again, device, false);
      }
      await until(again, (s) => s.devices.length === 2);
      await eventually(() => server.notes.has(device));
      b.nudge();
      await until(b, listed);
      expect(server.newest()!.entries).toHaveLength(2);
      return died.where;
    });
    for (const call of ['put', 'me', 'sessions', 'addEntries', 'putNote']) {
      expect(places).toEqual(expect.arrayContaining([`before ${call}`, `after ${call}`]));
    }
  });

  it('while it takes the note', { timeout: 60_000 }, async () => {
    const places = await atEveryAwait(async (at) => {
      const { a, second, b, sessionB, device } = await pairOf(browser, server);
      await b.stop();
      await yes(a, device, false);
      await eventually(() => server.notes.has(device));
      const { engine, died } = dyingTab(second, sessionB, at);
      const taken = async () => {
        const record = await second.record();
        return listed(engine.getSnapshot()) && !JSON.parse(record!.state).own.awaits_note;
      };
      if (!(await diesOr(died, taken))) return null;
      second.forget(engine);
      const again = second.tab(sessionB, { locks: fakeLocks() });
      await until(again, listed);
      await eventually(async () => !own((await stored(second)).state).awaits_note);
      return died.where;
    });
    expect(places).toEqual(expect.arrayContaining(['before getNote', 'after getNote']));
  });

  it('while it says no', { timeout: 60_000 }, async () => {
    const places = await atEveryAwait(async (at) => {
      const { first, a, sessionA, sessionB, device } = await pairOf(browser, server);
      await a.stop();
      const { engine, died } = dyingTab(first, sessionA, at);
      let tapped = false;
      const done = () => {
        if (!tapped && engine.getSnapshot().waiting.length === 1) {
          tapped = true;
          void engine.no(device);
        }
        return !server.sessions.has(sessionB);
      };
      if (!(await diesOr(died, done))) return null;
      first.forget(engine);
      const again = first.tab(sessionA, { locks: fakeLocks() });
      const seen = await until(again, listed);
      if (seen.waiting.length === 1 || server.sessions.has(sessionB)) {
        await until(again, (s) => s.waiting.length === 1 || !server.sessions.has(sessionB));
        await again.no(device);
      }
      await eventually(() => !server.sessions.has(sessionB));
      expect(server.newest()!.entries).toHaveLength(1);
      return died.where;
    });
    expect(places).toEqual(expect.arrayContaining(['before endSession', 'after endSession']));
  });

  it('while it leaves a list it was removed from', { timeout: 60_000 }, async () => {
    const places = await atEveryAwait(async (at) => {
      const { first, a, second, b, sessionB, device } = await pairOf(browser, server);
      await yes(a, device, false);
      await eventually(() => server.notes.has(device));
      b.nudge();
      await until(b, listed);
      await eventually(async () => !own((await stored(second)).state).awaits_note);
      await b.stop();
      await (await removal(server, first, device))();
      const { engine, died } = dyingTab(second, sessionB, at);
      const gone = async () => (await second.store.load(USER)).kind === 'none';
      if (!(await diesOr(died, gone))) return null;
      second.forget(engine);
      // A session that was ended means signing in again
      const session = server.sessions.has(sessionB) ? sessionB : server.signIn();
      const again = second.tab(session, { locks: fakeLocks() });
      await until(
        again,
        (s) => s.why === 'removed' || (waiting(s) && s.deviceId !== device),
      );
      await eventually(() => !server.sessions.has(sessionB));
      expect(server.newest()!.active.map((one) => e2ee.bytesToBase64Url(one.sign))).not.toContain(
        server.devices.get(device)!.signKey,
      );
      return died.where;
    });
    expect(places).toEqual(
      expect.arrayContaining(['before endSession', 'after endSession', 'before delete']),
    );
  });
});
