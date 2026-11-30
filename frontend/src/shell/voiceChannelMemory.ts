/**
 * The voice channels the new shell has seen: a first-render hint for the channel screen's kind, nothing more.
 *
 * `/community/:communityId/channel/:channelId` is one pattern for text and voice channels, and the descriptor picks the
 * chat or the room from the channel's type once the community's channel list is in. Until then the chat's loading rows
 * would show, so the new shell's community pieces note the voice channels of each list they load
 * (`noteVoiceChannels`), the chat notes one it meets, and the app shell notes the connected call's channel. A cold link
 * to a voice channel then renders the room on its first render, never the chat's loading rows; the list's own answer
 * replaces the hint as soon as it arrives.
 *
 * Eager and dependency-free (a plain set): the first channel screen render reads it. It holds channel ids, so the
 * shared session teardown forgets it (`clearShellSessionState`).
 */
let known: ReadonlySet<string> = new Set();

/** Adds voice channel ids. A new snapshot only when one was not known. */
export function noteVoiceChannels(ids: Iterable<string>): void {
  let next: Set<string> | null = null;
  for (const id of ids) {
    if (known.has(id) || next?.has(id)) continue;
    next ??= new Set(known);
    next.add(id);
  }
  if (next === null) return;
  known = next;
}

/** The voice channel ids noted so far (an immutable snapshot). */
export function knownVoiceChannels(): ReadonlySet<string> {
  return known;
}

/** Forgets every noted id (the session ended). */
export function forgetVoiceChannels(): void {
  if (known.size === 0) return;
  known = new Set();
}
