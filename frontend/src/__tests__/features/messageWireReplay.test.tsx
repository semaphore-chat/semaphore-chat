import { describe, it, expect, vi, beforeEach } from 'vitest';
import { QueryClient, type InfiniteData } from '@tanstack/react-query';
import { screen } from '@testing-library/react';
import { renderWithProviders } from '../test-utils';
import { KitProvider } from '../../kit';
import { FileCacheProvider } from '../../contexts/AvatarCacheContext';
import { ChatRow, ChatRowContext, type ChatRowShared } from '../../shell/lounge/screens/chat/ChatRow';
import { createEditingStore } from '../../data/chat/editingStore';
import { handlerRegistry } from '../../socket-hub/handlers';
import { channelMessagesQueryKey, messageQueryKeyForContext } from '../../utils/messageQueryKeys';
import recorded from '../fixtures/message-wire-payloads.json';

/**
 * What a server sends today, recorded from the real backend by
 * backend/test/message-wire-contract.e2e-spec.ts (RECORD_WIRE_PAYLOADS=1, then
 * copy the file here), through the real socket handlers and the real message
 * renderer (the chat's `ChatRow`). Also run against an older client's checkout before changing the
 * wire shape: it only uses what those clients already had.
 */
vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

/** One message as the channel chat draws it. */
function renderRow(message: unknown) {
  const noop = () => undefined;
  const shared: ChatRowShared = {
    me: 'user-1',
    communityId: 'community-1',
    writable: true,
    segments: {},
    showMessage: noop,
    openPath: noop,
    opener: { open: noop, download: noop, isBusy: () => false, subscribe: () => noop },
    openActions: noop,
    pointerFirst: false,
    pickReaction: noop,
    openViewer: noop,
    showReactions: noop,
    editing: createEditingStore(),
    retrySend: async () => undefined,
    removeFailed: noop,
  };
  return renderWithProviders(
    <FileCacheProvider>
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <ChatRowContext value={shared}>
        <ChatRow
          message={message as never}
          index={0}
          grouped={false}
          dayShownAbove
          showDaySeparator={false}
          showUnreadDivider={false}
          isHighlighted={false}
          tabStop
          onRovingKeyDown={noop}
          onRovingFocus={noop}
        />
      </ChatRowContext>
    </KitProvider>
    </FileCacheProvider>,
  );
}

interface WireMessage {
  id: string;
  channelId: string | null;
  directMessageGroupId: string | null;
  spans: { text: string | null }[];
  attachments: { filename: string }[];
  webhook: { name: string } | null;
  deletedAt: string | null;
}
type Page = { messages: WireMessage[] };

interface RecordedPayload {
  message?: WireMessage & { editedAt?: string | null };
  reply?: WireMessage;
}

const events = recorded.events as { event: string; payload: RecordedPayload }[];

/** Every whole message the server sent, on the socket and in REST responses. */
const messages: WireMessage[] = [
  ...events.flatMap((e) => (e.payload.message ? [e.payload.message] : e.payload.reply ? [e.payload.reply] : [])),
  ...(recorded.responses as unknown as { component: string; body: WireMessage & Page & { replies: WireMessage[] } }[]).flatMap((r) => {
    if (r.component === 'MessageDto') return [r.body];
    if (r.component === 'CommunitySearchResultDto') return [r.body];
    if (r.component === 'PaginatedMessagesResponseDto' || r.component === 'AnchoredMessagesResponseDto') {
      return r.body.messages;
    }
    if (r.component === 'ThreadRepliesResponseDto') return r.body.replies;
    return [];
  }),
];

function seed(queryClient: QueryClient, key: readonly unknown[]) {
  if (queryClient.getQueryData(key)) return;
  queryClient.setQueryData<InfiniteData<Page>>(key, {
    pages: [{ messages: [] }],
    pageParams: [''],
  });
}

describe('replaying recorded server payloads', () => {
  let queryClient: QueryClient;

  beforeEach(() => {
    queryClient = new QueryClient();
  });

  it('recorded every kind of message', () => {
    const seen = new Set(events.map((e) => e.event));
    for (const event of ['newMessage', 'newDirectMessage', 'updateMessage', 'deleteMessage', 'newThreadReply']) {
      expect(seen).toContain(event);
    }
    expect(messages.some((m) => m.attachments.length > 0)).toBe(true);
    expect(messages.some((m) => m.webhook)).toBe(true);
    expect(messages.some((m) => m.deletedAt)).toBe(true);
    expect(messages.length).toBeGreaterThan(20);
  });

  it('the socket handlers apply every event without throwing', async () => {
    for (const { event, payload } of events) {
      const message = payload.message;
      if (message) seed(queryClient, messageQueryKeyForContext(message)!);
      const handlers = (handlerRegistry as unknown as Record<string, ((p: unknown, q: QueryClient) => Promise<void>)[]>)[event];
      expect(handlers, event).toBeDefined();
      for (const handler of handlers) await handler(payload, queryClient);
    }

    const first = events.find((e) => e.event === 'newMessage')!.payload.message!;
    const cached = queryClient.getQueryData<InfiniteData<Page>>(channelMessagesQueryKey(first.channelId!));
    const ids = cached!.pages.flatMap((p) => p.messages.map((m) => m.id));
    expect(ids).toContain(first.id);

    const edited = events.find((e) => e.event === 'updateMessage' && e.payload.message?.editedAt)!.payload.message!;
    const row = cached!.pages.flatMap((p) => p.messages).find((m) => m.id === edited.id);
    expect(row?.spans[0].text).toBe('edited');
  });

  it('renders every message the server sent', () => {
    for (const message of messages) {
      const { unmount } = renderRow(message);

      for (const span of message.spans) {
        if (span.text) expect(document.body.textContent).toContain(span.text);
      }
      for (const file of message.attachments) {
        // A picture names its file in its label or alt text, not in visible words.
        expect(document.body.innerHTML).toContain(file.filename);
      }
      if (message.webhook) {
        expect(document.body.textContent).toContain(message.webhook.name);
        // A webhook's post is tagged, so it is not taken for a person's.
        expect(document.body.textContent).toContain('APP');
      }
      unmount();
    }
    expect(screen.queryByText('undefined')).toBeNull();
  });

  it('a blank removed message renders without words', () => {
    const blank = messages.find((m) => m.deletedAt && m.spans.length === 0);
    expect(blank).toBeDefined();

    renderRow(blank);

    expect(document.body.textContent).not.toContain('undefined');
    expect(document.body.textContent).not.toContain('null');
  });
});
