import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render } from '@testing-library/react';
import { RoomProvider } from '../../contexts/RoomContext';
import { isUpdateDeferred, setUpdateDeferred } from '../../utils/swUpdate';

const state = { currentChannelId: null as string | null, currentDmGroupId: null as string | null, isConnected: false, isConnecting: false };

vi.mock('../../contexts/VoiceContext', () => ({
  useVoiceDispatch: () => ({ dispatch: vi.fn(), stateRef: { current: state } }),
}));
vi.mock('../../config/env', () => ({ getApiBaseUrl: () => 'http://api.test/api' }));
vi.mock('../../utils/tokenService', () => ({ getAccessToken: () => 'tok' }));

describe('RoomProvider unload', () => {
  const fetchMock = vi.fn().mockResolvedValue(new Response(null, { status: 201 }));

  beforeEach(() => {
    fetchMock.mockClear();
    vi.stubGlobal('fetch', fetchMock);
    state.currentChannelId = null;
    state.currentDmGroupId = null;
  });
  afterEach(() => vi.unstubAllGlobals());

  it('POSTs the channel leave route (a DELETE is a 404) with keepalive', () => {
    state.currentChannelId = 'chan-1';
    render(<RoomProvider><div /></RoomProvider>);
    window.dispatchEvent(new Event('beforeunload'));
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe('http://api.test/api/channels/chan-1/voice-presence/leave');
    expect(init).toMatchObject({ method: 'POST', keepalive: true });
  });

  it('sends nothing in a DM call: there is no DM leave route, so any request is a 404', () => {
    state.currentDmGroupId = 'dm-1';
    render(<RoomProvider><div /></RoomProvider>);
    window.dispatchEvent(new Event('beforeunload'));
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('sends nothing when not in a channel', () => {
    render(<RoomProvider><div /></RoomProvider>);
    window.dispatchEvent(new Event('beforeunload'));
    expect(fetchMock).not.toHaveBeenCalled();
  });
});

describe('RoomProvider unmount', () => {
  it('stops holding web updates back: a session that ended in a call is in no call', () => {
    const view = render(<RoomProvider><div /></RoomProvider>);
    setUpdateDeferred(true);
    view.unmount();
    expect(isUpdateDeferred()).toBe(false);
  });
});
