/**
 * The channel search screen (`/community/:communityId/channel/:channelId/search`, #848 C4): the query it asks for
 * (the channel or the whole community), the result rows with the author, channel and time and the match marked, the
 * jump to the message (a thread reply to its parent's thread), and the hint, loading, empty and error faces. The route
 * registry is checked in `chooseShell.test.ts`.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { Route, Routes, useLocation } from 'react-router-dom';
import { KitProvider } from '../../../kit';
import { ChannelSearchBody } from '../../../shell/lounge/screens/ChannelSearchScreen';
import { SearchScope, type SearchResult } from '../../../hooks/useMessageSearch';
import { userControllerGetUserByIdQueryKey } from '../../../api-client/@tanstack/react-query.gen';
import { createMessage, createTestQueryClient, renderWithProviders, resetFactoryCounter } from '../../test-utils';
import { SpanType } from '../../../types/message.type';

// The query runs at once (the debounce is the old search's own hook).
vi.mock('../../../hooks/useDebounce', () => ({ useDebounce: <T,>(value: T) => value }));

const searchState = vi.hoisted(() => ({
  calls: [] as { channelId: string; communityId: string; query: string; scope: string }[],
  results: [] as unknown[],
  isLoading: false,
  isError: false,
  refetch: vi.fn(),
}));
vi.mock('../../../hooks/useMessageSearch', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useMessageSearch: (args: { channelId: string; communityId: string; query: string; scope: string }) => {
    searchState.calls.push(args);
    const has = args.query.trim() !== '';
    return {
      results: has ? searchState.results : [],
      isLoading: has && searchState.isLoading,
      isError: has && searchState.isError,
      refetch: searchState.refetch,
    };
  },
}));

function Where(): React.JSX.Element {
  return <p data-testid="where">{`${useLocation().pathname}${useLocation().search}`}</p>;
}

function searchResult(overrides: Partial<SearchResult> = {}): SearchResult {
  return {
    ...createMessage({
      id: 'm-1',
      channelId: 'ch-1',
      authorId: 'u-aiko',
      spans: [{ type: SpanType.PLAINTEXT, text: 'the deploy is green' }],
    }),
    channelName: 'lobby',
    ...overrides,
  } as SearchResult;
}

function renderSearch(path = '/community/c-1/channel/ch-1/search?q=deploy') {
  const queryClient = createTestQueryClient();
  queryClient.setQueryData(userControllerGetUserByIdQueryKey({ path: { id: 'u-aiko' } }), {
    id: 'u-aiko',
    username: 'aiko',
    displayName: 'Aiko',
  });
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route
          path="/community/:communityId/channel/:channelId/search"
          element={<ChannelSearchBody params={{ communityId: 'c-1', channelId: 'ch-1' }} />}
        />
        <Route path="*" element={null} />
      </Routes>
      <Where />
    </KitProvider>,
    { queryClient, routerProps: { initialEntries: [path] } },
  );
}

beforeEach(() => {
  resetFactoryCounter();
  searchState.calls.length = 0;
  searchState.results = [];
  searchState.isLoading = false;
  searchState.isError = false;
  searchState.refetch.mockClear();
});

describe('Channel search', () => {
  it('asks for the settled text in the selected scope, with the channel and the community', () => {
    searchState.results = [searchResult()];
    renderSearch('/community/c-1/channel/ch-1/search?q=deploy&scope=community');
    expect(searchState.calls[searchState.calls.length - 1]).toMatchObject({
      channelId: 'ch-1',
      communityId: 'c-1',
      query: 'deploy',
      scope: SearchScope.Community,
    });
    expect(screen.getByRole('tab', { name: 'All channels' })).toHaveAttribute('aria-selected', 'true');
  });

  it('renders a result with the author, the channel, the time and the match marked', () => {
    searchState.results = [searchResult()];
    const { container } = renderSearch('/community/c-1/channel/ch-1/search?q=deploy&scope=community');
    const row = screen.getByRole('button', { name: /Show the message from Aiko in #lobby/ });
    expect(row).toHaveTextContent('Aiko');
    expect(row).toHaveTextContent('#lobby');
    expect(row).toHaveTextContent('the deploy is green');
    expect(container.querySelector('mark')?.textContent).toBe('deploy');
  });

  it('choosing a result jumps to the message with ?highlight', async () => {
    searchState.results = [searchResult()];
    const { user } = renderSearch();
    await user.click(screen.getByRole('button', { name: /Show the message from Aiko/ }));
    expect(screen.getByTestId('where')).toHaveTextContent('/community/c-1/channel/ch-1?highlight=m-1');
  });

  it('a thread reply jumps to its parent and opens the thread', async () => {
    searchState.results = [searchResult({ id: 'r-1', parentMessageId: 'p-1' })];
    const { user } = renderSearch();
    await user.click(screen.getByRole('button', { name: /Show the message from Aiko/ }));
    expect(screen.getByTestId('where')).toHaveTextContent('/community/c-1/channel/ch-1?highlight=p-1&thread=p-1');
  });

  it('a failed search says so and Try again asks again', async () => {
    searchState.isError = true;
    const { user } = renderSearch();
    expect(screen.getByText("Couldn't search messages")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(searchState.refetch).toHaveBeenCalledTimes(1);
  });

  it('no results offers the whole community', async () => {
    searchState.results = [];
    const { user } = renderSearch();
    expect(screen.getByText('No messages found')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Search all channels' }));
    expect(searchState.calls[searchState.calls.length - 1]?.scope).toBe(SearchScope.Community);
  });

  it('shows a searching status while the query runs', () => {
    searchState.isLoading = true;
    renderSearch();
    expect(screen.getByRole('status')).toHaveTextContent('Searching');
  });

  it('with no text it says what to search', () => {
    renderSearch('/community/c-1/channel/ch-1/search');
    expect(screen.getByText('Find messages in this channel.')).toBeInTheDocument();
    expect(searchState.calls.every((call) => call.query === '')).toBe(true);
  });
});
