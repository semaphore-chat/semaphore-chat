import { describe, expect, it, vi } from 'vitest';
import type { Room } from 'livekit-client';
import { applyChannelBitrate } from '../../features/voice/channelBitrate';

function fakeRoom(maxBitrate = 96_000) {
  const parameters = { encodings: [{ maxBitrate }] };
  const sender = { getParameters: vi.fn(() => parameters), setParameters: vi.fn(async () => {}) };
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
    expect(sender.setParameters).toHaveBeenCalledWith(parameters);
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
});
