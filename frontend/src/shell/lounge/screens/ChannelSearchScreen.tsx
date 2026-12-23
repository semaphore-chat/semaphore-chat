/**
 * Message search in a channel (`/community/:communityId/channel/:channelId/search`, #848 C4): a full screen on a
 * phone, the centre island beside the community's list at compact and wide. The field, the scope switch (this channel
 * or all of the community's) and the results come from the old search screen's query (`useMessageSearch`, debounced
 * as there), rebuilt with the kit: compact rows with the author, the channel in community scope, the time, and the
 * matching words marked. A result jumps to its message (`?highlight=`), a thread reply to its parent's thread, as a
 * pin does. The settled query and scope live in `?q=` and `?scope=` (replace), so Back from the jump restores them.
 */
import { useEffect, useMemo, useRef, useState, type JSX, type ReactNode } from 'react';
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { useQuery } from '@tanstack/react-query';
import {
  Alert,
  Avatar,
  Button,
  IconButton,
  ListRow,
  PanelPane,
  Skeleton,
  Stack,
  Tabs,
  Text,
  TextField,
  personColour,
  useRoleColour,
  useAnnounce,
  useKitPalette,
  useListFocus,
  type RowFocus,
} from '../../../kit';
import { channelsControllerFindOneOptions, userControllerGetUserByIdOptions } from '../../../api-client/@tanstack/react-query.gen';
import { useDebounce } from '../../../hooks/useDebounce';
import { SearchScope, useMessageSearch, type SearchResult } from '../../../hooks/useMessageSearch';
import { formatMessageTime } from '../../../utils/messageTime';
import { pinnedJumpTarget } from '../../../data/chat/usePinnedList';
import { useLoungeLinks } from '../links';
import type { LoungeParams, ThreeIslandsScreen } from '../screen';
import { useAuthorColour } from '../../../data/roleStyles';
import { resultText, SEARCH_DEBOUNCE_MS } from './chat/SearchPanel';

const SCOPE_TABS = [
  { id: SearchScope.Channel, label: 'This channel' },
  { id: SearchScope.Community, label: 'All channels' },
];

/**
 * The history entry a search was opened into from its chat: Back then steps back to it, as a thread's
 * `ThreadEntryState` does. Opened any other way (a pasted link, or a result's round trip whose entry sits ahead in
 * history) Back replaces this entry with the chat instead.
 */
export interface SearchEntryState {
  searchFrom?: string;
}

/** The matching parts of `text` in the accent ink: the search's own highlight. */
function MatchText({ text, query }: { text: string; query: string }): JSX.Element {
  const palette = useKitPalette();
  const needle = query.toLowerCase();
  if (needle === '') return <>{text}</>;
  const haystack = text.toLowerCase();
  const parts: ReactNode[] = [];
  let from = 0;
  for (;;) {
    const at = haystack.indexOf(needle, from);
    if (at < 0) break;
    if (at > from) parts.push(text.slice(from, at));
    parts.push(
      <mark key={at} style={{ background: palette.accent, color: palette.onAccent, borderRadius: 'inherit' }}>
        {text.slice(at, at + needle.length)}
      </mark>,
    );
    from = at + needle.length;
  }
  if (from === 0) return <>{text}</>;
  if (from < text.length) parts.push(text.slice(from));
  return <>{parts}</>;
}

function ResultRow({
  result,
  query,
  community,
  communityId,
  onChoose,
  rowRef,
  rowFocus,
}: {
  result: SearchResult;
  query: string;
  community: boolean;
  communityId: string;
  onChoose: () => void;
  rowRef: (element: HTMLElement | null) => void;
  rowFocus: RowFocus;
}): JSX.Element {
  const authorId = result.authorId;
  const { data: user } = useQuery({
    ...userControllerGetUserByIdOptions({ path: { id: authorId ?? '' } }),
    enabled: !!authorId && !result.webhook,
    staleTime: 5 * 60 * 1000,
  });
  const name = result.webhook?.name ?? (user?.displayName || user?.username || (authorId ? '…' : 'Deleted user'));
  const colour = useRoleColour(useAuthorColour(result.webhook ? undefined : communityId, authorId));
  const where = community && result.channelName ? ` · #${result.channelName}` : '';
  const words = resultText(result) || (result.attachments.length > 0 ? 'Files' : 'No text');
  return (
    <ListRow
      ref={rowRef}
      focus={rowFocus}
      size="lg"
      primary={name}
      primaryColour={colour}
      primarySuffix={`${where} · ${formatMessageTime(result.sentAt)}`}
      secondary={<MatchText text={words} query={query} />}
      leading={
        <Avatar name={name} colour={authorId && !result.webhook ? personColour(authorId) : undefined} size="md" decorative />
      }
      label={`Show the message from ${name}${where ? ` in #${result.channelName}` : ''}: ${words}`}
      onClick={onChoose}
    />
  );
}

function announceResults(count: number, scope: SearchScope): string {
  if (count === 0) return 'No messages found';
  const where = scope === SearchScope.Channel ? 'in this channel' : 'in all channels';
  return count === 1 ? `1 message found ${where}` : `${count} messages found ${where}`;
}

export function ChannelSearchBody({ params }: { params: LoungeParams }): JSX.Element | null {
  const communityId = params.communityId ?? '';
  const channelId = params.channelId ?? '';
  const navigate = useNavigate();
  const location = useLocation();
  const links = useLoungeLinks();
  const [searchParams, setSearchParams] = useSearchParams();
  const [query, setQuery] = useState(() => searchParams.get('q') ?? '');
  const [scope, setScope] = useState<SearchScope>(() =>
    searchParams.get('scope') === SearchScope.Community ? SearchScope.Community : SearchScope.Channel,
  );
  const debounced = useDebounce(query, SEARCH_DEBOUNCE_MS);
  const { data: channel } = useQuery({
    ...channelsControllerFindOneOptions({ path: { id: channelId } }),
    enabled: !!channelId,
  });
  const { results, isLoading, isError, refetch } = useMessageSearch({
    channelId,
    communityId,
    query: debounced,
    scope,
  });
  const searched = debounced.trim();
  const pending = query.trim() !== searched;
  const chatPath = links.channel(communityId, channelId).replace(/^#/, '');

  // The settled text and scope in the address (replace): Back from a result comes back to this search.
  useEffect(() => {
    const q = debounced.trim();
    const currentQ = searchParams.get('q') ?? '';
    const currentScope = searchParams.get('scope') ?? SearchScope.Channel;
    if (q === currentQ && scope === currentScope) return;
    const next = new URLSearchParams(searchParams);
    if (q === '') next.delete('q');
    else next.set('q', q);
    if (scope === SearchScope.Channel) next.delete('scope');
    else next.set('scope', scope);
    // The entry's state (where the search was opened from) outlives its text: the replace keeps it.
    setSearchParams(next, { replace: true, state: location.state });
  }, [debounced, scope, searchParams, setSearchParams, location.state]);

  const field = useRef<HTMLInputElement | HTMLTextAreaElement>(null);
  const rows = useRef(new Map<string, HTMLElement>());
  const listRows = useMemo(
    () => results.map((result) => ({ id: result.id, label: resultText(result), disabled: false })),
    [results],
  );
  const list = useListFocus({ rows: listRows, selected: null, typeahead: false });

  const announce = useAnnounce();
  useEffect(() => {
    if (searched === '' || pending || isLoading || isError) return;
    announce(announceResults(results.length, scope));
  }, [announce, searched, pending, isLoading, isError, results.length, scope]);

  if (communityId === '' || channelId === '') return null;

  const backLabel = channel?.name ? `Back to #${channel.name}` : 'Back to the channel';
  const back = () => {
    // Opened from the chat, this entry sits after the chat's: step back to it. Otherwise the entry behind this one is
    // not the chat (a pasted link, or a result's round trip), so replace this entry with the chat instead.
    if ((location.state as SearchEntryState | null)?.searchFrom === chatPath) void navigate(-1);
    else void navigate(chatPath, { replace: true });
  };
  const choose = (result: SearchResult) => {
    if (!result.channelId) return;
    const target = pinnedJumpTarget({ id: result.id, parentMessageId: result.parentMessageId });
    const path = result.channelId === channelId
      ? chatPath
      : links.channel(communityId, result.channelId).replace(/^#/, '');
    const suffix = target.thread === undefined
      ? `?highlight=${target.highlight}`
      : `?highlight=${target.highlight}&thread=${target.thread}`;
    void navigate(`${path}${suffix}`);
  };

  const body =
    searched === '' ? (
      <Text variant="small" tone="secondary">
        {scope === SearchScope.Channel
          ? channel?.name
            ? `Find messages in #${channel.name}.`
            : 'Find messages in this channel.'
          : 'Find messages in every channel of this community.'}
      </Text>
    ) : isLoading || pending ? (
      <Stack gap="md">
        <span role="status">
          <Text variant="small" tone="secondary">
            Searching
          </Text>
        </span>
        {Array.from({ length: 3 }, (_, i) => (
          <Stack key={i} direction="row" gap="md">
            <Skeleton shape="circle" size="md" />
            <Stack gap="xs" fill>
              <Skeleton shape="text" lines={2} />
            </Stack>
          </Stack>
        ))}
      </Stack>
    ) : isError ? (
      <Alert
        severity="danger"
        title="Couldn't search messages"
        action={{ label: 'Try again', onClick: () => void refetch() }}
      >
        The search could not be run. Try again.
      </Alert>
    ) : results.length === 0 ? (
      <Stack gap="sm" align="start">
        <Text>No messages found</Text>
        <Text variant="small" tone="secondary">
          {`Nothing matches “${searched}”. Try other words${scope === SearchScope.Channel ? ' or search all channels' : ''}.`}
        </Text>
        {scope === SearchScope.Channel && (
          <Button variant="soft" onClick={() => setScope(SearchScope.Community)}>
            Search all channels
          </Button>
        )}
      </Stack>
    ) : (
      <div role="list" aria-label="Search results" {...list.listProps}>
        {results.map((result) => (
          <div role="listitem" key={result.id}>
            <ResultRow
              result={result}
              query={searched}
              community={scope === SearchScope.Community}
              communityId={communityId}
              onChoose={() => choose(result)}
              rowFocus={list.rowFocus(result.id)}
              rowRef={(element) => {
                if (element) rows.current.set(result.id, element);
                else rows.current.delete(result.id);
              }}
            />
          </div>
        ))}
      </div>
    );

  return (
    <PanelPane
      header={
        <Stack direction="row" gap="sm">
          <IconButton icon="ArrowLeft" label={backLabel} variant="ghost" onClick={back} />
          <Stack gap="xs" fill>
            <Text variant="title" as="h1" truncate>
              {channel?.name ? `Search #${channel.name}` : 'Search messages'}
            </Text>
            <Text variant="meta" tone="secondary" truncate>
              {scope === SearchScope.Channel ? 'This channel' : 'All channels'}
            </Text>
          </Stack>
        </Stack>
      }
      top={
        <Stack gap="sm">
          <TextField
            ref={field}
            label="Search messages"
            labelHidden
            type="search"
            shape="round"
            startIcon="Search"
            placeholder={scope === SearchScope.Channel ? 'Search this channel' : 'Search all channels'}
            value={query}
            onChange={setQuery}
            autoComplete="off"
            onKeyDown={(event) => {
              // An IME's Enter commits its candidate (Safari sends it with keyCode 229 after compositionend).
              if (event.nativeEvent.isComposing || event.keyCode === 229) return;
              if (event.key === 'ArrowDown' && results.length > 0 && !pending) {
                event.preventDefault();
                rows.current.get(results[0].id)?.focus();
              } else if (event.key === 'Enter' && results.length > 0 && !pending) {
                event.preventDefault();
                choose(results[0]);
              }
            }}
          />
          <Tabs
            label="Search in"
            variant="segmented"
            fullWidth
            tabs={SCOPE_TABS}
            value={scope}
            onChange={(id) => setScope(id as SearchScope)}
          />
        </Stack>
      }
    >
      {body}
    </PanelPane>
  );
}

function useSearchTitle(params: LoungeParams): string | null {
  const { data: channel } = useQuery({
    ...channelsControllerFindOneOptions({ path: { id: params.channelId ?? '' } }),
    enabled: !!params.channelId,
  });
  return channel?.name ? `Search #${channel.name}` : 'Search messages';
}

const channelSearchScreen: ThreeIslandsScreen = {
  template: 'threeIslands',
  place: 'community',
  phonePane: 'centre',
  Centre: ChannelSearchBody,
  right: null,
  useTitle: useSearchTitle,
};

export default channelSearchScreen;
