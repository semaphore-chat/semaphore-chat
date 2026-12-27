/**
 * How much an app can count on from this server, in the public settings as
 * `apiLevel`. Raise it when an app must be able to tell that a server has
 * something. It is not the version, which we don't publish.
 *
 * 2: takes a clip the app made itself (a `REPLAY_CLIP` upload, then
 * `POST /livekit/clips`).
 * 3: voice channels have `voiceBitrateKbps`.
 */
export const API_LEVEL = 3;
