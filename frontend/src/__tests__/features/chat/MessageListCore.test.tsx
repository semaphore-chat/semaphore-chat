import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, act, fireEvent } from '@testing-library/react';
import MessageListCore, {
  type MessageListCoreHandle,
  type MessageRowContext,
} from '../../../features/chat/MessageListCore';
import { createMessage, resetFactoryCounter } from '../../test-utils/factories';
import type { Message } from '../../../types/message.type';

// jsdom has no layout: VList renders its children into a plain div and
// exposes a controllable handle.
const fakeHandle = {
  scrollToIndex: vi.fn(),
  scrollTo: vi.fn(),
  findItemIndex: vi.fn(() => 0),
  getItemOffset: vi.fn((index: number) => index * 100),
  scrollOffset: 0,
  scrollSize: 1000,
  viewportSize: 400,
};
vi.mock('virtua', async () => {
  const ReactMod = await import('react');
  return {
    VList: ReactMod.forwardRef((props: Record<string, unknown>, ref: React.Ref<unknown>) => {
      ReactMod.useImperativeHandle(ref, () => fakeHandle, []);
      return (
        <div data-testid="vlist" role={props.role as string} aria-label={props['aria-label'] as string}>
          {props.children as React.ReactNode}
        </div>
      );
    }),
  };
});

/** A plain-div row: no MUI, no classic components. */
function renderRow(message: Message, ctx: MessageRowContext) {
  return (
    <>
      {ctx.showDaySeparator && <div data-testid={`day-${message.id}`} />}
      {ctx.showUnreadDivider && <div data-testid="unread">{ctx.unreadCount} new</div>}
      <div
        role="button"
        data-testid={`row-${message.id}`}
        data-row-focus-target
        data-grouped={ctx.grouped}
        data-highlighted={ctx.isHighlighted}
        tabIndex={ctx.isRovingFocused ? 0 : -1}
        onKeyDown={(event) => ctx.onRovingKeyDown(event, ctx.index)}
        onFocus={() => ctx.onRovingFocus(ctx.index)}
      >
        {message.id}
      </div>
    </>
  );
}

const sentAt = (minute: number) => new Date(2026, 10, 16, 9, minute).toISOString();

describe('MessageListCore', () => {
  beforeEach(() => {
    resetFactoryCounter();
    fakeHandle.scrollToIndex.mockClear();
    fakeHandle.scrollTo.mockClear();
  });

  const baseProps = { isLoadingMore: false, unreadCount: 0, lastReadIndex: -1, renderRow };

  it('renders each message through renderRow inside a listitem of the "Messages" list', () => {
    const messages = [createMessage({ id: 'a' }), createMessage({ id: 'b' })];
    render(<MessageListCore {...baseProps} orderedMessages={messages} />);

    expect(screen.getByRole('list', { name: 'Messages' })).toBeInTheDocument();
    const items = screen.getAllByRole('listitem');
    expect(items.map((item) => item.getAttribute('data-message-id'))).toEqual(['a', 'b']);
    expect(screen.getByTestId('row-a').closest('[role="listitem"]')).toBe(items[0]);
    // The typing-indicator spacer sits in the newest row only.
    expect(items[1].querySelector('[data-testid="typing-indicator-spacer"]')).not.toBeNull();
    expect(items[0].querySelector('[data-testid="typing-indicator-spacer"]')).toBeNull();
  });

  it('passes grouping, the day separator, the unread divider and the highlight in ctx', () => {
    const messages = [
      createMessage({ id: 'a', authorId: 'u-1', sentAt: sentAt(0) }),
      createMessage({ id: 'b', authorId: 'u-1', sentAt: sentAt(1) }),
      createMessage({ id: 'c', authorId: 'u-1', sentAt: sentAt(2) }),
      createMessage({ id: 'd', authorId: 'u-1', sentAt: sentAt(3) }),
    ];
    render(
      <MessageListCore
        {...baseProps}
        orderedMessages={messages}
        unreadCount={2}
        lastReadIndex={1}
        highlightMessageId="d"
        highlightSeq={1}
      />,
    );

    expect(screen.getByTestId('day-a')).toBeInTheDocument();
    expect(screen.queryByTestId('day-b')).toBeNull();
    expect(screen.getByTestId('row-a').dataset.grouped).toBe('false');
    expect(screen.getByTestId('row-b').dataset.grouped).toBe('true');
    // The divider goes above the first unread and breaks the run.
    expect(screen.getByTestId('unread')).toHaveTextContent('2 new');
    expect(screen.getByTestId('unread').closest('[role="listitem"]')?.getAttribute('data-message-id')).toBe('c');
    expect(screen.getByTestId('row-c').dataset.grouped).toBe('false');
    expect(screen.getByTestId('row-d').dataset.grouped).toBe('true');
    expect(screen.getByTestId('row-d').dataset.highlighted).toBe('true');
    expect(screen.getByTestId('row-a').dataset.highlighted).toBe('false');
  });

  it('shows the page-load indicators from the render props only while loading', () => {
    const messages = [createMessage({ id: 'a' })];
    const props = {
      ...baseProps,
      orderedMessages: messages,
      renderLoadingOlder: () => <div data-testid="older" />,
      renderLoadingNewer: () => <div data-testid="newer" />,
    };
    const { rerender } = render(<MessageListCore {...props} />);
    expect(screen.queryByTestId('older')).toBeNull();
    expect(screen.queryByTestId('newer')).toBeNull();

    rerender(<MessageListCore {...props} isLoadingMore isLoadingNewer />);
    expect(screen.getByTestId('older')).toBeInTheDocument();
    expect(screen.getByTestId('newer')).toBeInTheDocument();
  });

  it('keeps one Tab stop on the newest row and moves it with the arrow keys', async () => {
    const messages = [createMessage({ id: 'a' }), createMessage({ id: 'b' }), createMessage({ id: 'c' })];
    render(<MessageListCore {...baseProps} orderedMessages={messages} />);

    expect(screen.getByTestId('row-c')).toHaveAttribute('tabindex', '0');
    expect(screen.getByTestId('row-a')).toHaveAttribute('tabindex', '-1');

    const row = screen.getByTestId('row-c');
    act(() => row.focus());
    fireEvent.keyDown(row, { key: 'ArrowUp' });
    await vi.waitFor(() => expect(screen.getByTestId('row-b')).toHaveFocus());
    expect(screen.getByTestId('row-b')).toHaveAttribute('tabindex', '0');
    expect(fakeHandle.scrollToIndex).toHaveBeenCalledWith(1, { align: 'nearest' });
  });

  it('calls onEscapeToInput on Escape in a row', () => {
    const onEscapeToInput = vi.fn();
    render(<MessageListCore {...baseProps} orderedMessages={[createMessage({ id: 'a' })]} onEscapeToInput={onEscapeToInput} />);

    fireEvent.keyDown(screen.getByTestId('row-a'), { key: 'Escape' });
    expect(onEscapeToInput).toHaveBeenCalledTimes(1);
  });

  it('keeps the imperative handle: scrollToBottom and scrollToMessage', () => {
    const ref = React.createRef<MessageListCoreHandle>();
    const messages = [createMessage({ id: 'a' }), createMessage({ id: 'b' }), createMessage({ id: 'c' })];
    render(<MessageListCore {...baseProps} ref={ref} orderedMessages={messages} />);
    fakeHandle.scrollToIndex.mockClear();

    act(() => ref.current!.scrollToBottom());
    expect(fakeHandle.scrollToIndex).toHaveBeenLastCalledWith(2, { align: 'end' });

    act(() => ref.current!.scrollToMessage('b'));
    expect(fakeHandle.scrollToIndex).toHaveBeenLastCalledWith(1, { align: 'nearest' });

    fakeHandle.scrollToIndex.mockClear();
    act(() => ref.current!.scrollToMessage('missing'));
    expect(fakeHandle.scrollToIndex).not.toHaveBeenCalled();
  });

  describe('the reader scrolls while the list is going to a row', () => {
    /** Runs animation frames one at a time. */
    let frames: Map<number, FrameRequestCallback>;
    /** `performance.now()`, which only moves when a test says so. */
    let clock: number;
    /** The reader's input stops for longer than the list waits. */
    const quiet = () =>
      act(() => {
        clock += 200;
        vi.advanceTimersByTime(200);
      });
    const finger = (type: 'touchStart' | 'touchMove' | 'touchEnd', clientX: number, clientY: number) =>
      fireEvent[type](screen.getByTestId('row-b'), { touches: type === 'touchEnd' ? [] : [{ clientX, clientY }] });
    const drag = (x: number, y: number) => {
      finger('touchStart', 100, 100);
      finger('touchMove', 100 + x, 100 + y);
      finger('touchEnd', 100 + x, 100 + y);
    };
    const frame = () =>
      act(() => {
        const due = [...frames.values()];
        frames.clear();
        due.forEach((callback) => callback(0));
      });
    beforeEach(() => {
      frames = new Map();
      clock = 1000;
      vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
      vi.spyOn(performance, 'now').mockImplementation(() => clock);
      let id = 0;
      vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
        frames.set(++id, callback);
        return id;
      });
      vi.stubGlobal('cancelAnimationFrame', (handle: number) => frames.delete(handle));
    });
    afterEach(() => {
      vi.unstubAllGlobals();
      vi.useRealTimers();
      vi.mocked(performance.now).mockRestore();
    });

    const messages = ['a', 'b', 'c'].map((id) => createMessage({ id }));
    const list = () => screen.getByRole('list', { name: 'Messages' });

    it.each([
      ['a wheel turn up', () => fireEvent.wheel(list(), { deltaY: -100 })],
      ['a touch drag', () => drag(0, 60)],
      ['Page Up', () => fireEvent.keyDown(screen.getByTestId('row-c'), { key: 'PageUp' })],
      ['a press on the scrollbar', () => fireEvent.pointerDown(list())],
    ])('%s ends the scroll to the newest message under way, and the second step does not run', (_name, input) => {
      render(<MessageListCore {...baseProps} orderedMessages={messages} />);
      frame();
      expect(fakeHandle.scrollToIndex).toHaveBeenCalledTimes(1);

      input();
      // virtua's scroll is replaced by one to wherever the reader is, read at each of its steps.
      expect(fakeHandle.scrollTo).toHaveBeenCalledTimes(1);
      const target: unknown = fakeHandle.scrollTo.mock.calls[0][0];
      list().scrollTop = 120;
      expect(Number(target)).toBe(120);
      list().scrollTop = 80;
      expect(Number(target)).toBe(80);

      frame();
      expect(fakeHandle.scrollToIndex).toHaveBeenCalledTimes(1);
      // Nothing of ours is under way any more: the next input has nothing to end.
      input();
      expect(fakeHandle.scrollTo).toHaveBeenCalledTimes(1);
    });

    it.each([
      ['a wheel turn down at the newest message', () => fireEvent.wheel(list(), { deltaY: 100 })],
      ['a sideways wheel turn', () => fireEvent.wheel(list(), { deltaX: 100 })],
      ['a zoom (Ctrl + wheel)', () => fireEvent.wheel(list(), { deltaY: -100, ctrlKey: true })],
      ['Page Down at the newest message', () => fireEvent.keyDown(screen.getByTestId('row-c'), { key: 'PageDown' })],
      ['a press on a row', () => fireEvent.pointerDown(screen.getByTestId('row-b'))],
    ])('%s does not', (_name, input) => {
      render(<MessageListCore {...baseProps} orderedMessages={messages} />);
      frame();
      input();
      frame();
      expect(fakeHandle.scrollTo).not.toHaveBeenCalled();
      expect(fakeHandle.scrollToIndex).toHaveBeenCalledTimes(2);
    });

    it.each([
      ['Space', () => fireEvent.keyDown(screen.getByTestId('row-c'), { key: ' ' })],
      ['Shift+Space', () => fireEvent.keyDown(screen.getByTestId('row-c'), { key: ' ', shiftKey: true })],
    ])('%s scrolls like the page keys', (name, input) => {
      // The app's rows are not buttons (this file's `renderRow` is).
      const plainRow = (message: Message) => <div data-testid={`row-${message.id}`}>{message.id}</div>;
      render(<MessageListCore {...baseProps} orderedMessages={messages} renderRow={plainRow} />);
      frame();
      input();
      // Space goes down, where there is nowhere to go at the newest message.
      expect(fakeHandle.scrollTo).toHaveBeenCalledTimes(name === 'Space' ? 0 : 1);
    });

    it('Space on a button or in a field does not scroll', () => {
      render(
        <MessageListCore
          {...baseProps}
          orderedMessages={messages}
          renderRow={(message) => (
            <div>
              <button type="button">act {message.id}</button>
              <input aria-label={`edit ${message.id}`} />
            </div>
          )}
        />,
      );
      frame();
      fireEvent.keyDown(screen.getByText('act a'), { key: ' ', shiftKey: true });
      fireEvent.keyDown(screen.getByLabelText('edit a'), { key: ' ', shiftKey: true });
      expect(fakeHandle.scrollTo).not.toHaveBeenCalled();
    });

    it.each([
      ['a wheel turn', () => fireEvent.wheel(list(), { deltaY: -100 })],
      ['a touch drag', () => drag(0, 60)],
      ['Page Up', () => fireEvent.keyDown(screen.getByTestId('row-c'), { key: 'PageUp' })],
    ])('with no scroll of ours under way, %s calls nothing', (_name, input) => {
      render(<MessageListCore {...baseProps} orderedMessages={messages} />);
      frame();
      frame();
      clock += 1000;
      input();
      expect(fakeHandle.scrollTo).not.toHaveBeenCalled();
    });

    it.each([
      ['a wheel turn of 1px', () => fireEvent.wheel(list(), { deltaY: -1 })],
      ['a finger that barely moves', () => drag(0, 4)],
    ])('after %s the list finishes going to the newest message', (_name, input) => {
      render(<MessageListCore {...baseProps} orderedMessages={messages} />);
      frame();
      input();
      frame();
      fakeHandle.scrollToIndex.mockClear();
      quiet();
      expect(fakeHandle.scrollToIndex).toHaveBeenCalledWith(2, { align: 'end' });
    });

    it('small wheel steps that add up leave the reader where they are', () => {
      render(<MessageListCore {...baseProps} orderedMessages={messages} />);
      frame();
      for (let i = 0; i < 30; i++) fireEvent.wheel(list(), { deltaY: -2 });
      fakeHandle.scrollToIndex.mockClear();
      quiet();
      expect(fakeHandle.scrollToIndex).not.toHaveBeenCalled();
    });

    it('a sideways touch drag, and a wheel turn that a scroller in a row takes, are not the list\'s', () => {
      render(<MessageListCore {...baseProps} orderedMessages={messages} />);
      frame();
      drag(-80, 5);
      const row = screen.getByTestId('row-b');
      row.style.overflowY = 'auto';
      Object.defineProperty(row, 'scrollHeight', { value: 500 });
      Object.defineProperty(row, 'clientHeight', { value: 100 });
      row.scrollTop = 200;
      fireEvent.wheel(row, { deltaY: -100 });
      expect(fakeHandle.scrollTo).not.toHaveBeenCalled();
    });

    it('a jump to a message does not go back to it once the reader scrolls', () => {
      const { rerender } = render(<MessageListCore {...baseProps} orderedMessages={messages} />);
      frame();
      frame();
      fakeHandle.scrollToIndex.mockClear();
      rerender(
        <MessageListCore {...baseProps} orderedMessages={messages} highlightMessageId="a" highlightSeq={1} />,
      );
      frame();
      expect(fakeHandle.scrollToIndex).toHaveBeenCalledWith(0, { align: 'center' });
      fireEvent.wheel(list(), { deltaY: -100 });
      frame();
      expect(fakeHandle.scrollToIndex).toHaveBeenCalledTimes(1);
      expect(fakeHandle.scrollTo).toHaveBeenCalledTimes(1);
    });
  });

  describe('the unread divider report', () => {
    const frames: FrameRequestCallback[] = [];
    const run = () => act(() => frames.splice(0).forEach((frame) => frame(0)));
    beforeEach(() => {
      frames.length = 0;
      vi.stubGlobal('requestAnimationFrame', (frame: FrameRequestCallback) => frames.push(frame));
      vi.stubGlobal('cancelAnimationFrame', () => undefined);
    });
    afterEach(() => {
      vi.unstubAllGlobals();
      fakeHandle.scrollOffset = 0;
    });
    const messages = Array.from({ length: 10 }, (_, i) => createMessage({ id: `u-${i}` }));

    it.each([
      // Rows are 100 px apart; the view (400 px) is at the end of the content (1000 px).
      ['above', 1],
      ['visible', 6],
    ] as const)('says %s once the list is positioned, not before', (expected, lastRead) => {
      const report = vi.fn();
      render(
        <MessageListCore {...baseProps} orderedMessages={messages} unreadCount={8} lastReadIndex={lastRead} onUnreadDividerPosition={report} />,
      );
      expect(report).not.toHaveBeenCalled();
      fakeHandle.scrollOffset = 600;
      run();
      run();
      run();
      expect(report).toHaveBeenLastCalledWith(expected);
    });

    it('says nothing while a scroll to the newest is still on its way', () => {
      const report = vi.fn();
      render(
        <MessageListCore {...baseProps} orderedMessages={messages} unreadCount={8} lastReadIndex={1} onUnreadDividerPosition={report} />,
      );
      run();
      run();
      run();
      // Still at the top (offset 0) with the divider "in view", but the list is pinned to the end.
      expect(report).not.toHaveBeenCalled();
    });
  });
});
