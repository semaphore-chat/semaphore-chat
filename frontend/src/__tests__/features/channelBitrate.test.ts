import { describe, expect, it, vi } from 'vitest';
import type { Room } from 'livekit-client';
import { applyChannelBitrate } from '../../features/voice/channelBitrate';

function fakeRoom(maxBitrate = 96_000) {
  // Like a browser: get hands out a copy, and only an accepted set changes what is sent.
  const parameters = { encodings: [{ maxBitrate }] };
  const sender = {
    getParameters: vi.fn(() => structuredClone(parameters)),
    setParameters: vi.fn(async (next: typeof parameters) => {
      parameters.encodings = next.encodings;
    }),
  };
  const publication = { options: { audioPreset: { maxBitrate } }, track: { sender } };
  const room = {
    options: { publishDefaults: { audioPreset: { maxBitrate }, dtx: true, red: true } },
    localParticipant: { getTrackPublication: vi.fn(() => publication) },
  };
  return { room: room as unknown as Room, parameters, sender, publication };
}

describe('applyChannelBitrate', () => {
  it('changes the sender, and the options a later publish or reconnect uses', async () => {
    const { room, parameters, sender, publication } = fakeRoom();
    await applyChannelBitrate(room, 256);

    expect(parameters.encodings[0].maxBitrate).toBe(256_000);
    expect(sender.setParameters).toHaveBeenCalledTimes(1);
    expect(publication.options.audioPreset.maxBitrate).toBe(256_000);
    expect(room.options.publishDefaults).toEqual({ audioPreset: { maxBitrate: 256_000 }, dtx: true, red: true });
  });

  it("goes back to the person's quality when the channel's bitrate is cleared", async () => {
    const { room, parameters } = fakeRoom(8_000);
    await applyChannelBitrate(room, null);

    expect(parameters.encodings[0].maxBitrate).toBe(96_000);
  });

  it('leaves the sender alone when nothing changes', async () => {
    const { room, sender } = fakeRoom(64_000);
    await applyChannelBitrate(room, 64);

    expect(sender.setParameters).not.toHaveBeenCalled();
  });

  it('only updates the room when no microphone is published yet', async () => {
    const { room } = fakeRoom();
    vi.mocked(room.localParticipant.getTrackPublication).mockReturnValue(undefined);
    await applyChannelBitrate(room, 32);

    expect(room.options.publishDefaults?.audioPreset?.maxBitrate).toBe(32_000);
  });

  it('survives a browser that refuses the change', async () => {
    const { room, sender } = fakeRoom();
    sender.setParameters.mockRejectedValue(new Error('InvalidModificationError'));

    await expect(applyChannelBitrate(room, 64)).resolves.toBeUndefined();
  });

  it('runs overlapping changes one after the other, and the newest wins', async () => {
    const { room, parameters, sender } = fakeRoom();
    const accept = sender.setParameters.getMockImplementation()!;
    let finishFirst = () => {};
    let running = 0;
    sender.setParameters.mockImplementation(async (next) => {
      // What Chromium does with two at once
      if (running > 0) throw new Error('InvalidStateError');
      running++;
      if (sender.setParameters.mock.calls.length === 1) await new Promise<void>((resolve) => (finishFirst = resolve));
      await accept(next);
      running--;
    });

    const first = applyChannelBitrate(room, 64);
    await vi.waitFor(() => expect(sender.setParameters).toHaveBeenCalledTimes(1));
    const second = applyChannelBitrate(room, 128);
    const third = applyChannelBitrate(room, 32);
    finishFirst();
    await Promise.all([first, second, third]);

    expect(parameters.encodings[0].maxBitrate).toBe(32_000);
    expect(sender.setParameters).toHaveBeenCalledTimes(2);
    expect(room.options.publishDefaults?.audioPreset?.maxBitrate).toBe(32_000);
  });

  it('tries the same rate again after a failed change', async () => {
    const { room, parameters, sender } = fakeRoom();
    sender.setParameters.mockRejectedValueOnce(new Error('InvalidStateError'));

    await applyChannelBitrate(room, 64);
    expect(parameters.encodings[0].maxBitrate).toBe(96_000);
    await applyChannelBitrate(room, 64);
    expect(parameters.encodings[0].maxBitrate).toBe(64_000);
  });
});
