/**
 * "Who's around": the community's members in the right region (design §3.4, PR 6), an island at
 * wide and a Sheet below (the template). Discord's groups, from `useCommunityMembers`: one per role
 * ("Admin — 3": its online members), "Online — N" (online, no role) and "Offline — N" (everyone offline, greyed:
 * the avatar fades and the name takes the dim ink, which keeps 4.5:1). Each row shows the role as written, the
 * status text, "In <room>" from this community's voice rooms, or when an offline member was last seen. "Show
 * more" loads the next page.
 *
 * The header says "N online" only when a source knows the whole community's number
 * (`aroundCount`); otherwise it gives no number. Rows open the existing profile dialog; a right-click, long press or
 * the menu key asks for the row's actions (`pieces/moderation`).
 *
 * Performance: rows are memoised and the hook keeps an unchanged member's object, so a presence event
 * re-renders only the rows it touched (Profiler test, `__tests__/shell/pieces/MembersIsland.test.tsx`).
 */
import { memo, useCallback, useContext, useMemo, useState, type JSX } from 'react';
import { Avatar, Button, ListRow, LoadState, Pill, Skeleton, Stack, Text, personColour, useQueryLoadState, useListFocus, useRoleColour, type LoadController, type RowActionsRequest, type RowFocus } from '../../../kit';
import { useCommunityMembers, type MemberGroup, type MemberSummary } from '../../../data/members';
import { presenceWord } from '../../../data/presence';
import { useAuthenticatedImage } from '../../../hooks/useAuthenticatedImage';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { aroundLine } from './community/lines';
import { memberLine } from './memberLines';
import { sameRowFocus } from './sameRowFocus';
import { usePersonActions } from './moderation/usePersonActions';

export interface MembersIslandProps {
  /** The groups to show, in order; empty ones are skipped. */
  groups: readonly MemberGroup[];
  /** Online members in the whole community; null when no source knows it. */
  aroundCount: number | null;
  allLoaded: boolean;
  onLoadMore(): void;
  loadingMore: boolean;
  /** A truncated online list's length: the island says it shows only those. */
  shownOnline?: number | null;
  state: LoadController;
  /** Opens a member's profile; without it the rows only show. */
  onOpenProfile?(id: string): void;
  /** A row's own actions (right-click, long press, the menu key). */
  onOpenActions?(id: string, name: string, request: RowActionsRequest): void;
  /** For "Seen 2h ago"; tests and stories pin it. Default: now. */
  now?: number;
}

interface MemberRowProps {
  member: MemberSummary;
  now: number;
  focus: RowFocus;
  onOpen?(id: string): void;
  onActions?(id: string, name: string, request: RowActionsRequest): void;
}

/** A group's rows mounted at first, and added by each "Show more". */
const GROUP_ROWS = 100;

/** An offline member's avatar (the kit's disabled opacity, `tokens.state.disabled`); the name is dimmed by `muted`. */
const OFFLINE_AVATAR_OPACITY = 0.5;

function MemberRowView({ member, now, focus, onOpen, onActions }: MemberRowProps): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(member.avatarFileId);
  const offline = member.presence === 'offline';
  const nameColour = useRoleColour(member.colour);
  return (
    <ListRow
      size="lg"
      primary={member.name}
      primaryColour={nameColour}
      secondary={memberLine(member, now)}
      muted={offline}
      leading={
        <span data-offline={offline || undefined} style={{ display: 'inline-flex', opacity: offline ? OFFLINE_AVATAR_OPACITY : undefined }}>
          <Avatar decorative name={member.name} src={blobUrl ?? undefined} colour={personColour(member.id)} presence={member.presence} size="md" />
        </span>
      }
      trailing={member.role ? <Pill size="sm">{member.role}</Pill> : undefined}
      trailingLabel={[member.role, presenceWord(member.presence)].filter(Boolean).join(', ')}
      onClick={onOpen ? () => onOpen(member.id) : undefined}
      onOpenActions={onActions ? (request) => onActions(member.id, member.name, request) : undefined}
      focus={focus}
    />
  );
}

/** Re-renders only when its member, its tab stop or the clock changed. Exported for the render-count test. */
export const MemberRow = memo(
  MemberRowView,
  (a, b) => a.member === b.member && a.now === b.now && a.onOpen === b.onOpen && a.onActions === b.onActions && sameRowFocus(a.focus, b.focus),
);

function MembersSkeleton(): JSX.Element {
  return (
    <Stack gap="sm">
      {Array.from({ length: 8 }, (_, i) => (
        <Stack key={i} direction="row" gap="sm">
          <Skeleton shape="circle" size="md" />
          <Stack gap="xs" fill>
            <Skeleton shape="text" lines={2} />
          </Stack>
        </Stack>
      ))}
    </Stack>
  );
}

export function MembersIsland({
  groups,
  aroundCount,
  allLoaded,
  onLoadMore,
  loadingMore,
  shownOnline = null,
  state,
  onOpenProfile,
  onOpenActions,
  now = Date.now(),
}: MembersIslandProps): JSX.Element {
  // The list isn't windowed: a group mounts its first 100 rows, and "Show more" adds 100.
  const [limits, setLimits] = useState<Readonly<Record<string, number>>>({});
  const visible = useMemo(
    () => groups.map((group) => ({ ...group, shown: group.members.slice(0, limits[group.key] ?? GROUP_ROWS) })),
    [groups, limits],
  );
  const showMore = useCallback(
    (key: string) => setLimits((now) => ({ ...now, [key]: (now[key] ?? GROUP_ROWS) + GROUP_ROWS })),
    [],
  );
  const rows = useMemo(
    () => visible.flatMap((group) => group.shown).map((member) => ({ id: member.id, label: member.name, disabled: false })),
    [visible],
  );
  const list = useListFocus({ rows, selected: null });
  const line = aroundLine(aroundCount);
  // Offline's own "Show more" is the one under the list, which also loads the next page.
  const offlineHidden = visible.some((g) => g.key === 'offline' && g.members.length > g.shown.length);
  // One minute is enough for "Seen 2h ago": rows do not re-render on every parent render.
  const minute = Math.floor(now / 60_000) * 60_000;

  return (
    <Stack gap="lg">
      <Stack gap="xs">
        <Text variant="title" as="h2">
          Who's around
        </Text>
        {line !== null && (
          <Text variant="meta" tone="secondary">
            {line}
          </Text>
        )}
      </Stack>
      <LoadState
        state={state}
        label="Members"
        skeleton={<MembersSkeleton />}
        empty={
          <Text variant="meta" tone="secondary" as="p">
            No members yet. People show here once they join.
          </Text>
        }
        errorTitle="Couldn't load members"
      >
        <Stack gap="lg">
          <div {...list.listProps}>
            <Stack gap="lg">
            {visible.map(({ key, title, members, shown, count }) => {
              if (members.length === 0) return null;
              return (
                <Stack key={key} gap="xs">
                  <Text variant="section" tone="secondary" as="h3">
                    {`${title} — ${(count ?? members.length).toLocaleString()}`}
                  </Text>
                  {key === 'online' && shownOnline !== null && (
                    <Text variant="meta" tone="secondary" as="p">
                      {`Showing ${shownOnline.toLocaleString('en-US')} online members`}
                    </Text>
                  )}
                  {shown.map((member) => (
                    <MemberRow key={member.id} member={member} now={minute} focus={list.rowFocus(member.id)} onOpen={onOpenProfile} onActions={onOpenActions} />
                  ))}
                  {key !== 'offline' && members.length > shown.length && (
                    <div>
                      <Button aria-label={`Show more ${title} members`} onClick={() => showMore(key)}>
                        Show more
                      </Button>
                    </div>
                  )}
                </Stack>
              );
            })}
            </Stack>
          </div>
          {(!allLoaded || offlineHidden) && (
            <div>
              <Button
                onClick={() => {
                  // Raised with each page too, so the rows it brings are shown.
                  showMore('offline');
                  if (!allLoaded) onLoadMore();
                }}
                loading={loadingMore}
              >
                Show more
              </Button>
            </div>
          )}
        </Stack>
      </LoadState>
    </Stack>
  );
}

/** The membership pages hold nobody (the envelope or the pre-0.4.0 plain array). */
function noMemberships(data: unknown): boolean {
  const pages = (data as { pages?: unknown[] } | undefined)?.pages ?? [];
  return pages.every((page) => (Array.isArray(page) ? page : ((page as { members?: unknown[] })?.members ?? [])).length === 0);
}

export interface MembersIslandConnectedProps {
  communityId: string;
}

export function MembersIslandConnected({ communityId }: MembersIslandConnectedProps): JSX.Element {
  const members = useCommunityMembers(communityId);
  const profile = useContext(UserProfileContext);
  const openProfile = profile?.openProfile;
  const onOpenProfile = useCallback((id: string) => openProfile?.(id), [openProfile]);
  // Loaded rows stay through a failed refetch (a toast says so); the error face shows only with nothing to show.
  const state = useQueryLoadState(members.pagesQuery, {
    notifyId: 'lounge-members',
    resetKey: communityId,
    isEmpty: noMemberships,
  });
  const { ask, element } = usePersonActions();
  const onOpenActions = useCallback((userId: string, name: string, request: RowActionsRequest) => ask({ userId, name, request, communityId }), [ask, communityId]);
  return (
    <>
      <MembersIsland
        key={communityId}
        groups={members.groups}
        aroundCount={members.aroundCount}
        allLoaded={members.allLoaded}
        onLoadMore={members.loadMore}
        loadingMore={members.loadingMore}
        shownOnline={members.shownOnline}
        state={state}
        onOpenProfile={openProfile ? onOpenProfile : undefined}
        onOpenActions={onOpenActions}
      />
      {element}
    </>
  );
}
