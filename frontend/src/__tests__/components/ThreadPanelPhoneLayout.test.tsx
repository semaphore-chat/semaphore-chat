/**
 * Phone (full-screen) thread layout: the original message scrolls with the
 * replies instead of being pinned above them, and the thread opens at the
 * top, so the first reply sits fully below the original message. The
 * tablet/desktop drawer keeps the pinned original message and still opens
 * scrolled to the newest loaded reply.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { renderWithProviders } from '../test-utils';
import { createMessage } from '../test-utils/factories';
import { ThreadPanel } from '../../components/Thread/ThreadPanel';
import type { Message } from '../../types/message.type';

const repliesState = vi.hoisted(() => ({
  replies: [] as Message[],
  isLoading: false,
  error: null as Error | null,
  continuationToken: null as string | null,
}));
/** The mocked input's send and the next page's fetch: each test says how they end. */
const pending = vi.hoisted(() => ({
  sendDone: undefined as ((sent: boolean) => void) | void,
  failPage: undefined as (() => void) | undefined,
}));
vi.mock('../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  threadsControllerGetReplies: vi.fn(
    () => new Promise((_, reject) => void (pending.failPage = () => reject(new Error('down')))),
  ),
}));

vi.mock('../../hooks/useResponsive', () => ({
  useResponsive: () => ({ shouldUseTouchUI: true }),
}));
vi.mock('../../contexts/ThreadPanelContext', () => ({
  useThreadPanel: () => ({ openThreadId: 'p1', openThread: vi.fn(), closeThread: vi.fn() }),
}));
vi.mock('../../hooks/useThreadReplies', () => ({
  useThreadReplies: () => ({
    replies: repliesState.replies,
    continuationToken: repliesState.continuationToken,
    isLoading: repliesState.isLoading,
    error: repliesState.error,
    refetch: vi.fn(),
  }),
}));
vi.mock('../../hooks/useThreadSubscription', () => ({
  useThreadSubscription: () => ({ isSubscribed: false, toggleSubscription: vi.fn() }),
}));
vi.mock('../../components/Message/MessageComponent', () => ({
  default: ({ message }: { message: { id: string } }) => <div data-testid={`message-${message.id}`}>{message.id}</div>,
}));
vi.mock('../../components/Thread/ThreadMessageInput', () => ({
  default: ({ onSend }: { onSend?: () => ((sent: boolean) => void) | void }) => (
    <button data-testid="thread-input" onClick={() => void (pending.sendDone = onSend?.())}>
      send
    </button>
  ),
}));

const parent = createMessage({ id: 'p1' });
const replies = [createMessage({ id: 'r1' }), createMessage({ id: 'r2' }), createMessage({ id: 'r3' })];
const scrollIntoView = vi.fn();

function precedes(a: Element, b: Element): boolean {
  return Boolean(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
}

describe('ThreadPanel phone layout (first reply below the original message)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    repliesState.replies = replies;
    repliesState.isLoading = false;
    repliesState.error = null;
    repliesState.continuationToken = null;
    pending.sendDone = undefined;
    pending.failPage = undefined;
    Element.prototype.scrollIntoView = scrollIntoView;
  });

  it('puts the original message inside the reply scroller, ahead of the first reply', () => {
    renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);

    const scroller = screen.getByTestId('thread-scroll');
    const original = within(scroller).getByTestId('thread-original-message');
    expect(within(original).getByText('Original message')).toBeInTheDocument();
    expect(within(original).getByTestId('message-p1')).toBeInTheDocument();

    const firstReply = within(scroller).getByTestId('message-r1');
    // In the same scroll flow and before it: it can't sit on top of the reply.
    expect(original.contains(firstReply)).toBe(false);
    expect(precedes(original, firstReply)).toBe(true);
  });

  it('keeps the original message pinned above the scroller in the tablet/desktop drawer', () => {
    renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" />);

    const scroller = screen.getByTestId('thread-scroll');
    const original = screen.getByTestId('thread-original-message');
    expect(scroller.contains(original)).toBe(false);
    expect(precedes(original, scroller)).toBe(true);
    expect(within(scroller).getByTestId('message-r1')).toBeInTheDocument();
  });

  it('opens at the top on phones instead of scrolling to the last reply', () => {
    renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);
    expect(scrollIntoView).not.toHaveBeenCalled();
  });

  it('opens at the top on phones when the replies arrive after loading', () => {
    repliesState.replies = [];
    repliesState.isLoading = true;
    const { rerender } = renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);

    repliesState.replies = replies;
    repliesState.isLoading = false;
    rerender(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);

    expect(screen.getByTestId('message-r1')).toBeInTheDocument();
    expect(scrollIntoView).not.toHaveBeenCalled();
  });

  it('still scrolls down on phones when a new reply arrives after the thread opened', () => {
    const { rerender } = renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);
    expect(scrollIntoView).not.toHaveBeenCalled();

    repliesState.replies = [...replies, createMessage({ id: 'r4' })];
    rerender(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);

    expect(scrollIntoView).toHaveBeenCalledTimes(1);
  });

  it('does not move a reader who scrolled up when missed replies arrive, until they are back at the end', () => {
    const view = renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" />);
    const scroller = screen.getByTestId('thread-scroll');
    Object.defineProperty(scroller, 'scrollHeight', { configurable: true, value: 1000 });
    Object.defineProperty(scroller, 'clientHeight', { configurable: true, value: 400 });
    fireEvent.scroll(scroller, { target: { scrollTop: 600 } });
    fireEvent.scroll(scroller, { target: { scrollTop: 200 } });
    scrollIntoView.mockClear();

    repliesState.replies = [...replies, createMessage({ id: 'r4' })];
    view.rerender(<ThreadPanel parentMessage={parent} channelId="ch1" />);
    expect(scrollIntoView).not.toHaveBeenCalled();

    fireEvent.scroll(scroller, { target: { scrollTop: 600 } });
    repliesState.replies = [...repliesState.replies, createMessage({ id: 'r5' })];
    view.rerender(<ThreadPanel parentMessage={parent} channelId="ch1" />);
    expect(scrollIntoView).toHaveBeenCalledTimes(1);
  });

  it('opens a different thread at the top again on phones', () => {
    const { rerender } = renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);

    repliesState.replies = [createMessage({ id: 'q1' })];
    rerender(<ThreadPanel parentMessage={createMessage({ id: 'p2' })} channelId="ch1" fullScreen />);

    expect(scrollIntoView).not.toHaveBeenCalled();
  });

  it('opens at the top on phones when the replies arrive after a failed load and Retry', () => {
    repliesState.replies = [];
    repliesState.isLoading = true;
    const { rerender } = renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);

    // First load fails: no data, not loading, error set.
    repliesState.isLoading = false;
    repliesState.error = new Error('500');
    rerender(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);

    // Retry: pending again (no data), then the replies arrive.
    repliesState.isLoading = true;
    repliesState.error = null;
    rerender(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);
    repliesState.replies = replies;
    repliesState.isLoading = false;
    rerender(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);

    expect(screen.getByTestId('message-r1')).toBeInTheDocument();
    expect(scrollIntoView).not.toHaveBeenCalled();
  });

  it('does not scroll an open thread when the layout crosses the phone breakpoint', () => {
    const { rerender } = renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);

    rerender(<ThreadPanel parentMessage={parent} channelId="ch1" />);
    rerender(<ThreadPanel parentMessage={parent} channelId="ch1" fullScreen />);

    expect(scrollIntoView).not.toHaveBeenCalled();
  });

  it('keeps opening the drawer scrolled to the newest loaded reply', () => {
    renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" />);
    expect(scrollIntoView).toHaveBeenCalled();
  });

  /** The drawer with its reader scrolled up; `arrive` adds a reply, `scrollTo` moves the reader. */
  function openScrolledUp() {
    const view = renderWithProviders(<ThreadPanel parentMessage={parent} channelId="ch1" />);
    const scroller = screen.getByTestId('thread-scroll');
    Object.defineProperty(scroller, 'scrollHeight', { configurable: true, value: 1000 });
    Object.defineProperty(scroller, 'clientHeight', { configurable: true, value: 400 });
    const scrollTo = (scrollTop: number) => fireEvent.scroll(scroller, { target: { scrollTop } });
    scrollTo(600);
    scrollTo(200);
    scrollIntoView.mockClear();
    const arrive = (id: string) => {
      repliesState.replies = [...repliesState.replies, createMessage({ id })];
      view.rerender(<ThreadPanel parentMessage={parent} channelId="ch1" />);
    };
    return { arrive, scrollTo };
  }
  const send = () => fireEvent.click(screen.getByTestId('thread-input'));
  const finishSend = (sent: boolean) => act(() => void pending.sendDone?.(sent));
  const loadMore = () => fireEvent.click(screen.getByRole('button', { name: 'Load more replies' }));
  const failPage = async () => {
    await waitFor(() => expect(pending.failPage).toBeDefined());
    await act(async () => pending.failPage?.());
  };

  it('scrolls to a sent reply for a reader who had scrolled up, even before the ack', () => {
    const { arrive } = openScrolledUp();
    send();
    arrive('r4');
    expect(scrollIntoView).toHaveBeenCalledTimes(1);
    finishSend(true);
    arrive('r5');
    expect(scrollIntoView).toHaveBeenCalledTimes(2);
  });

  it('scrolls to the end after "Load more replies"', () => {
    repliesState.continuationToken = 'r3';
    const { arrive } = openScrolledUp();
    loadMore();
    arrive('r4');
    expect(scrollIntoView).toHaveBeenCalledTimes(1);
  });

  it('leaves a reader who scrolled up where they were after a failed send', () => {
    const { arrive } = openScrolledUp();
    send();
    finishSend(false);
    arrive('r4');
    expect(scrollIntoView).not.toHaveBeenCalled();
  });

  it('leaves a reader who scrolled up where they were after a failed page load', async () => {
    repliesState.continuationToken = 'r3';
    const { arrive } = openScrolledUp();
    loadMore();
    await failPage();
    arrive('r4');
    expect(scrollIntoView).not.toHaveBeenCalled();
  });

  it('lets a scroll made during a send win over it', () => {
    const { arrive, scrollTo } = openScrolledUp();
    send();
    scrollTo(100);
    arrive('r4');
    finishSend(true);
    arrive('r5');
    expect(scrollIntoView).not.toHaveBeenCalled();
  });

  it('keeps following a reader who got to the end during a send that then failed', () => {
    const { arrive, scrollTo } = openScrolledUp();
    send();
    scrollTo(600);
    finishSend(false);
    arrive('r4');
    expect(scrollIntoView).toHaveBeenCalledTimes(1);
  });
});
