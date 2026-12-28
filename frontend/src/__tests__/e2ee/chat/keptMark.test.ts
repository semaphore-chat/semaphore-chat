// @vitest-environment jsdom
/** The mark that this browser stored chats, and the settings heard of a server: both in localStorage. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { IDBFactory } from 'fake-indexeddb';
import { rememberedSetting, rememberSetting, wasKept } from '../../../e2ee/device/remembered';
import { DeviceStore } from '../../../e2ee/device/store';
import { e2eeKeepsChats } from '../../../e2ee/device';
import { Browser, FakeServer, listed, until, USER } from '../device/fakes';

beforeEach(() => localStorage.clear());
afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe('the mark', () => {
  it('is written with what the engine stores, and goes with the record', async () => {
    const server = new FakeServer();
    const browser = new Browser(server);
    await until(browser.tab(server.signIn()), listed);
    expect(wasKept(USER)).toBe(true);
    await browser.close();
    await browser.store.purge(USER);
    expect(wasKept(USER)).toBe(false);
  });

  it('is written for a record that was found', async () => {
    const factory = new IDBFactory();
    const store = new DeviceStore(() => factory);
    await store.put(USER, 'not json', 1, 0);
    localStorage.clear();
    expect(await store.keepsChats(USER)).toBe(true);
    expect(wasKept(USER)).toBe(true);
    await store.delete(USER, 1);
    expect(wasKept(USER)).toBe(false);
  });

  it('decides where the look fails or gets no answer', async () => {
    vi.stubGlobal('indexedDB', undefined);
    expect(await e2eeKeepsChats(USER)).toBe('nothing');
    const factory = new IDBFactory();
    const store = new DeviceStore(() => factory);
    await store.put(USER, 'not json', 1, 0);
    await store.keepsChats(USER);
    expect(wasKept(USER)).toBe(true);
    expect(await e2eeKeepsChats(USER)).toBe('keeps');
  });

  it.each(['databases', 'open'] as const)('the look ends when %s() never answers', async (call) => {
    vi.useFakeTimers();
    const factory = new IDBFactory();
    if (call === 'databases') factory.databases = () => new Promise(() => {});
    else {
      factory.databases = async () => [{ name: 'semaphore-e2ee', version: 1 }];
      factory.open = () => ({}) as IDBOpenDBRequest;
    }
    vi.stubGlobal('indexedDB', factory);
    const look = e2eeKeepsChats(USER);
    await vi.advanceTimersByTimeAsync(6_000);
    expect(await look).toBe('nothing');
  });
});

describe('the setting heard', () => {
  it('is kept per server address', () => {
    rememberSetting('https://a.example', false);
    rememberSetting('https://b.example', true);
    expect([
      rememberedSetting('https://a.example'),
      rememberedSetting('https://b.example'),
      rememberedSetting('https://c.example'),
    ]).toEqual([false, true, undefined]);
  });
});
