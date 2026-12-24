/**
 * Fixtures for GET /api/channels/community/:communityId/permissions/me, the
 * only thing the UI reads channel capabilities from (useChannelPermissions).
 */
import type {
  ChannelCapabilitiesDto,
} from '../../api-client/types.gen';

export type Caps = Omit<ChannelCapabilitiesDto, 'channelId'>;

export const ALL_CAPS: Caps = {
  view: true,
  post: true,
  attach: true,
  react: true,
  threadReply: true,
  connect: true,
  speak: true,
  video: true,
  share: true,
  managePermissions: true,
  pin: true,
  deleteAny: true,
  seeRemoved: true,
  timedOutUntil: null,
  postingRoleNames: [],
  restricted: false,
};

/** A timed-out member: read, connect and listen only. */
export function timedOutCaps(until: string, base: Caps = ALL_CAPS): Caps {
  return {
    ...base,
    post: false,
    attach: false,
    react: false,
    threadReply: false,
    speak: false,
    video: false,
    share: false,
    timedOutUntil: until,
  };
}
