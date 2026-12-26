import { beforeEach, describe, expect, it } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { keepCallViewFor, readCallView, saveCallView } from '../../data/callViewStore';
import { startView } from '../../data/callLayout';
import { dmPlaceKey } from '../../data/callPlace';
import { VoiceProvider } from '../../contexts/VoiceProvider';
import { VoiceActionType, VoiceSessionType, useVoiceDispatch } from '../../contexts/VoiceContext';

const saved = { view: startView('spotlight'), dismissed: new Set(['a:screen']) };

beforeEach(() => keepCallViewFor(null));

const inCall = (extra: object) => {
  const { result } = renderHook(() => useVoiceDispatch(), {
    wrapper: ({ children }) => (
      <VoiceProvider initialState={{ isConnected: true, ...extra }}>{children}</VoiceProvider>
    ),
  });
  return () => act(() => result.current.dispatch({ type: VoiceActionType.SetDisconnected }));
};

describe('the call view lasts as long as the call', () => {
  it('a channel call: kept while in it, dropped when it ends', () => {
    saveCallView('vc-1', saved);
    const end = inCall({ contextType: VoiceSessionType.Channel, currentChannelId: 'vc-1' });
    expect(readCallView('vc-1')).toMatchObject(saved);
    end();
    expect(readCallView('vc-1')).toBeNull();
  });

  it('a DM call: kept by its own key', () => {
    saveCallView(dmPlaceKey('dm-1'), saved);
    const end = inCall({ contextType: VoiceSessionType.Dm, currentDmGroupId: 'dm-1' });
    expect(readCallView(dmPlaceKey('dm-1'))).toMatchObject(saved);
    end();
    expect(readCallView(dmPlaceKey('dm-1'))).toBeNull();
  });

  it('another call does not get it', () => {
    saveCallView('vc-1', saved);
    inCall({ contextType: VoiceSessionType.Channel, currentChannelId: 'vc-2' });
    expect(readCallView('vc-1')).toBeNull();
  });
});
