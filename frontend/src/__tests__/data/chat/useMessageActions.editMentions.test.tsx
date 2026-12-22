/** #831: saving an edit keeps the message's #channel and alias mentions. */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import React from 'react';
import { renderHook, act } from '@testing-library/react';
import { QueryClientProvider, type QueryClient } from '@tanstack/react-query';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { useMessageActions } from '../../../data/chat/useMessageActions';
import {
  aliasGroupsControllerGetCommunityAliasGroupsQueryKey,
  channelsControllerFindAllForCommunityQueryKey,
  channelsControllerFindOneQueryKey,
  channelsControllerGetMentionableChannelsQueryKey,
  instanceControllerGetPublicSettingsQueryKey,
} from '../../../api-client/@tanstack/react-query.gen';
import { createTestQueryClient, createMessage, createChannel } from '../../test-utils';
import { SpanType, type Message, type Span } from '../../../types/message.type';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const BASE = 'http://localhost:3000';
const general = createChannel({ id: 'ch-general', communityId: 'c1', name: 'general' });
const random = createChannel({ id: 'ch-random', communityId: 'c1', name: 'random' });

let queryClient: QueryClient;
let saved: Span[] | undefined;

const wrapper = ({ children }: { children: React.ReactNode }) => (
  <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
);

const message = (spans: Span[], overrides: Partial<Message> = {}) =>
  createMessage({ id: 'm1', channelId: general.id, spans, ...overrides });

/** Opens the edit form, changes the text with `edit`, saves, and returns the spans sent. */
async function save(target: Message, edit: (text: string) => string = (text) => text) {
  const { result } = renderHook(() => useMessageActions(target, 'me'), { wrapper });
  act(() => result.current.handleEditClick());
  act(() => result.current.setEditText(edit(result.current.editText)));
  await act(() => result.current.handleEditSave());
  return saved;
}

const mentions: Span[] = [
  { type: SpanType.PLAINTEXT, text: 'see ' },
  { type: SpanType.CHANNEL_MENTION, channelId: random.id },
  { type: SpanType.PLAINTEXT, text: ' ' },
  { type: SpanType.ALIAS_MENTION, text: '@mods', aliasId: 'al-1' },
];

beforeEach(() => {
  saved = undefined;
  queryClient = createTestQueryClient();
  queryClient.setDefaultOptions({ queries: { retry: false, gcTime: Infinity } });
  queryClient.setQueryData(
    channelsControllerFindAllForCommunityQueryKey({ path: { communityId: 'c1' } }),
    [general, random],
  );
  server.use(
    http.get(`${BASE}/api/channels/:id`, () => HttpResponse.json(general)),
    http.get(`${BASE}/api/channels/community/:communityId/mentionable`, () => HttpResponse.json([general, random])),
    http.get(`${BASE}/api/alias-groups/community/:communityId`, () =>
      HttpResponse.json([{ id: 'al-1', name: 'mods' }]),
    ),
    http.patch(`${BASE}/api/messages/:id`, async ({ request }) => {
      saved = ((await request.json()) as { spans: Span[] }).spans;
      return HttpResponse.json(message(saved));
    }),
  );
});

const kept = [
  expect.objectContaining({ type: SpanType.CHANNEL_MENTION, channelId: random.id }),
  expect.objectContaining({ type: SpanType.ALIAS_MENTION, aliasId: 'al-1' }),
];

describe('useMessageActions — mentions survive an edit (#831)', () => {
  it('saved unchanged, the channel and alias mentions are still mentions', async () => {
    expect(await save(message(mentions))).toEqual(expect.arrayContaining(kept));
  });

  it('does the same for a thread reply', async () => {
    expect(await save(message(mentions, { parentMessageId: 'p1' }))).toEqual(expect.arrayContaining(kept));
  });

  it('resolves mentions typed during the edit', async () => {
    const spans = await save(message([{ type: SpanType.PLAINTEXT, text: 'see' }]), (text) => `${text} #random @mods`);
    expect(spans).toEqual(expect.arrayContaining(kept));
  });

  it("keeps the message's own mentions when the lists cannot be fetched", async () => {
    server.use(
      http.get(`${BASE}/api/channels/:id`, () => new HttpResponse(null, { status: 500 })),
      http.get(`${BASE}/api/alias-groups/community/:communityId`, () => new HttpResponse(null, { status: 403 })),
    );
    expect(await save(message(mentions))).toEqual(expect.arrayContaining(kept));
  });

  it('saves a DM edit without asking for channel or alias lists', async () => {
    const asked = vi.fn();
    server.use(http.get(`${BASE}/api/channels/:id`, () => (asked(), HttpResponse.json(general))));
    const dm = message([{ type: SpanType.PLAINTEXT, text: 'hi' }], {
      channelId: null,
      directMessageGroupId: 'dm-1',
    });
    expect(await save(dm)).toEqual([expect.objectContaining({ type: SpanType.PLAINTEXT, text: 'hi' })]);
    expect(asked).not.toHaveBeenCalled();
  });
});

describe("useMessageActions — the message's own mentions are read first", () => {
  const user: Span = { type: SpanType.USER_MENTION, text: '@mods', userId: 'u-mods' };
  const channel = (id: string): Span => ({ type: SpanType.CHANNEL_MENTION, channelId: id });
  const text = (value: string): Span => ({ type: SpanType.PLAINTEXT, text: value });
  const channelIds = (spans: Span[] | undefined) =>
    spans?.filter((span) => span.type === SpanType.CHANNEL_MENTION).map((span) => span.channelId);

  const seedChannels = (...names: [string, string][]) =>
    queryClient.setQueryData(
      channelsControllerFindAllForCommunityQueryKey({ path: { communityId: 'c1' } }),
      names.map(([id, name]) => createChannel({ id, communityId: 'c1', name })),
    );
  const serveChannels = (...names: [string, string][]) =>
    server.use(
      http.get(`${BASE}/api/channels/community/:communityId/mentionable`, () =>
        HttpResponse.json(names.map(([id, name]) => createChannel({ id, communityId: 'c1', name }))),
      ),
    );

  it('keeps a user mention that an alias group shares its name with', async () => {
    const spans = await save(message([text('hi '), user]), (value) => `${value}!`);
    expect(spans).toContainEqual(expect.objectContaining({ type: SpanType.USER_MENTION, userId: 'u-mods' }));
    expect(spans?.some((span) => span.type === SpanType.ALIAS_MENTION)).toBe(false);
  });

  it('keeps a renamed channel with a space in its name when a new channel took the old name', async () => {
    seedChannels(['ch-old', 'general old'], ['ch-new', 'general']);
    serveChannels(['ch-old', 'general old'], ['ch-new', 'general']);
    expect(channelIds(await save(message([text('see '), channel('ch-old')])))).toEqual(['ch-old']);
  });

  it('keeps a channel whose name starts with a non-ASCII letter', async () => {
    seedChannels(['ch-intl', 'émoji']);
    serveChannels(['ch-intl', 'émoji']);
    expect(channelIds(await save(message([channel('ch-intl'), text(' here')])))).toEqual(['ch-intl']);
  });

  it('tells #general from #general-chat', async () => {
    seedChannels(['ch-g', 'general'], ['ch-gc', 'general-chat']);
    serveChannels(['ch-g', 'general'], ['ch-gc', 'general-chat']);
    const spans = await save(message([channel('ch-gc'), text(' and '), channel('ch-g')]));
    expect(channelIds(spans)).toEqual(['ch-gc', 'ch-g']);
  });

  it('keeps the name the field was filled with when the channel is renamed mid-edit', async () => {
    const { result } = renderHook(() => useMessageActions(message([channel(random.id)]), 'me'), { wrapper });
    act(() => result.current.handleEditClick());
    act(() => {
      seedChannels([random.id, 'renamed']);
    });
    await act(() => result.current.handleEditSave());
    expect(channelIds(saved)).toEqual([random.id]);
  });
});

describe('useMessageActions — cancel, repeat and unmount during a save', () => {
  /** Holds the channel lookup the lists start with until `release`. */
  function holdLists() {
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    const patched = vi.fn();
    server.use(
      http.get(`${BASE}/api/channels/:id`, async () => {
        await held;
        return HttpResponse.json(general);
      }),
      http.patch(`${BASE}/api/messages/:id`, () => {
        patched();
        return HttpResponse.json(message(mentions));
      }),
    );
    return { release, patched };
  }

  function startEdit() {
    const view = renderHook(() => useMessageActions(message(mentions), 'me'), { wrapper });
    act(() => view.result.current.handleEditClick());
    let first!: Promise<void>;
    act(() => {
      first = view.result.current.handleEditSave();
    });
    return { ...view, first };
  }

  it('sends nothing once cancelled', async () => {
    const { release, patched } = holdLists();
    const { result, first } = startEdit();
    act(() => result.current.handleEditCancel());
    await act(async () => {
      release();
      await first;
    });
    expect(patched).not.toHaveBeenCalled();
  });

  it('sends once for a second Enter', async () => {
    const { release, patched } = holdLists();
    const { result, first } = startEdit();
    await act(async () => {
      const second = result.current.handleEditSave();
      release();
      await Promise.all([first, second]);
    });
    expect(patched).toHaveBeenCalledTimes(1);
  });

  it('still saves when the screen is left right after Enter', async () => {
    const { release, patched } = holdLists();
    const { unmount, first } = startEdit();
    unmount();
    release();
    await first;
    expect(patched).toHaveBeenCalledTimes(1);
  });
});

describe('useMessageActions — the length of an edit is what is sent', () => {
  // A channel mention counts as `#unknown-channel` (16), the typed `#random` as 7.
  const short = message([{ type: SpanType.PLAINTEXT, text: 'a' }]);

  function edit() {
    queryClient.setQueryData(instanceControllerGetPublicSettingsQueryKey(), { maxMessageLength: 10 } as never);
    const view = renderHook(() => useMessageActions(short, 'me'), { wrapper });
    act(() => view.result.current.handleEditClick());
    return view;
  }

  it('counts a newly typed #channel as a mention when the lists are cached', () => {
    queryClient.setQueryData(channelsControllerFindOneQueryKey({ path: { id: general.id } }), general as never);
    queryClient.setQueryData(
      channelsControllerGetMentionableChannelsQueryKey({ path: { communityId: 'c1' } }),
      [random] as never,
    );
    queryClient.setQueryData(aliasGroupsControllerGetCommunityAliasGroupsQueryKey({ path: { communityId: 'c1' } }), []);
    const { result } = edit();
    act(() => result.current.setEditText('#random'));
    expect(result.current.editLength.remaining).toBe(-6);
  });

  it('refuses an edit that is over once the lists arrive', async () => {
    const { result } = edit();
    act(() => result.current.setEditText('#random'));
    expect(result.current.editLength.over).toBe(false);
    await act(() => result.current.handleEditSave());
    expect(saved).toBeUndefined();
    expect(result.current.editError).toBe('Your message is 6 characters too long');
  });
});
