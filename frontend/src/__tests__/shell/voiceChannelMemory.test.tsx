/**
 * voiceChannelMemory: the voice channel ids the new shell has seen, the first-render hint for a channel route's kind
 * (`ChannelChatScreen`). A new snapshot only when something changed.
 */
import { describe, it, expect, beforeEach } from 'vitest';
import { forgetVoiceChannels, knownVoiceChannels, noteVoiceChannels } from '../../shell/voiceChannelMemory';

beforeEach(() => forgetVoiceChannels());

describe('voiceChannelMemory', () => {
  it('notes ids and keeps the same snapshot when nothing new is noted', () => {
    noteVoiceChannels(['v-1', 'v-2']);
    const first = knownVoiceChannels();
    expect([...first]).toEqual(['v-1', 'v-2']);
    noteVoiceChannels(['v-2', 'v-1']);
    noteVoiceChannels([]);
    expect(knownVoiceChannels()).toBe(first);
    noteVoiceChannels(['v-3', 'v-3']);
    expect(knownVoiceChannels()).not.toBe(first);
    expect([...knownVoiceChannels()]).toEqual(['v-1', 'v-2', 'v-3']);
    // The old snapshot is never changed in place.
    expect(first.has('v-3')).toBe(false);
  });

  it('forgets every id when the session ends', () => {
    noteVoiceChannels(['v-1', 'v-2']);
    forgetVoiceChannels();
    expect(knownVoiceChannels().size).toBe(0);
    // A second forget is a no-op (the same empty snapshot).
    const empty = knownVoiceChannels();
    forgetVoiceChannels();
    expect(knownVoiceChannels()).toBe(empty);
  });
});
