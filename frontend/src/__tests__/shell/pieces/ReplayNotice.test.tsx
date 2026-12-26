/**
 * "Mike's replay includes voices": the notice over the real data layer (presence over MSW, the socket handlers
 * writing its cache) with a fake voice state. Once per person per call, dismissible, said once to screen readers,
 * in channel and DM calls.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor } from '@testing-library/react';
import { QueryClientProvider, type QueryClient } from '@tanstack/react-query';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { VoiceSessionType, VoiceStateContext, type VoiceState } from '../../../contexts/VoiceContext';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me' } }) }));
const announce = vi.fn();
vi.mock('../../../kit', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../kit')>()),
  useAnnounce: () => announce,
}));

import { ReplayNotice, ReplayNoticeHost } from '../../../shell/lounge/pieces/call/ReplayNotice';
import { resetReplayNotice } from '../../../data/replayNotice';
import {
  handleDmVoiceUserUpdated,
  handleVoiceUserJoined,
  handleVoiceUserUpdated,
} from '../../../socket-hub/handlers/voiceHandlers';
import { renderWithKit } from '../../test-utils/renderWithKit';
import { createTestQueryClient } from '../../test-utils';

const person = (id: string, name: string, recordsVoices = false) => ({
  id,
  username: name.toLowerCase(),
  displayName: name,
  avatarUrl: null,
  joinedAt: '2026-12-26T10:00:00.000Z',
  isDeafened: false,
  isServerMuted: false,
  recordsVoices,
});

const NONE = { currentChannelId: null, currentDmGroupId: null, contextType: null } as unknown as VoiceState;
const inChannel = (id: string, extra: Partial<VoiceState> = {}) =>
  ({ ...NONE, contextType: VoiceSessionType.Channel, currentChannelId: id, ...extra }) as VoiceState;
const inDm = (id: string) => ({ ...NONE, contextType: VoiceSessionType.Dm, currentDmGroupId: id }) as VoiceState;

let users: Record<string, ReturnType<typeof person>[]> = {};
let location = '';
function Probe(): null {
  location = useLocation().pathname;
  return null;
}

function setup(initial: VoiceState) {
  const queryClient: QueryClient = createTestQueryClient();
  const tree = (state: VoiceState, shown = true) => (
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <VoiceStateContext.Provider value={state}>
          <ReplayNoticeHost />
          {shown && <ReplayNotice />}
          <div>
            <button>elsewhere</button>
          </div>
          <Probe />
        </VoiceStateContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>
  );
  const view = renderWithKit(tree(initial));
  return {
    ...view,
    queryClient,
    go: (state: VoiceState, shown?: boolean) => view.rerender(tree(state, shown)),
  };
}

const notice = () => screen.queryByTestId('lounge-replay-notice');
const update = (queryClient: QueryClient, channelId: string, user: ReturnType<typeof person>) =>
  act(() => {
    handleVoiceUserUpdated({ channelId, userId: user.id, user } as never, queryClient);
  });

beforeEach(() => {
  resetReplayNotice();
  announce.mockClear();
  users = {};
  server.use(
    http.get('http://localhost:3000/api/channels/:id/voice-presence', ({ params }) => {
      const list = users[String(params.id)] ?? [];
      return HttpResponse.json({ channelId: params.id, users: list, count: list.length });
    }),
    http.get('http://localhost:3000/api/dm-groups/:id/voice-presence', ({ params }) => {
      const list = users[String(params.id)] ?? [];
      return HttpResponse.json({ dmGroupId: params.id, users: list, count: list.length });
    }),
  );
});
afterEach(() => resetReplayNotice());

describe('the replay notice', () => {
  it('names the person, takes no focus, and is announced once', async () => {
    users.c1 = [person('me', 'Me'), person('u1', 'Mike', true)];
    setup(inChannel('c1'));
    expect(await screen.findByText("Mike's replay includes voices")).toBeInTheDocument();
    expect(document.activeElement).toBe(document.body);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(announce.mock.calls).toEqual([["Mike's replay includes voices"]]);
  });

  it('says nothing about your own replay, or when nobody records', async () => {
    users.c1 = [person('me', 'Me', true), person('u1', 'Mike')];
    const { queryClient } = setup(inChannel('c1'));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(notice()).toBeNull();
    expect(announce).not.toHaveBeenCalled();
  });

  it('shows somebody who joins later, and two people a line each', async () => {
    users.c1 = [person('u1', 'Mike', true)];
    const { queryClient } = setup(inChannel('c1'));
    await screen.findByText("Mike's replay includes voices");
    act(() => {
      handleVoiceUserJoined({ channelId: 'c1', user: person('u2', 'Ana', true) } as never, queryClient);
    });
    expect(await screen.findByText("Ana's replay includes voices")).toBeInTheDocument();
    expect(screen.getByText("Mike's replay includes voices")).toBeInTheDocument();
    expect(announce).toHaveBeenLastCalledWith("Ana's replay includes voices");
  });

  it('stays dismissed for that person in this call, off and on again included; a new person still shows', async () => {
    users.c1 = [person('u1', 'Mike', true)];
    const { user, queryClient } = setup(inChannel('c1'));
    await screen.findByText("Mike's replay includes voices");
    await user.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(notice()).toBeNull();
    update(queryClient, 'c1', person('u1', 'Mike', false));
    update(queryClient, 'c1', person('u1', 'Mike', true));
    expect(notice()).toBeNull();
    act(() => {
      handleVoiceUserJoined({ channelId: 'c1', user: person('u2', 'Ana', true) } as never, queryClient);
    });
    expect(await screen.findByText("Ana's replay includes voices")).toBeInTheDocument();
    expect(screen.queryByText("Mike's replay includes voices")).toBeNull();
    expect(announce).toHaveBeenCalledTimes(2);
  });

  it('a reconnect, or the screen going away and back, does not repeat it', async () => {
    users.c1 = [person('u1', 'Mike', true)];
    const { user, go } = setup(inChannel('c1'));
    await screen.findByText("Mike's replay includes voices");
    await user.click(screen.getByRole('button', { name: 'Dismiss' }));
    go(inChannel('c1', { isConnecting: true, reconnect: { attempt: 1 } } as never));
    go(inChannel('c1'), false);
    go(inChannel('c1'));
    expect(notice()).toBeNull();
    expect(announce).toHaveBeenCalledTimes(1);
  });

  it('shows again after leaving and joining again', async () => {
    users.c1 = [person('u1', 'Mike', true)];
    const { user, go } = setup(inChannel('c1'));
    await screen.findByText("Mike's replay includes voices");
    await user.click(screen.getByRole('button', { name: 'Dismiss' }));
    go(NONE);
    expect(notice()).toBeNull();
    go(inChannel('c1'));
    expect(await screen.findByText("Mike's replay includes voices")).toBeInTheDocument();
    expect(announce).toHaveBeenCalledTimes(2);
  });

  it("works in a DM call, and follows the DM's presence events", async () => {
    users.d1 = [person('u1', 'Mike')];
    const { queryClient } = setup(inDm('d1'));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(notice()).toBeNull();
    act(() => {
      handleDmVoiceUserUpdated({ dmGroupId: 'd1', userId: 'u1', user: person('u1', 'Mike', true) } as never, queryClient);
    });
    expect(await screen.findByText("Mike's replay includes voices")).toBeInTheDocument();
  });

  it('after Dismiss, focus goes to the control after the notice, only when it was in the notice', async () => {
    users.c1 = [person('u1', 'Mike', true)];
    const { user } = setup(inChannel('c1'));
    await user.click(await screen.findByRole('button', { name: 'Dismiss' }));
    expect(screen.getByRole('button', { name: 'elsewhere' })).toHaveFocus();
  });

  it('leaves the focus alone when it was not in the notice', async () => {
    users.c1 = [person('u1', 'Mike', true)];
    setup(inChannel('c1'));
    const dismiss = await screen.findByRole('button', { name: 'Dismiss' });
    act(() => dismiss.click());
    expect(notice()).toBeNull();
    expect(document.activeElement).toBe(document.body);
  });

  it('its Settings link opens Privacy', async () => {
    users.c1 = [person('u1', 'Mike', true)];
    const { user } = setup(inChannel('c1'));
    await user.click(await screen.findByRole('button', { name: 'Settings' }));
    expect(location).toBe('/settings/privacy');
  });
});
