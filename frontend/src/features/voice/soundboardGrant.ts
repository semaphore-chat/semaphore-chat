import { PROTO_TRACK_SOURCE_UNKNOWN, type ParticipantPermission } from './livekitEvents';

/**
 * Whether a grant lets the local participant publish the soundboard track, by
 * livekit-client's own rule (`hasPermissionsToPublish`): `canPublish`, and
 * either no source list (every source) or one that names UNKNOWN. No grant
 * known yet: no.
 */
export function soundboardGrantAllows(permissions: ParticipantPermission | undefined): boolean {
  if (!permissions?.canPublish) return false;
  const sources = permissions.canPublishSources ?? [];
  return sources.length === 0 || sources.includes(PROTO_TRACK_SOURCE_UNKNOWN);
}
