import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import {
  RESUME_WAIT_MS,
  SoundEventPlayer,
} from '../../features/voice/soundEventPlayer';
import { fetchWithSession } from '../../utils/authenticatedFetch';

vi.mock('../../utils/authenticatedFetch', () => ({ fetchWithSession: vi.fn() }));

const gains: { gain: { value: number }; connect: () => void; disconnect: () => void }[] = [];
const sources: { start: ReturnType<typeof vi.fn>; stop: ReturnType<typeof vi.fn> }[] = [];
let context: MockContext;
let initialState = 'running';

class MockContext {
  state = initialState;
  sinkId = '';
  destination = {};
  setSinkId = vi.fn((id: string) => {
    this.sinkId = id;
    return Promise.resolve();
  });
  resume = vi.fn(() => new Promise<void>(() => undefined));
  close = vi.fn(() => Promise.resolve());
  constructor() {
    // eslint-disable-next-line @typescript-eslint/no-this-alias -- the test reads the instance the player made
    context = this;
  }
  createGain() {
    const node = { gain: { value: 1 }, connect: vi.fn(), disconnect: vi.fn() };
    gains.push(node);
    return node;
  }
  createAnalyser() {
    return { fftSize: 4, getFloatTimeDomainData: vi.fn(), connect: vi.fn() };
  }
  createMediaStreamDestination() {
    return { stream: {} };
  }
  createBufferSource() {
    const source = { buffer: null, connect: vi.fn(), start: vi.fn(), stop: vi.fn(), onended: null };
    sources.push(source);
    return source;
  }
  decodeAudioData() {
    return Promise.resolve({ length: 10, numberOfChannels: 1 } as AudioBuffer);
  }
}

let player: SoundEventPlayer;
const fetchMock = vi.mocked(fetchWithSession);

beforeEach(() => {
  initialState = 'running';
  gains.length = 0;
  sources.length = 0;
  fetchMock.mockReset();
  fetchMock.mockImplementation(() => Promise.resolve(new Response(new ArrayBuffer(8))));
  vi.stubGlobal('AudioContext', MockContext);
  player = new SoundEventPlayer();
});

afterEach(() => {
  player.dispose();
  vi.unstubAllGlobals();
});

describe('soundEventPlayer', () => {
  it('shares one fetch between two requests and keeps the decoded clip', async () => {
    await Promise.all([player.load('a'), player.load('a')]);
    await player.load('a');
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it('rejects a file that fails to fetch, and tries again next time', async () => {
    fetchMock.mockResolvedValueOnce(new Response('', { status: 500 }));
    await expect(player.load('a')).rejects.toThrow('500');
    await expect(player.load('a')).resolves.toBeDefined();
  });

  it('plays sounds side by side, and stops one without the others', async () => {
    const clip = await player.load('a');
    player.start('one', clip, 0.5, vi.fn());
    player.start('two', clip, 1, vi.fn());
    player.stop('one');
    expect(sources[0].stop).toHaveBeenCalled();
    expect(sources[1].stop).not.toHaveBeenCalled();
  });

  it('master gain is the overall volume, and 0 while deafened', async () => {
    player.setOutput(40, false);
    await player.load('a');
    const master = gains[0];
    expect(master.gain.value).toBe(0.4);
    player.setOutput(40, true);
    expect(master.gain.value).toBe(0);
    player.setOutput(40, false);
    expect(master.gain.value).toBe(0.4);
  });

  it('plays on the chosen speaker and follows changes', async () => {
    player.setSink('headset');
    await player.load('a');
    expect(context.setSinkId).toHaveBeenLastCalledWith('headset');
    player.setSink('default');
    expect(context.setSinkId).toHaveBeenLastCalledWith('');
  });

  it('gives up on a context the browser keeps suspended', async () => {
    vi.useFakeTimers();
    try {
      initialState = 'suspended';
      const resumed = player.resume();
      await vi.advanceTimersByTimeAsync(RESUME_WAIT_MS);
      await expect(resumed).resolves.toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('closes the context and forgets the files when the call ends', async () => {
    await player.load('a');
    player.dispose();
    expect(context.close).toHaveBeenCalled();
    await player.load('a');
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it("starts at the sound's gain, follows setGain, and stops everything on dispose", async () => {
    const clip = await player.load('a');
    player.start('one', clip, 0.5, vi.fn());
    expect(gains[1].gain.value).toBe(0.5);
    player.setGain('one', 0.2);
    expect(gains[1].gain.value).toBe(0.2);
    player.dispose();
    expect(sources[0].stop).toHaveBeenCalled();
  });

  it('a call that ends during the fetch leaves no context and no clip', async () => {
    let answer: (response: Response) => void = () => undefined;
    fetchMock.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
    context = undefined as unknown as MockContext;
    const loading = player.load('a');
    player.dispose();
    answer(new Response(new ArrayBuffer(8)));
    await expect(loading).rejects.toThrow();
    expect(context).toBeUndefined();
    // Nothing was kept: the next call fetches again.
    await player.load('a');
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  describe('without AudioContext.setSinkId (Firefox)', () => {
    const element = { srcObject: null as unknown, paused: true, setSinkId: vi.fn(), play: vi.fn(), pause: vi.fn() };
    const original = MockContext.prototype.createGain;

    beforeEach(() => {
      element.setSinkId.mockReset().mockResolvedValue(undefined);
      element.play.mockReset().mockResolvedValue(undefined);
      vi.stubGlobal('AudioContext', class extends MockContext {
        constructor() {
          super();
          (this as { setSinkId?: unknown }).setSinkId = undefined;
        }
      });
      vi.stubGlobal('Audio', vi.fn(function () { return element; }));
      vi.stubGlobal('HTMLMediaElement', class { setSinkId() {} });
      expect(MockContext.prototype.createGain).toBe(original);
    });

    it('plays the chosen speaker through an <audio> element', async () => {
      player.setSink('headset');
      await player.load('a');
      expect(element.setSinkId).toHaveBeenLastCalledWith('headset');
      expect(element.play).toHaveBeenCalled();
      expect(gains[0].disconnect).toHaveBeenCalledWith(context.destination);
      player.dispose();
      expect(element.pause).toHaveBeenCalled();
    });

    it('leaves the default speaker on the context', async () => {
      await player.load('a');
      expect(Audio).not.toHaveBeenCalled();
    });

    it('is not audible while the browser blocks the element', async () => {
      element.play.mockRejectedValue(new Error('NotAllowedError'));
      player.setSink('headset');
      await expect(player.resume()).resolves.toBe(false);
    });
  });
});
