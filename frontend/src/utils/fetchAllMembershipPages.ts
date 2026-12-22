import { membershipControllerFindAllForCommunity, membershipControllerFindViewersForChannel } from '../api-client/sdk.gen';
import type { MembershipResponseDto, PaginatedMembershipsResponseDto } from '../api-client/types.gen';
import type { Client } from '../api-client/client';
import {
  FULL_MEMBER_LIST_PAGE_SIZE,
  FULL_MEMBER_LIST_MAX_PAGES,
} from './membershipQueryKeys';

export interface FetchAllMembershipPagesOptions {
  /** Members per page (server caps at 500). */
  limit?: number;
  /** Safety valve: stop after this many pages even if more remain. */
  maxPages?: number;
  /** Optional client override (defaults to the generated singleton). */
  client?: Client;
  signal?: AbortSignal;
}

/**
 * Fetch every page of a community's member list and return the flattened
 * array. Used by consumers that genuinely need the full set today (mention
 * autocomplete, member management, alias-group editing, private-channel
 * membership). Server-side member search is the intended long-term
 * replacement for these full-set fetches — tracked as a follow-up.
 *
 * The maxPages cap bounds worst-case work for pathologically large
 * communities (default 4 pages x 500 = 2000 members).
 */
export async function fetchAllMembershipPages(
  communityId: string,
  options: FetchAllMembershipPagesOptions = {},
): Promise<MembershipResponseDto[]> {
  const { client, signal } = options;
  return collectPages(options, async (query) => {
    const { data } = await membershipControllerFindAllForCommunity({
      path: { communityId },
      query,
      ...(client ? { client } : {}),
      signal,
      throwOnError: true,
    });
    return data;
  });
}

/** Every page of a restricted channel's viewers (mention suggestions), with the same cap. */
export async function fetchAllViewerPages(
  channelId: string,
  options: FetchAllMembershipPagesOptions = {},
): Promise<MembershipResponseDto[]> {
  const { client, signal } = options;
  return collectPages(options, async (query) => {
    const { data } = await membershipControllerFindViewersForChannel({
      path: { channelId },
      query,
      ...(client ? { client } : {}),
      signal,
      throwOnError: true,
    });
    return data;
  });
}

async function collectPages(
  { limit = FULL_MEMBER_LIST_PAGE_SIZE, maxPages = FULL_MEMBER_LIST_MAX_PAGES }: FetchAllMembershipPagesOptions,
  fetchPage: (query: { limit: number; continuationToken: string }) => Promise<PaginatedMembershipsResponseDto>,
): Promise<MembershipResponseDto[]> {
  const members: MembershipResponseDto[] = [];
  let continuationToken = '';

  for (let page = 0; page < maxPages; page++) {
    const data = await fetchPage({ limit, continuationToken });
    members.push(...data.members);
    if (!data.continuationToken) break;
    continuationToken = data.continuationToken;
  }

  return members;
}
