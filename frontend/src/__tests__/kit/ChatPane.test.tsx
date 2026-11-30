import { describe, expect, it, vi } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { ChatPane, clampCallRatio } from '../../kit';

import { renderWithKit } from '../test-utils/renderWithKit';

describe('ChatPane', () => {
  it('draws the header, the list, the floating parts and the composer in that order', () => {
    const { container } = renderWithKit(
      <ChatPane
        header={<h1>head</h1>}
        list={<div>the list</div>}
        typing={<span>typing</span>}
        jump={<button type="button">jump</button>}
        composer={<textarea aria-label="composer" />}
      />,
    );
    const text = container.textContent ?? '';
    expect(text.indexOf('head')).toBeLessThan(text.indexOf('the list'));
    expect(text.indexOf('the list')).toBeLessThan(text.indexOf('typing'));
    expect(screen.getByRole('button', { name: 'jump' })).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'composer' })).toBeInTheDocument();
  });

  it('says new messages politely, and keeps the live region while there is nothing to say', () => {
    const { rerender } = renderWithKit(<ChatPane list={<div />} />);
    const live = screen.getByRole('status');
    expect(live).toHaveAttribute('aria-live', 'polite');
    expect(live).toBeEmptyDOMElement();
    rerender(<ChatPane list={<div />} announcement="2 new messages from aiko" />);
    expect(screen.getByRole('status')).toHaveTextContent('2 new messages from aiko');
  });

  it('leaves out the header and composer rows when there are none', () => {
    renderWithKit(<ChatPane list={<div>only the list</div>} />);
    expect(screen.queryByRole('textbox')).toBeNull();
    expect(screen.getByText('only the list')).toBeInTheDocument();
  });

  it('a cover fills the pane; the conversation stays mounted underneath, inert and silent, and comes back as it was', () => {
    const list = <textarea aria-label="underneath" defaultValue="" />;
    const { rerender } = renderWithKit(
      <ChatPane list={list} announcement="2 new" cover={<ChatPane list={<div>the thread</div>} announcement="" />} />,
    );
    const field = screen.getByLabelText('underneath') as HTMLTextAreaElement;
    expect(field.closest('[inert]')).not.toBeNull();
    expect(screen.getByText('the thread').closest('[inert]')).toBeNull();
    // Hidden live regions say nothing: the covered one is emptied too.
    expect(screen.getAllByRole('status', { hidden: true }).map((live) => live.textContent)).toEqual(['', '']);
    field.value = 'kept';
    rerender(<ChatPane list={list} announcement="2 new" />);
    expect(screen.getByLabelText('underneath')).toBe(field);
    expect(field.value).toBe('kept');
    expect(field.closest('[inert]')).toBeNull();
    expect(screen.getByRole('status')).toHaveTextContent('2 new');
  });

  describe('call slot', () => {
    const pane = (props: Partial<Parameters<typeof ChatPane>[0]> = {}) => (
      <ChatPane
        header={<h1>head</h1>}
        list={<textarea aria-label="the list" />}
        composer={<textarea aria-label="composer" />}
        call={<button type="button">in the call</button>}
        announcement="2 new"
        {...props}
      />
    );

    it('without a call prop there is no separator and nothing changes', () => {
      renderWithKit(<ChatPane list={<div>the list</div>} />);
      expect(screen.queryByRole('separator')).toBeNull();
      expect(screen.queryByTestId('chat-pane-call')).toBeNull();
    });

    it('split: the call sits above the list, with a named separator between them', () => {
      renderWithKit(pane({ callRatio: 0.4 }));
      const call = screen.getByRole('button', { name: 'in the call' });
      const sep = screen.getByRole('separator');
      const list = screen.getByLabelText('the list');
      expect(call.compareDocumentPosition(sep) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
      expect(sep.compareDocumentPosition(list) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
      expect(sep).toHaveAttribute('aria-orientation', 'horizontal');
      expect(sep).toHaveAttribute('aria-valuenow', '40');
      expect(sep).toHaveAccessibleName('Resize the call');
      expect(list.closest('[inert]')).toBeNull();
    });

    it('full: the call fills the pane and the list and composer are hidden and inert, still mounted', () => {
      renderWithKit(pane({ callSize: 'full' }));
      expect(screen.getByLabelText('the list', { selector: 'textarea' }).closest('[inert]')).not.toBeNull();
      expect(screen.getByLabelText('composer').closest('[inert]')).not.toBeNull();
      expect(screen.getByRole('button', { name: 'in the call' }).closest('[inert]')).toBeNull();
      expect(screen.queryByRole('separator')).toBeNull();
      // The covered conversation says nothing.
      expect(screen.getByRole('status', { hidden: true })).toBeEmptyDOMElement();
    });

    it('hidden: nothing of the call is shown or reachable, and it stays mounted', () => {
      renderWithKit(pane({ callSize: 'hidden' }));
      expect(screen.queryByRole('button', { name: 'in the call' })).toBeNull();
      expect(screen.getByRole('button', { name: 'in the call', hidden: true }).closest('[inert]')).not.toBeNull();
      expect(screen.queryByRole('separator')).toBeNull();
      expect(screen.getByLabelText('the list').closest('[inert]')).toBeNull();
    });

    it('does not remount the call when the size changes', () => {
      const { rerender } = renderWithKit(pane());
      const call = screen.getByRole('button', { name: 'in the call' });
      rerender(pane({ callSize: 'full' }));
      expect(screen.getByRole('button', { name: 'in the call' })).toBe(call);
      rerender(pane({ callSize: 'hidden' }));
      expect(screen.getByRole('button', { name: 'in the call', hidden: true })).toBe(call);
    });

    it('a call that ends while its button has the focus gives it to the composer, not to the page', () => {
      const { rerender } = renderWithKit(pane());
      screen.getByRole('button', { name: 'in the call' }).focus();
      expect(screen.getByRole('button', { name: 'in the call' })).toHaveFocus();
      rerender(pane({ call: undefined }));
      expect(screen.getByLabelText('composer')).toHaveFocus();
    });

    it('hidden, then shown with nothing focused: the call takes the focus', () => {
      const { rerender } = renderWithKit(pane({ callSize: 'hidden' }));
      expect(document.activeElement).toBe(document.body);
      rerender(pane({ callSize: 'split' }));
      expect(screen.getByTestId('chat-pane-call')).toHaveFocus();
    });

    it('the arrow keys move the separator 5% at a time, Up shrinking the call, and report it', () => {
      const onCallRatio = vi.fn();
      renderWithKit(pane({ callRatio: 0.5, onCallRatio }));
      const sep = screen.getByRole('separator');
      fireEvent.keyDown(sep, { key: 'ArrowDown' });
      expect(onCallRatio).toHaveBeenLastCalledWith(0.55);
      expect(sep).toHaveAttribute('aria-valuenow', '55');
      fireEvent.keyDown(sep, { key: 'ArrowUp' });
      fireEvent.keyDown(sep, { key: 'ArrowUp' });
      expect(onCallRatio).toHaveBeenLastCalledWith(0.45);
      expect(sep).toHaveAttribute('aria-valuenow', '45');
      fireEvent.keyDown(sep, { key: 'a' });
      expect(onCallRatio).toHaveBeenCalledTimes(3);
    });

    it('holds the ratio between 25% and 75%: keys stop at the limits, Home and End jump to them', () => {
      const onCallRatio = vi.fn();
      renderWithKit(pane({ callRatio: 0.72, onCallRatio }));
      const sep = screen.getByRole('separator');
      fireEvent.keyDown(sep, { key: 'ArrowDown' });
      expect(onCallRatio).toHaveBeenLastCalledWith(0.75);
      fireEvent.keyDown(sep, { key: 'Home' });
      expect(onCallRatio).toHaveBeenLastCalledWith(0.25);
      expect(sep).toHaveAttribute('aria-valuenow', '25');
      fireEvent.keyDown(sep, { key: 'ArrowUp' });
      expect(onCallRatio).toHaveBeenLastCalledWith(0.25);
      fireEvent.keyDown(sep, { key: 'End' });
      expect(sep).toHaveAttribute('aria-valuenow', '75');
    });

    it('reports a drag once, when it ends, and a cancelled drag goes back', () => {
      const onCallRatio = vi.fn();
      renderWithKit(pane({ callRatio: 0.5, onCallRatio }));
      const sep = screen.getByRole('separator');
      const call = screen.getByTestId('chat-pane-call');
      const below = call.parentElement as HTMLElement;
      below.getBoundingClientRect = () => ({ top: 0, height: 516, bottom: 516, left: 0, right: 100, width: 100, x: 0, y: 0, toJSON: () => ({}) });
      sep.getBoundingClientRect = () => ({ top: 250, height: 16, bottom: 266, left: 0, right: 100, width: 100, x: 0, y: 250, toJSON: () => ({}) });
      // Grabbed on the separator's centre (258); the area less the separator is 500 px.
      fireEvent.pointerDown(sep, { pointerId: 1, button: 0, clientY: 258 });
      fireEvent.pointerMove(sep, { pointerId: 1, clientY: 300 });
      fireEvent.pointerMove(sep, { pointerId: 1, clientY: 350 });
      fireEvent.pointerMove(sep, { pointerId: 1, clientY: 308 });
      expect(onCallRatio).not.toHaveBeenCalled();
      expect(sep).toHaveAttribute('aria-valuenow', '60');
      fireEvent.pointerUp(sep, { pointerId: 1 });
      expect(onCallRatio).toHaveBeenCalledTimes(1);
      expect(onCallRatio).toHaveBeenCalledWith(0.6);

      onCallRatio.mockClear();
      fireEvent.pointerDown(sep, { pointerId: 2, button: 0, clientY: 258 });
      fireEvent.pointerMove(sep, { pointerId: 2, clientY: 400 });
      fireEvent.pointerCancel(sep, { pointerId: 2 });
      expect(onCallRatio).not.toHaveBeenCalled();
      expect(sep).toHaveAttribute('aria-valuenow', '60');
      // A press and release that moved nothing is no change.
      fireEvent.pointerDown(sep, { pointerId: 3, button: 0, clientY: 258 });
      fireEvent.pointerUp(sep, { pointerId: 3 });
      expect(onCallRatio).not.toHaveBeenCalled();
    });

    it('clamps a ratio given to it, and follows a changed one', () => {
      const { rerender } = renderWithKit(pane({ callRatio: 0.95 }));
      expect(screen.getByRole('separator')).toHaveAttribute('aria-valuenow', '75');
      rerender(pane({ callRatio: 0.1 }));
      expect(screen.getByRole('separator')).toHaveAttribute('aria-valuenow', '25');
      rerender(pane({ callRatio: 0.6 }));
      expect(screen.getByRole('separator')).toHaveAttribute('aria-valuenow', '60');
    });

    it('clampCallRatio: limits, and the default for a non-number', () => {
      expect([clampCallRatio(0), clampCallRatio(1), clampCallRatio(0.4), clampCallRatio(NaN)]).toEqual([0.25, 0.75, 0.4, 0.5]);
    });
  });
});
