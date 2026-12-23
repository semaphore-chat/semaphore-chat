/**
 * MessageListCore pages on a condition, not on a scroll event: a list that fits (or rests at an edge) loads the next
 * page by itself, stops at the conversation's start, does not loop on a failure and loads nothing while hidden.
 */
import React from 'react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, act, fireEvent } from '@testing-library/react';
import MessageListCore, { type MessageRowContext } from '../../../features/chat/MessageListCore';
import { createMessage, resetFactoryCounter } from '../../test-utils/factories';
import type { Message } from '../../../types/message.type';

const fake = vi.hoisted(() => ({
  handle: {
    scrollToIndex: vi.fn(),
    findItemIndex: vi.fn((offset: number) => Math.floor(offset / 100)),
    getItemOffset: vi.fn((index: number) => index * 100),
    scrollOffset: 0,
    scrollSize: 400,
    viewportSize: 400,
  },
}));
vi.mock('virtua', async () => {
  const ReactMod = await import('react');
  return {
    VList: ReactMod.forwardRef((props: Record<string, unknown>, ref: React.Ref<unknown>) => {
      ReactMod.useImperativeHandle(ref, () => fake.handle, []);
      return <div role={props.role as string}>{props.children as React.ReactNode}</div>;
    }),
  };
});

const renderRow = (message: Message, _ctx: MessageRowContext) => <div>{message.id}</div>;
const messages = (n: number, from = 0) => Array.from({ length: n }, (_, i) => createMessage({ id: `m${from + i}` }));
const frames = async () => {
  for (let i = 0; i < 6; i++) {
    await act(async () => {
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
    });
  }
};
const base = { isLoadingMore: false, unreadCount: 0, lastReadIndex: -1, renderRow };

describe('MessageListCore paging', () => {
  beforeEach(() => {
    resetFactoryCounter();
    Object.assign(fake.handle, { scrollOffset: 0, scrollSize: 400, viewportSize: 400 });
  });

  it('a list that fits loads older pages without any scroll, and stops at the start', async () => {
    const onLoadMore = vi.fn(async () => undefined);
    const { rerender } = render(
      <MessageListCore {...base} orderedMessages={messages(3, 3)} continuationToken="t1" onLoadMore={onLoadMore} />,
    );
    await frames();
    expect(onLoadMore).toHaveBeenCalled();

    onLoadMore.mockClear();
    rerender(<MessageListCore {...base} orderedMessages={messages(6)} onLoadMore={onLoadMore} />);
    await frames();
    expect(onLoadMore).not.toHaveBeenCalled();
  });

  it('a list resting far from the top loads nothing', async () => {
    Object.assign(fake.handle, { scrollSize: 3000, scrollOffset: 2600 });
    const onLoadMore = vi.fn(async () => undefined);
    render(<MessageListCore {...base} orderedMessages={messages(30)} continuationToken="t1" onLoadMore={onLoadMore} />);
    await frames();
    expect(onLoadMore).not.toHaveBeenCalled();
  });

  it('a hidden (zero-height) list loads nothing', async () => {
    fake.handle.viewportSize = 0;
    const onLoadMore = vi.fn(async () => undefined);
    render(<MessageListCore {...base} orderedMessages={messages(3)} continuationToken="t1" onLoadMore={onLoadMore} />);
    await frames();
    expect(onLoadMore).not.toHaveBeenCalled();
  });

  it('a request that brings nothing is not repeated without end', async () => {
    const onLoadMore = vi.fn(async () => undefined);
    render(<MessageListCore {...base} orderedMessages={messages(3)} continuationToken="t1" onLoadMore={onLoadMore} />);
    await frames();
    await frames();
    expect(onLoadMore.mock.calls.length).toBeLessThanOrEqual(3);
  });

  it('after a failure it asks for nothing by itself and offers a retry that loads', async () => {
    const onLoadMore = vi.fn(async () => undefined);
    render(
      <MessageListCore
        {...base}
        orderedMessages={messages(3)}
        continuationToken="t1"
        onLoadMore={onLoadMore}
        olderFailed
        renderLoadFailed={(edge, retry) => <button onClick={retry}>retry {edge}</button>}
      />,
    );
    await frames();
    expect(onLoadMore).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'retry top' }));
    expect(onLoadMore).toHaveBeenCalledTimes(1);
  });

  it('a thread opened at its start that fits loads the next page', async () => {
    const onLoadNewer = vi.fn(async () => undefined);
    render(<MessageListCore {...base} orderedMessages={messages(3)} startAt="start" hasNewer onLoadNewer={onLoadNewer} />);
    await frames();
    expect(onLoadNewer).toHaveBeenCalled();
  });
});
