import { describe, it, expect } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import {
  useVoice,
  useVoiceDispatch,
  VoiceActionType,
} from '../../contexts/VoiceContext';
import { VoiceProvider } from '../../contexts/VoiceProvider';

describe('connectingDmGroupId', () => {
  const dmPayload = { dmGroupId: 'dm-1', dmGroupName: 'Alice' };
  const useBoth = () => ({ state: useVoice(), ...useVoiceDispatch() });
  const wrapper = ({ children }: { children: React.ReactNode }) => <VoiceProvider>{children}</VoiceProvider>;

  it('records the DM group of a join in flight until it connects or disconnects', () => {
    const { result } = renderHook(useBoth, { wrapper });

    act(() => result.current.dispatch({ type: VoiceActionType.SetConnecting, payload: true, dmGroupId: 'dm-1' }));
    expect(result.current.state.isConnecting).toBe(true);
    expect(result.current.state.connectingDmGroupId).toBe('dm-1');
    expect(result.current.state.connectingChannelId).toBeNull();

    act(() => result.current.dispatch({ type: VoiceActionType.SetDmConnected, payload: dmPayload }));
    expect(result.current.state.connectingDmGroupId).toBeNull();

    act(() => result.current.dispatch({ type: VoiceActionType.SetConnecting, payload: true, dmGroupId: 'dm-1' }));
    act(() => result.current.dispatch({ type: VoiceActionType.SetDisconnected }));
    expect(result.current.state.connectingDmGroupId).toBeNull();
  });

  it('a channel join records no connecting DM group', () => {
    const { result } = renderHook(useBoth, { wrapper });

    act(() => result.current.dispatch({ type: VoiceActionType.SetConnecting, payload: true, channelId: 'ch-1' }));
    expect(result.current.state.connectingDmGroupId).toBeNull();
  });

  it('clears it on a connection error and a stopped connection', () => {
    const { result } = renderHook(useBoth, { wrapper });
    const start = () =>
      act(() => result.current.dispatch({ type: VoiceActionType.SetConnecting, payload: true, dmGroupId: 'dm-1' }));

    start();
    act(() => result.current.dispatch({ type: VoiceActionType.SetConnectionError, payload: 'offline' }));
    expect(result.current.state.connectingDmGroupId).toBeNull();

    start();
    act(() => result.current.dispatch({ type: VoiceActionType.SetConnecting, payload: false }));
    expect(result.current.state.connectingDmGroupId).toBeNull();
  });
});

describe('connectingChannelId', () => {
  const channelPayload = {
    channelId: 'ch-1',
    channelName: 'General',
    communityId: 'c1',
    isPrivate: false,
    createdAt: '2026-01-01T00:00:00.000Z',
  };
  const useBoth = () => ({ state: useVoice(), ...useVoiceDispatch() });
  const wrapper = ({ children }: { children: React.ReactNode }) => <VoiceProvider>{children}</VoiceProvider>;

  it('records the channel of a join in flight until it connects', () => {
    const { result } = renderHook(useBoth, { wrapper });

    act(() => result.current.dispatch({ type: VoiceActionType.SetConnecting, payload: true, channelId: 'ch-1' }));
    expect(result.current.state.connectingChannelId).toBe('ch-1');

    act(() => result.current.dispatch({ type: VoiceActionType.SetConnected, payload: channelPayload }));
    expect(result.current.state.connectingChannelId).toBeNull();
  });

  it('a DM join records no connecting channel', () => {
    const { result } = renderHook(useBoth, { wrapper });

    act(() => result.current.dispatch({ type: VoiceActionType.SetConnecting, payload: true }));
    expect(result.current.state.connectingChannelId).toBeNull();
  });

  it('clears it on a connection error, a disconnect and a stopped connection', () => {
    const { result } = renderHook(useBoth, { wrapper });
    const start = () =>
      act(() => result.current.dispatch({ type: VoiceActionType.SetConnecting, payload: true, channelId: 'ch-1' }));

    start();
    act(() => result.current.dispatch({ type: VoiceActionType.SetConnectionError, payload: 'offline' }));
    expect(result.current.state.connectingChannelId).toBeNull();

    start();
    act(() => result.current.dispatch({ type: VoiceActionType.SetDisconnected }));
    expect(result.current.state.connectingChannelId).toBeNull();

    start();
    act(() => result.current.dispatch({ type: VoiceActionType.SetConnecting, payload: false }));
    expect(result.current.state.connectingChannelId).toBeNull();
  });
});
