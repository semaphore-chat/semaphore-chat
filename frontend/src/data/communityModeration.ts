/**
 * A community's moderation as its settings show it (#848 C4, M2): the ban list with unbanning, the active timeouts with
 * removing one early, and the moderation log with its action filter and pages. The gates are the classic tab's and the
 * server's: `VIEW_BAN_LIST` lists and unbans (`UNBAN_USER`) who was banned, `TIMEOUT_USER` lists timeouts and removes
 * them, and `VIEW_MODERATION_LOGS` reads the log. The instance OWNER passes every check.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  moderationControllerGetBanListOptions,
  moderationControllerGetModerationLogsOptions,
  moderationControllerGetTimeoutListOptions,
  moderationControllerRemoveTimeoutMutation,
  moderationControllerUnbanUserMutation,
} from '../api-client/@tanstack/react-query.gen';
import type {
  CommunityBanDto,
  CommunityTimeoutDto,
  ErrorResponseDto,
  ModerationLogDto,
  ModerationLogsResponseDto,
} from '../api-client/types.gen';
import { RBAC_ACTIONS } from '../constants/rbacActions';
import { invalidateModerationQueries, invalidateTimeoutQueries } from '../utils/queryInvalidation';
import type { HeldActions } from './communitySettings';

export interface ModerationRights {
  /** See and unban: `VIEW_BAN_LIST`. */
  bans: boolean;
  /** Unban someone (`UNBAN_USER`). */
  unban: boolean;
  /** See the active timeouts: `TIMEOUT_USER` (the server's list opens to a ban-list viewer too). */
  timeouts: boolean;
  /** Remove a timeout early (`TIMEOUT_USER`). */
  removeTimeout: boolean;
  /** Read the moderation log (`VIEW_MODERATION_LOGS`). */
  logs: boolean;
}

const holds = (held: HeldActions, action: string) => held === 'all' || held.has(action);

/** Pure: what the user may do in the Moderation section, from the actions they hold in the community. */
export function moderationAdminRights(held: HeldActions): ModerationRights {
  const A = RBAC_ACTIONS;
  return {
    bans: holds(held, A.VIEW_BAN_LIST),
    unban: holds(held, A.UNBAN_USER),
    timeouts: holds(held, A.VIEW_BAN_LIST) || holds(held, A.TIMEOUT_USER),
    removeTimeout: holds(held, A.TIMEOUT_USER),
    logs: holds(held, A.VIEW_MODERATION_LOGS),
  };
}

// ---------------------------------------------------------------------------------------------------------------
// The lists

const NO_BANS: CommunityBanDto[] = [];
const NO_TIMEOUTS: CommunityTimeoutDto[] = [];

export function useCommunityBans(
  communityId: string,
  { enabled = true }: { enabled?: boolean } = {},
): { bans: CommunityBanDto[]; query: UseQueryResult<CommunityBanDto[]> } {
  const query = useQuery({ ...moderationControllerGetBanListOptions({ path: { communityId } }), enabled: enabled && !!communityId });
  return { bans: query.data ?? NO_BANS, query: query as UseQueryResult<CommunityBanDto[]> };
}

export function useCommunityTimeouts(
  communityId: string,
  { enabled = true }: { enabled?: boolean } = {},
): { timeouts: CommunityTimeoutDto[]; query: UseQueryResult<CommunityTimeoutDto[]> } {
  const query = useQuery({ ...moderationControllerGetTimeoutListOptions({ path: { communityId } }), enabled: enabled && !!communityId });
  return { timeouts: query.data ?? NO_TIMEOUTS, query: query as UseQueryResult<CommunityTimeoutDto[]> };
}

/** The server's page size, as the classic log uses. */
export const MODERATION_LOG_PAGE_SIZE = 20;

/** Every action the log records, in the filter's order. */
export type ModerationActionName = ModerationLogDto['action'];

export const MODERATION_ACTIONS: readonly ModerationActionName[] = [
  'BAN_USER',
  'UNBAN_USER',
  'KICK_USER',
  'TIMEOUT_USER',
  'REMOVE_TIMEOUT',
  'DELETE_MESSAGE',
  'PIN_MESSAGE',
  'UNPIN_MESSAGE',
];

/** Plain words for a raw moderation action: the enum never reaches the screen. */
export function moderationActionLabel(action: string): string {
  switch (action) {
    case 'BAN_USER':
      return 'Ban';
    case 'UNBAN_USER':
      return 'Unban';
    case 'KICK_USER':
      return 'Kick';
    case 'TIMEOUT_USER':
      return 'Timeout';
    case 'REMOVE_TIMEOUT':
      return 'Timeout removed';
    case 'DELETE_MESSAGE':
      return 'Message deleted';
    case 'PIN_MESSAGE':
      return 'Message pinned';
    case 'UNPIN_MESSAGE':
      return 'Message unpinned';
    default:
      return 'Moderation action';
  }
}

export function useModerationLog(
  communityId: string,
  { action, page, pageSize = MODERATION_LOG_PAGE_SIZE }: { action?: ModerationActionName; page: number; pageSize?: number },
  { enabled = true }: { enabled?: boolean } = {},
): { logs: ModerationLogDto[]; total: number; query: UseQueryResult<ModerationLogsResponseDto, ErrorResponseDto> } {
  const query = useQuery({
    ...moderationControllerGetModerationLogsOptions({
      path: { communityId },
      query: { limit: pageSize, offset: page * pageSize, action },
    }),
    enabled: enabled && !!communityId,
  });
  return { logs: query.data?.logs ?? [], total: query.data?.total ?? 0, query };
}

// ---------------------------------------------------------------------------------------------------------------
// Actions

/** Take back a ban and end a timeout early. Both refresh the log and the list they change. */
export function useModerationActions(communityId: string): {
  unban(userId: string, reason?: string): Promise<void>;
  removeTimeout(userId: string, reason?: string): Promise<void>;
  unbanning: boolean;
  removing: boolean;
} {
  const queryClient = useQueryClient();
  const unbanMutation = useMutation({
    ...moderationControllerUnbanUserMutation(),
    onSuccess: () => invalidateModerationQueries(queryClient),
  });
  const removeMutation = useMutation({
    ...moderationControllerRemoveTimeoutMutation(),
    onSuccess: () => invalidateTimeoutQueries(queryClient),
  });
  const { mutateAsync: unbanUser } = unbanMutation;
  const { mutateAsync: removeUserTimeout } = removeMutation;
  const unban = useCallback(
    async (userId: string, reason?: string) => {
      await unbanUser({ path: { communityId, userId }, body: reason ? { reason } : {} });
    },
    [communityId, unbanUser],
  );
  const removeTimeout = useCallback(
    async (userId: string, reason?: string) => {
      await removeUserTimeout({ path: { communityId, userId }, body: reason ? { reason } : {} });
    },
    [communityId, removeUserTimeout],
  );
  return { unban, removeTimeout, unbanning: unbanMutation.isPending, removing: removeMutation.isPending };
}

// ---------------------------------------------------------------------------------------------------------------
// Plain words

const DATE = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric', year: 'numeric' });
const DAY = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' });

/** Pure: when something happened, as the rows say it ("Mar 12, 2026"). */
export function moderationDate(value: string | Date): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? '' : DATE.format(date);
}

/** Pure: the same, without the year, for a phone row that has less room ("Mar 12"). */
export function moderationDay(value: string | Date): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? '' : DAY.format(date);
}

/** Pure: the largest whole unit left before a timeout ends ("2h 5m left"), or "Expired". */
export function timeoutRemaining(expiresAt: string | Date, now: number): string {
  const seconds = Math.max(0, Math.round((new Date(expiresAt).getTime() - now) / 1000));
  if (seconds <= 0) return 'Expired';
  const days = Math.floor(seconds / 86_400);
  const hours = Math.floor((seconds % 86_400) / 3_600);
  const minutes = Math.floor((seconds % 3_600) / 60);
  if (days > 0) return `${days}d ${hours}h left`;
  if (hours > 0) return `${hours}h ${minutes}m left`;
  return `${Math.max(1, minutes)}m left`;
}

/** Pure: a ban's length ("Permanent", "Expired", "10 days left"). */
export function banLength(ban: Pick<CommunityBanDto, 'expiresAt' | 'active'>, now: number): string {
  if (!ban.active) return 'Expired';
  if (ban.expiresAt === null) return 'Permanent';
  return timeoutRemaining(ban.expiresAt, now);
}

/** Pure: who did something, from the user the server embedded. */
export function moderatorName(user: { username: string; displayName?: string | null } | null): string {
  return user ? user.displayName || user.username : 'Deleted user';
}

/** Pure: the log entry's target and details, without raw ids where a name is known. */
export function moderationLogDetail(log: Pick<ModerationLogDto, 'targetUser' | 'targetUserId' | 'targetMessageId' | 'reason'>): string {
  const parts: string[] = [];
  if (log.targetUser || log.targetUserId) parts.push(`Target: ${log.targetUser ? moderatorName(log.targetUser) : 'Deleted user'}`);
  if (log.targetMessageId) parts.push('A message');
  if (log.reason) parts.push(`Reason: ${log.reason}`);
  return parts.join(' · ') || 'No further details';
}
