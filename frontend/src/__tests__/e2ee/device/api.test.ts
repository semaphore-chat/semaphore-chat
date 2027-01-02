/** Nothing is sent with the token of another account. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import * as sdk from '../../../api-client/sdk.gen';
import { deviceApi, tokenSession } from '../../../e2ee/device/api';
import { getAccessToken } from '../../../utils/tokenService';
import { OTHER_USER, USER } from './fakes';

vi.mock('../../../utils/tokenService', () => ({ getAccessToken: vi.fn() }));
vi.mock('../../../api-client/sdk.gen', () => {
  const ok = () => vi.fn(async () => ({ data: {}, response: { ok: true, status: 200 } }));
  return {
    authControllerGetSessions: ok(),
    authControllerRevokeSession: ok(),
    e2EeControllerAddEntries: ok(),
    e2EeControllerCreateList: ok(),
    e2EeControllerGetLists: ok(),
    e2EeControllerGetMe: ok(),
    e2EeControllerRegisterDevice: ok(),
    e2EeKeysControllerGetHandover: ok(),
    e2EeKeysControllerPutHandover: ok(),
  };
});

const token = (sub: string) => `x.${btoa(JSON.stringify({ sub, sid: 's' }))}.x`;
const sent = () =>
  Object.values(sdk).reduce((sum, call) => sum + vi.mocked(call as () => void).mock.calls.length, 0);

const everyCall = () => {
  const api = deviceApi(USER);
  return [
    api.me(),
    api.lists(USER),
    api.register({} as never),
    api.createList(''),
    api.addEntries(USER, {} as never),
    api.getNote('d'),
    api.putNote('d', ''),
    api.sessions(),
    api.endSession('s'),
  ];
};

describe('deviceApi', () => {
  beforeEach(() => vi.clearAllMocks());

  it.each([
    ['another account', token(OTHER_USER)],
    ['nobody signed in', null],
    ['a token that can not be read', 'nonsense'],
  ])('sends nothing with %s', async (_name, held) => {
    vi.mocked(getAccessToken).mockReturnValue(held);
    for (const reply of await Promise.all(everyCall())) {
      expect(reply).toEqual({ ok: false, status: null, code: null });
    }
    expect(sent()).toBe(0);
  });

  it('sends with the user’s own token', async () => {
    vi.mocked(getAccessToken).mockReturnValue(token(USER));
    expect(tokenSession()).toEqual({ user: USER, session: 's' });
    for (const reply of await Promise.all(everyCall())) expect(reply.ok).toBe(true);
    expect(sent()).toBe(9);
  });

  it('turns a refusal and a thrown error into answers', async () => {
    vi.mocked(getAccessToken).mockReturnValue(token(USER));
    vi.mocked(sdk.e2EeControllerGetMe).mockResolvedValueOnce({
      error: { errorCode: 'CONFLICT' },
      response: { ok: false, status: 409 },
    } as never);
    expect(await deviceApi(USER).me()).toEqual({ ok: false, status: 409, code: 'CONFLICT' });
    vi.mocked(sdk.e2EeControllerGetMe).mockRejectedValueOnce(new Error('offline'));
    expect(await deviceApi(USER).me()).toEqual({ ok: false, status: null, code: null });
  });
  it('says how long a 429 asks to wait', async () => {
    vi.mocked(getAccessToken).mockReturnValue(token(USER));
    const refused = (status: number, headers: Record<string, string>) =>
      vi.mocked(sdk.e2EeControllerGetMe).mockResolvedValueOnce({
        response: { ok: false, status, headers: new Headers(headers) },
      } as never);
    refused(429, { 'retry-after-medium': '7' });
    expect(await deviceApi(USER).me()).toEqual({ ok: false, status: 429, code: null, retryAfterMs: 7000 });
    refused(429, { 'retry-after': '2', 'retry-after-medium': '60', 'retry-after-history': '30' });
    expect(await deviceApi(USER).me()).toEqual({ ok: false, status: 429, code: null, retryAfterMs: 60_000 });
    refused(503, { 'retry-after': '7' });
    expect(await deviceApi(USER).me()).toEqual({ ok: false, status: 503, code: null });
  });
  it('sends the proof with a list that replaces one', async () => {
    vi.mocked(getAccessToken).mockReturnValue(token(USER));
    await deviceApi(USER).createList('entries', { password: 'right' });
    expect(sdk.e2EeControllerCreateList).toHaveBeenCalledWith({ body: { entries: 'entries', password: 'right' } });
  });
});
