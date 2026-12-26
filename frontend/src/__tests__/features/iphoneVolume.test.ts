/** Deafen and per-person volume where a page cannot set an element's volume (iPhone, iPad). */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  createAudioBoostManager,
  elementVolumeWorks,
  type BoostableAudioTrack,
} from '../../features/voice/audioBoostManager';

class FakeContext {
  static last: FakeContext | null = null;
  static startState = 'running';
  state = FakeContext.startState;
  onstatechange: (() => void) | null = null;
  destination = {};
  gains: { value: number }[] = [];
  resume = vi.fn(() => Promise.resolve());
  close = vi.fn(() => Promise.resolve());
  createMediaStreamSource = () => ({ connect: vi.fn(), disconnect: vi.fn() });
  createGain = () => {
    const node = { connect: vi.fn(), disconnect: vi.fn(), gain: { value: 1 } };
    this.gains.push(node.gain);
    return node;
  };
  constructor() {
    FakeContext.last = this;
  }
}

function fakeTrack() {
  const element = document.createElement('audio');
  const track = {
    setVolume: vi.fn(),
    mediaStream: {} as MediaStream,
    mediaStreamTrack: { enabled: true } as MediaStreamTrack,
    attachedElements: [element],
  } satisfies BoostableAudioTrack;
  return { track, element };
}

/** An element whose volume stays 1 whatever is written, as on iOS. */
function ignoreElementVolume() {
  vi.spyOn(HTMLMediaElement.prototype, 'volume', 'get').mockReturnValue(1);
}

beforeEach(() => {
  FakeContext.startState = 'running';
  FakeContext.last = null;
  vi.stubGlobal('AudioContext', FakeContext);
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('deafen', () => {
  it('disables the track itself, so volume being ignored does not matter', () => {
    const manager = createAudioBoostManager();
    const { track } = fakeTrack();
    manager.setDeafened(true);
    // Someone who joins (or comes back after a reconnect) while deafened.
    manager.applyVolume(track, 'a:microphone', 100);
    expect(track.mediaStreamTrack.enabled).toBe(false);
    manager.setDeafened(false);
    manager.applyVolume(track, 'a:microphone', 100);
    expect(track.mediaStreamTrack.enabled).toBe(true);
  });
});

describe('elementVolumeWorks', () => {
  it('asks an element rather than the browser name', () => {
    expect(elementVolumeWorks()).toBe(true);
    ignoreElementVolume();
    expect(elementVolumeWorks()).toBe(false);
  });
});

describe('volume where the element ignores it', () => {
  beforeEach(ignoreElementVolume);

  it.each([20, 150])('%i%% goes through a GainNode with the element muted', (percent) => {
    const manager = createAudioBoostManager();
    const { track, element } = fakeTrack();
    manager.applyVolume(track, 'a:microphone', percent);
    expect(FakeContext.last?.gains[0].value).toBe(percent / 100);
    expect(element.muted).toBe(true);
  });

  it('0% mutes the element, and 100% unmutes it with no GainNode left', () => {
    const manager = createAudioBoostManager();
    const { track, element } = fakeTrack();
    manager.applyVolume(track, 'a:microphone', 0);
    expect(element.muted).toBe(true);
    manager.applyVolume(track, 'a:microphone', 100);
    expect(element.muted).toBe(false);
    expect(manager.hasBoost('a:microphone')).toBe(false);
  });

  it('keeps the element audible until the context runs', () => {
    FakeContext.startState = 'suspended';
    const manager = createAudioBoostManager();
    const { track, element } = fakeTrack();
    manager.applyVolume(track, 'a:microphone', 50);
    expect(element.muted).toBe(false);
    FakeContext.last!.state = 'running';
    FakeContext.last!.onstatechange!();
    expect(element.muted).toBe(true);
    manager.reset();
  });
});

describe('volume where the element has one', () => {
  it('stays on the element below 100%, unmuted, with no context', () => {
    const manager = createAudioBoostManager();
    const { track, element } = fakeTrack();
    manager.applyVolume(track, 'a:microphone', 20);
    expect(track.setVolume).toHaveBeenCalledWith(0.2);
    expect(element.muted).toBe(false);
    expect(FakeContext.last).toBeNull();
  });
});
