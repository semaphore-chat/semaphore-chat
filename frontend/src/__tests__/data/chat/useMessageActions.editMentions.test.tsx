/** #831: saving an edit keeps the message's #channel and alias mentions. */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import React from 'react';
import { renderHook, act } from '@testing-library/react';
import { QueryClientProvider, type QueryClient } from '@tanstack/react-query';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { useMessageActions } from '../../../data/chat/useMessageActions';
import { channelsControllerFindAllForCommunityQueryKey } from '../../../api-client/@tanstack/react-query.gen';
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
