/**
 * Who is heard, and how loud, on livekit-client's own Room, participants, publications and tracks, where a page
 * cannot set an element's volume (iPhone, iPad). Only what jsdom lacks is faked: the media track and Web Audio.
 */
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderHook } from '@testing-library/react';
import { ConnectionState, RemoteParticipant, Room, RoomEvent, Track } from 'livekit-client';
import { useDeafenEffect } from '../../hooks/useDeafenEffect';
import { useRemoteVolumeEffect } from '../../hooks/useRemoteVolumeEffect';
import { audioBoostManager } from '../../features/voice/audioBoostManager';

const call = vi.hoisted(() => ({ room: null as unknown, deafened: false }));
vi.mock('../../hooks/useRoom', () => ({ useRoom: () => ({ room: call.room }) }));
vi.mock('../../contexts/VoiceContext', async (original) => ({
  ...(await original<object>()),
  useVoice: () => ({ isDeafened: call.deafened }),
}));

class FakeContext {
  state = 'running';
  onstatechange: (() => void) | null = null;
  destination = {};
  resume = async () => undefined;
  close = async () => undefined;
  createMediaStreamSource = () => ({ connect() {}, disconnect() {} });
  createGain = () => ({ connect() {}, disconnect() {}, gain: { value: 1 } });
}

class FakeMediaTrack extends EventTarget {
  kind = 'audio';
  id = Math.random().toString();
  enabled = true;
  muted = false;
  readyState = 'live';
  stop() {}
}

class FakeStream {
  constructor(private tracks: unknown[] = []) {}
  getTracks = () => this.tracks;
  getAudioTracks = () => this.tracks;
  getVideoTracks = () => [];
  addTrack = (track: unknown) => this.tracks.push(track);
  removeTrack = () => undefined;
  addEventListener = () => undefined;
  removeEventListener = () => undefined;
}

beforeAll(() => {
  // The manager asks once, so this holds for the whole file.
  vi.spyOn(HTMLMediaElement.prototype, 'volume', 'get').mockReturnValue(1);
});
beforeEach(() => {
  call.deafened = false;
  vi.stubGlobal('AudioContext', FakeContext);
  vi.stubGlobal('MediaStream', FakeStream);
  vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
  localStorage.clear();
});
afterEach(() => {
  audioBoostManager.reset();
  audioBoostManager.setDeafened(false);
  vi.unstubAllGlobals();
});

let serial = 0;

/** Room events are only passed on while it is connected. */
function connectedRoom() {
  const room = new Room();
  room.state = ConnectionState.Connected;
  return room;
}

function join(room: Room, identity: string) {
  const sid = `TR_${++serial}`;
  const info = {
    sid: `PA_${serial}`,
    identity,
    name: identity,
    metadata: '',
    attributes: {},
    version: 1,
    dataTracks: [],
    tracks: [{ sid, type: 0, source: 2, name: 'mic', muted: false, mimeType: 'audio/opus', audioFeatures: [] }],
  };
  const internals = room as unknown as { getOrCreateParticipant(identity: string, info: unknown): RemoteParticipant };
  const participant = internals.getOrCreateParticipant(identity, info);
  const media = new FakeMediaTrack();
  participant.addSubscribedMediaTrack(
    media as unknown as MediaStreamTrack,
    sid,
    new FakeStream([media]) as unknown as MediaStream,
    {} as RTCRtpReceiver,
  );
  const publication = participant.getTrackPublication(Track.Source.Microphone)!;
  const track = publication.audioTrack!;
  const element = document.createElement('audio');
  track.attach(element);
  /** The person's own mute or unmute, as the server tells it. */
  const serverMute = (muted: boolean) =>
    (publication as unknown as { updateInfo(i: unknown): void }).updateInfo({ ...info.tracks[0], muted });
  return { media, element, serverMute, track };
}

function mount(room: Room) {
  call.room = room;
  return renderHook(() => {
    useDeafenEffect();
    useRemoteVolumeEffect();
  });
}

const store = (identity: string, percent: number) => localStorage.setItem(`voiceUserVolume:${identity}`, String(percent / 100));
/** LiveKit dispatches volumechange in a task of its own. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 10));
const heard = (person: { media: FakeMediaTrack; element: HTMLMediaElement }) => person.media.enabled;

describe('deafened', () => {
  it('stays silent when someone mutes and unmutes', () => {
    const room = connectedRoom();
    const a = join(room, 'a');
    call.deafened = true;
    mount(room);
    expect(heard(a)).toBe(false);
    a.serverMute(true);
    a.serverMute(false);
    expect(heard(a)).toBe(false);
  });

  it('covers someone who arrives afterwards', () => {
    const room = connectedRoom();
    call.deafened = true;
    mount(room);
    const a = join(room, 'a');
    expect(heard(a)).toBe(false);
  });

  it('brings back exactly the people who should be heard', () => {
    const room = connectedRoom();
    const [a, b] = [join(room, 'a'), join(room, 'b')];
    store('b', 0);
    call.deafened = true;
    const hook = mount(room);
    a.serverMute(true);
    a.serverMute(false);
    call.deafened = false;
    hook.rerender();
    expect(heard(a)).toBe(true);
    expect(heard(b)).toBe(false);
  });
});

describe('volume, after startAudio() has unmuted every element', () => {
  it.each([0, 20, 150])('keeps the element muted at %i%%', async (percent) => {
    const room = connectedRoom();
    const a = join(room, 'a');
    store('a', percent);
    mount(room);
    await settle();
    expect(a.element.muted).toBe(true);
    await room.startAudio();
    await settle();
    expect(a.element.muted).toBe(true);
    expect(heard(a)).toBe(percent > 0);
  });

  it('leaves someone at 100% audible', async () => {
    const room = connectedRoom();
    const a = join(room, 'a');
    mount(room);
    await room.startAudio();
    await settle();
    expect(a.element.muted).toBe(false);
    expect(heard(a)).toBe(true);
  });
});

describe('volume, after the sender unmutes', () => {
  it('stays off for someone muted for me', () => {
    const room = connectedRoom();
    const a = join(room, 'a');
    store('a', 0);
    mount(room);
    a.serverMute(true);
    a.serverMute(false);
    expect(heard(a)).toBe(false);
  });
});

it('puts the volumes back after a reconnect', () => {
  const room = connectedRoom();
  const a = join(room, 'a');
  call.deafened = true;
  mount(room);
  a.media.enabled = true;
  room.emit(RoomEvent.Reconnected);
  expect(heard(a)).toBe(false);
});
