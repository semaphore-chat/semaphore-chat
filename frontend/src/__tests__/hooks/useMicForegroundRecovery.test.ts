/**
 * On livekit-client's own Room and LocalAudioTrack, so that its restart, its mute and what it does when a track
 * ends are the real ones. Only the media track and getUserMedia are faked.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { LocalAudioTrack, Room, Track } from 'livekit-client';
import {
  MIC_OFF_AFTER_RETURN_MESSAGE,
  MIC_RESTARTED_MESSAGE,
  MIC_RESTART_FAILED_MESSAGE,
  useMicForegroundRecovery,
} from '../../hooks/useMicForegroundRecovery';
import { noteMicIntent, setCallMicMuted } from '../../features/voice/callMic';

const notice = vi.hoisted(() => vi.fn());
vi.mock('../../contexts/noticeChannel', () => ({ showNotice: notice }));

class FakeMediaTrack extends EventTarget {
  kind = 'audio';
  id = Math.random().toString();
  enabled = true;
  muted = false;
  readyState = 'live';
  label = '';
  stop = () => {
    this.readyState = 'ended';
  };
  getConstraints = () => ({});
  getSettings = () => ({ deviceId: 'd' });
  applyConstraints = async () => undefined;
  /** The system takes the device away: unlike stop(), this is an event. */
  interrupt() {
    this.readyState = 'ended';
    this.dispatchEvent(new Event('ended'));
  }
}

class FakeStream {
  constructor(private tracks: unknown[] = []) {}
  getTracks = () => this.tracks;
  getAudioTracks = () => this.tracks;
  addTrack = (track: unknown) => this.tracks.push(track);
  removeTrack = () => undefined;
  addEventListener = () => undefined;
  removeEventListener = () => undefined;
}

const open = vi.fn<() => Promise<FakeStream>>();
let opened: FakeMediaTrack[] = [];
let visibility: DocumentVisibilityState = 'visible';

beforeEach(() => {
  vi.useFakeTimers();
  notice.mockClear();
  setCallMicMuted(false);
  opened = [];
  open.mockReset().mockImplementation(async () => {
    const fresh = new FakeMediaTrack();
    opened.push(fresh);
    return new FakeStream([fresh]);
  });
  vi.stubGlobal('MediaStream', FakeStream);
  vi.stubGlobal('MediaStreamTrack', FakeMediaTrack);
  Object.defineProperty(navigator, 'mediaDevices', {
    configurable: true,
    value: { getUserMedia: open, addEventListener() {}, removeEventListener() {}, enumerateDevices: async () => [] },
  });
  visibility = 'visible';
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => visibility);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  setCallMicMuted(false);
});

const wishes = { isDeafened: false, isServerMuted: false, isPushToTalk: false };

function call() {
  const device = new FakeMediaTrack();
  const track = new LocalAudioTrack(device as unknown as MediaStreamTrack, undefined, false);
  track.source = Track.Source.Microphone;
  const publication = {
    track: track as LocalAudioTrack | undefined,
    get isMuted() {
      return track.isMuted;
    },
  };
  const room = new Room();
  room.localParticipant.getTrackPublication = () => (publication.track ? (publication as never) : undefined);
  /** What LiveKit does when a published mic ends. */
  const liveKitHandlesEnd = () =>
    (room.localParticipant as unknown as { handleTrackEnded(t: LocalAudioTrack): Promise<void> }).handleTrackEnded(track);
  return { room, track, device, publication, liveKitHandlesEnd };
}

const wait = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));
async function show(state: DocumentVisibilityState) {
  visibility = state;
  await act(async () => void document.dispatchEvent(new Event('visibilitychange')));
}
const mount = (room: Room, with_: Partial<typeof wishes> = {}) =>
  renderHook((props) => useMicForegroundRecovery(room, props), { initialProps: { ...wishes, ...with_ } });
async function leaveAndReturn(meanwhile?: () => void | Promise<unknown>) {
  await show('hidden');
  await meanwhile?.();
  await show('visible');
}

describe('a microphone that was working when the app was left', () => {
  it('is restarted when the system muted it, a second after the return, and says so once', async () => {
    const { room, device } = call();
    mount(room);
    await leaveAndReturn(() => void (device.muted = true));
    await wait(500);
    expect(open).not.toHaveBeenCalled();
    await act(async () => void window.dispatchEvent(new Event('pageshow')));
    await wait(2000);
    expect(open).toHaveBeenCalledTimes(1);
    expect(notice.mock.calls).toEqual([[MIC_RESTARTED_MESSAGE, 'info']]);
  });

  it('is left alone when it works again by then', async () => {
    const { room, device } = call();
    mount(room);
    await leaveAndReturn(() => void (device.muted = true));
    device.muted = false;
    await wait(2000);
    expect(open).not.toHaveBeenCalled();
    expect(notice).not.toHaveBeenCalled();
  });

  it('says what to do when the restart fails', async () => {
    const { room, device } = call();
    open.mockRejectedValue(new Error('busy'));
    mount(room);
    await leaveAndReturn(() => void (device.muted = true));
    await wait(2000);
    expect(notice.mock.calls).toEqual([[MIC_RESTART_FAILED_MESSAGE, 'warning']]);
  });

  it('is not opened twice when LiveKit is restarting it already', async () => {
    const { room, device, liveKitHandlesEnd } = call();
    let arrive!: (stream: FakeStream) => void;
    open.mockReturnValueOnce(new Promise((resolve) => (arrive = resolve)));
    mount(room);
    await leaveAndReturn(() => {
      device.interrupt();
      void liveKitHandlesEnd();
    });
    await wait(1500);
    await act(async () => arrive(new FakeStream([new FakeMediaTrack()])));
    await wait(10_000);
    expect(open).toHaveBeenCalledTimes(1);
    expect(notice).not.toHaveBeenCalled();
  });

  it('is announced as off when LiveKit could not restart it and muted it', async () => {
    const { room, track, device, liveKitHandlesEnd } = call();
    open.mockRejectedValue(new DOMException('no', 'NotAllowedError'));
    mount(room);
    await leaveAndReturn(async () => {
      device.interrupt();
      await liveKitHandlesEnd();
    });
    // What the room's mute events record.
    setCallMicMuted(true);
    await wait(2000);
    expect(track.isMuted).toBe(true);
    expect(notice.mock.calls).toEqual([[MIC_OFF_AFTER_RETURN_MESSAGE, 'warning']]);
  });
});

describe('a microphone that is left alone', () => {
  it('was already muted in the browser when the app was left', async () => {
    const { room, device } = call();
    mount(room);
    device.muted = true;
    await leaveAndReturn();
    await wait(2000);
    expect(open).not.toHaveBeenCalled();
    expect(notice).not.toHaveBeenCalled();
  });

  it.each([
    ['muted by the person', async (c: ReturnType<typeof call>) => void (await c.track.mute())],
    ['turned off by the person', (c: ReturnType<typeof call>) => noteMicIntent(c.room, false)],
    ['left', (c: ReturnType<typeof call>) => void (c.publication.track = undefined)],
  ])('is %s after the return', async (_name, change) => {
    const c = call();
    mount(c.room);
    await leaveAndReturn(() => void (c.device.muted = true));
    await change(c);
    await wait(2000);
    expect(open).not.toHaveBeenCalled();
    expect(notice).not.toHaveBeenCalled();
  });

  it.each([{ isDeafened: true }, { isServerMuted: true }, { isPushToTalk: true }])('has %o', async (with_) => {
    const { room, device } = call();
    const hook = mount(room);
    await leaveAndReturn(() => void (device.muted = true));
    hook.rerender({ ...wishes, ...with_ });
    await wait(2000);
    expect(open).not.toHaveBeenCalled();
    expect(notice).not.toHaveBeenCalled();
  });
});

describe('changes while the device is opening', () => {
  async function restarting(meanwhile: (c: ReturnType<typeof call>, hook: ReturnType<typeof mount>) => unknown) {
    const c = call();
    let arrive!: (stream: FakeStream) => void;
    open.mockReturnValue(new Promise((resolve) => (arrive = resolve)));
    const hook = mount(c.room);
    await leaveAndReturn(() => void (c.device.muted = true));
    await wait(1500);
    expect(open).toHaveBeenCalledTimes(1);
    await act(async () => void (await meanwhile(c, hook)));
    const fresh = new FakeMediaTrack();
    await act(async () => arrive(new FakeStream([fresh])));
    await wait(100);
    return fresh;
  }

  it('mute: no notice, and the device is closed', async () => {
    const fresh = await restarting(async (c) => {
      await c.track.mute();
      setCallMicMuted(true);
    });
    expect(fresh.readyState).toBe('ended');
    expect(notice).not.toHaveBeenCalled();
  });

  it('leaving the call: no notice, and the device is closed', async () => {
    const fresh = await restarting((c, hook) => {
      c.track.stop();
      c.publication.track = undefined;
      hook.unmount();
    });
    expect(fresh.readyState).toBe('ended');
    expect(notice).not.toHaveBeenCalled();
  });
});
