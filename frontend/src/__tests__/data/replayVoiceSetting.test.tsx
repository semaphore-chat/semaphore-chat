/** "Keep my voice out of replays": it never looks saved when it isn't. */
import { describe, it, expect, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createAppearanceSettings, createTestQueryClient, createTestWrapper } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

import { KEEP_VOICE_NOT_SAVED, usePrivacySettings, useReplayVoiceSetting } from '../../data/privacySettings';
import { registerNoticeRequester } from '../../contexts/noticeChannel';

const URL = 'http://localhost:3000/api/appearance-settings';

/** `write`: what each save does; held until `release()`. `ignore` answers 200 and saves nothing. */
function serve(initial: Record<string, unknown>, writes: ('save' | 'fail' | 'ignore')[] = []) {
  const state = { stored: initial, patches: [] as unknown[] };
  const held: (() => void)[] = [];
  server.use(
    http.get(URL, () => HttpResponse.json(state.stored)),
    http.patch(URL, async ({ request }) => {
      const body = (await request.json()) as Record<string, unknown>;
      const how = writes[state.patches.length] ?? 'save';
      state.patches.push(body);
      await new Promise<void>((resolve) => held.push(resolve));
      if (how === 'fail') return HttpResponse.json({ message: 'nope' }, { status: 500 });
      if (how === 'save') state.stored = { ...state.stored, ...body };
      return HttpResponse.json(state.stored);
    }),
  );
  return { state, release: async () => {
    await waitFor(() => expect(held.length).toBeGreaterThan(0));
    act(() => held.shift()!());
  } };
}

async function mount(expected = true) {
  const view = renderHook(() => useReplayVoiceSetting(), {
    wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
  });
  if (expected) await waitFor(() => expect(view.result.current.supported).toBe(true));
  return view;
}

const render = async (expected = true) => (await mount(expected)).result;

const off = () => ({ ...createAppearanceSettings(), keepVoiceOutOfReplays: false });

describe('useReplayVoiceSetting', () => {
  it('is off by default and saves a choice', async () => {
    const { state, release } = serve(off());
    const result = await render();
    expect(result.current.keepOut).toBe(false);
    act(() => result.current.setKeepOut(true));
    expect(result.current).toMatchObject({ keepOut: true, saving: true });
    await release();
    await waitFor(() => expect(result.current.saving).toBe(false));
    expect(result.current).toMatchObject({ keepOut: true, saveFailed: false });
    expect(state.patches).toEqual([{ keepVoiceOutOfReplays: true }]);
  });

  it.each(['fail', 'ignore'] as const)('goes back and says so when the save is a %s', async (how) => {
    const { release } = serve(off(), [how]);
    const result = await render();
    act(() => result.current.setKeepOut(true));
    await release();
    await waitFor(() => expect(result.current.saveFailed).toBe(true));
    expect(result.current).toMatchObject({ keepOut: false, saving: false });
  });

  it('is unsupported on a server that does not know the field', async () => {
    serve(createAppearanceSettings());
    const result = await render(false);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(result.current).toMatchObject({ supported: false, keepOut: false });
  });

  it('quick presses are saved in order and end at the last one', async () => {
    const { state, release } = serve(off());
    const result = await render();
    act(() => result.current.setKeepOut(true));
    act(() => result.current.setKeepOut(false));
    act(() => result.current.setKeepOut(true));
    expect(result.current.keepOut).toBe(true);
    await release();
    await release();
    await release();
    await waitFor(() => expect(result.current.saving).toBe(false));
    expect(state.patches).toEqual([true, false, true].map((v) => ({ keepVoiceOutOfReplays: v })));
    expect(result.current).toMatchObject({ keepOut: true, saveFailed: false });
    expect(state.stored.keepVoiceOutOfReplays).toBe(true);
  });

  it('a last save that fails after an earlier one worked shows what the server has', async () => {
    const { release } = serve(off(), ['save', 'fail']);
    const result = await render();
    act(() => result.current.setKeepOut(true));
    act(() => result.current.setKeepOut(false));
    await release();
    await release();
    await waitFor(() => expect(result.current.saveFailed).toBe(true));
    expect(result.current.keepOut).toBe(true);
  });
});

describe('a failed save', () => {
  it('after leaving Settings is said in a toast', async () => {
    const said = vi.fn();
    const stop = registerNoticeRequester(said);
    const { release } = serve(off(), ['fail']);
    const view = await mount();
    act(() => view.result.current.setKeepOut(true));
    view.unmount();
    await release();
    await waitFor(() => expect(said).toHaveBeenCalledWith(KEEP_VOICE_NOT_SAVED, 'error'));
    stop();
  });

  it('is not also a toast while the switch is there to say it', async () => {
    const said = vi.fn();
    const stop = registerNoticeRequester(said);
    const { release } = serve(off(), ['ignore']);
    const view = await mount();
    act(() => view.result.current.setKeepOut(true));
    await release();
    await waitFor(() => expect(view.result.current.saveFailed).toBe(true));
    expect(said).not.toHaveBeenCalled();
    stop();
  });

  it('of the pictures switch leaves a replay choice saved meanwhile', async () => {
    let failPictures: () => void = () => {};
    let stored: Record<string, unknown> = { ...off(), loadRemoteContent: true };
    server.use(
      // The re-read after the failure never answers: only what the failure itself puts back shows.
      http.get(URL, () => HttpResponse.json(stored), { once: true }),
      http.get(URL, () => new Promise<never>(() => {})),
      http.patch(URL, async ({ request }) => {
        const body = (await request.json()) as Record<string, unknown>;
        if ('loadRemoteContent' in body) {
          await new Promise<void>((resolve) => (failPictures = resolve));
          return HttpResponse.json({ message: 'nope' }, { status: 500 });
        }
        stored = { ...stored, ...body };
        return HttpResponse.json(stored);
      }),
    );
    const view = renderHook(() => ({ privacy: usePrivacySettings(), replay: useReplayVoiceSetting() }), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });
    await waitFor(() => expect(view.result.current.replay.supported).toBe(true));
    act(() => view.result.current.privacy.setLoadRemoteContent(false));
    act(() => view.result.current.replay.setKeepOut(true));
    await waitFor(() => expect(view.result.current.replay.saving).toBe(false));
    act(() => failPictures());
    await waitFor(() => expect(view.result.current.privacy.loadRemoteContent).toBe(true));
    expect(view.result.current.replay.keepOut).toBe(true);
  });
});
