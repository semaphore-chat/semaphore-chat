import { createRef, useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { act, fireEvent, screen } from '@testing-library/react';
import { Button, Icon, IconButton, Menu, Tooltip } from '../../kit';
import { tokens } from '../../theme/generated/tokens';
import { renderWithKit } from '../test-utils/renderWithKit';

let consoleError: MockInstance;
beforeEach(() => {
  consoleError = vi.spyOn(console, 'error');
});
afterEach(() => {
  vi.useRealTimers();
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

const button = (name = 'Mute') => screen.getByRole('button', { name });
const wait = () => act(() => void vi.advanceTimersByTime(tokens.motion.slow));
const hover = (element: Element, pointerType = 'mouse') => {
  fireEvent.pointerEnter(element, { pointerType });
  wait();
};
const tooltip = () => screen.queryByRole('tooltip');

function MenuOpener() {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [open, setOpen] = useState(false);
  return (
    <>
      <IconButton
        ref={setAnchor}
        icon="Ellipsis"
        label="More"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(true)}
      />
      <Menu open={open} anchor={anchor} onClose={() => setOpen(false)} label="Actions" items={[{ id: 'a', label: 'Rename', onSelect: () => {} }]} />
    </>
  );
}

describe('IconButton tooltip', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
  });

  it('shows the label on hover after a delay and hides on leave, without describing the button', () => {
    renderWithKit(<IconButton icon="Mic" label="Mute" />);
    fireEvent.pointerEnter(button(), { pointerType: 'mouse' });
    expect(tooltip()).not.toBeInTheDocument();
    wait();
    expect(tooltip()).toHaveTextContent('Mute');
    expect(button()).not.toHaveAttribute('aria-describedby');
    fireEvent.pointerLeave(button());
    expect(tooltip()).not.toBeInTheDocument();
  });

  it('adds no element around the button, shown or not', () => {
    const { container } = renderWithKit(
      <div data-testid="row">
        <IconButton icon="Mic" label="Mute" />
      </div>,
    );
    const row = container.querySelector('[data-testid="row"]')!;
    expect(row.firstElementChild).toBe(button());
    hover(button());
    expect(tooltip()).toBeInTheDocument();
    expect(row.children).toHaveLength(1);
  });

  it('leaves ", current" and the badge words out, and keeps them in the name', () => {
    renderWithKit(<IconButton icon="Inbox" label="Inbox" current badge={9} />);
    const inbox = button('Inbox, current, 9 unread');
    hover(inbox);
    expect(tooltip()).toHaveTextContent(/^Inbox$/);
    expect(inbox).not.toHaveAttribute('aria-describedby');
  });

  it('shows `tip` instead, as a description, keeping the name and any other description', () => {
    renderWithKit(
      <>
        <IconButton icon="MicOff" label="Mute" tip="Muted by a moderator" aria-describedby="hint" />
        <span id="hint">Call bar</span>
      </>,
    );
    hover(button());
    const tip = tooltip()!;
    expect(tip).toHaveTextContent('Muted by a moderator');
    expect(button()).toHaveAttribute('aria-describedby', `hint ${tip.id}`);
    fireEvent.pointerLeave(button());
    expect(button()).toHaveAttribute('aria-describedby', 'hint');
  });

  it('shows on focus reached with the keyboard, but not on focus the app moved there', () => {
    const ref = createRef<HTMLButtonElement>();
    renderWithKit(<IconButton ref={ref} icon="Mic" label="Mute" />);
    fireEvent.keyDown(document.body, { key: 'Enter' });
    act(() => ref.current!.focus());
    expect(tooltip()).not.toBeInTheDocument();
    act(() => ref.current!.blur());
    fireEvent.keyDown(document.body, { key: 'Tab' });
    act(() => ref.current!.focus());
    expect(tooltip()).toHaveTextContent('Mute');
    fireEvent.keyDown(document.body, { key: 'Escape' });
    expect(tooltip()).not.toBeInTheDocument();
  });

  it('never shows for touch', () => {
    renderWithKit(<IconButton icon="Mic" label="Mute" />);
    fireEvent.pointerDown(button(), { pointerType: 'touch' });
    hover(button(), 'touch');
    fireEvent.keyDown(document.body, { key: 'Tab' });
    fireEvent.pointerDown(button(), { pointerType: 'touch' });
    act(() => button().focus());
    wait();
    expect(tooltip()).not.toBeInTheDocument();
  });

  it('shows on a disabled button, which stays disabled and takes the pointer', () => {
    renderWithKit(<IconButton icon="Mic" label="Mute" disabled />);
    expect(button()).toBeDisabled();
    expect(getComputedStyle(button()).pointerEvents).not.toBe('none');
    hover(button());
    expect(tooltip()).toHaveTextContent('Mute');
    fireEvent.pointerDown(button(), { pointerType: 'mouse' });
    expect(tooltip()).toBeInTheDocument();
  });

  it('is put away by a press, until the pointer comes back', () => {
    const onClick = vi.fn();
    renderWithKit(<IconButton icon="Mic" label="Mute" onClick={onClick} />);
    hover(button());
    fireEvent.click(button());
    expect(onClick).toHaveBeenCalledTimes(1);
    expect(tooltip()).not.toBeInTheDocument();
    fireEvent.pointerLeave(button());
    hover(button());
    expect(tooltip()).toBeInTheDocument();
  });

  it('keeps hold to talk working', () => {
    const onStart = vi.fn();
    const onEnd = vi.fn();
    renderWithKit(<IconButton icon="Mic" label="Talk" hold={{ onStart, onEnd }} />);
    hover(button('Talk'));
    fireEvent.pointerDown(button('Talk'), { pointerType: 'mouse', button: 0, pointerId: 1 });
    expect(tooltip()).not.toBeInTheDocument();
    fireEvent.pointerUp(button('Talk'), { pointerId: 1 });
    expect(onStart).toHaveBeenCalledTimes(1);
    expect(onEnd).toHaveBeenCalledTimes(1);
  });

  it('shows none while the menu it opens is showing, and none returns over it', () => {
    renderWithKit(<MenuOpener />);
    const more = button('More');
    fireEvent.pointerEnter(more, { pointerType: 'mouse' });
    // Pressed before the delay ran out: the pending tooltip must not appear over the menu.
    fireEvent.click(more);
    expect(screen.getByRole('menu')).toBeInTheDocument();
    wait();
    expect(tooltip()).not.toBeInTheDocument();
    fireEvent.pointerEnter(more, { pointerType: 'mouse' });
    wait();
    // Arrowing in the menu (keyboard navigation) with focus reported on the opener: still none.
    fireEvent.keyDown(document.body, { key: 'ArrowDown' });
    fireEvent.focus(more);
    expect(tooltip()).not.toBeInTheDocument();
  });

  it('leaves it to an enclosing Tooltip', () => {
    renderWithKit(
      <Tooltip label="Outer">
        <IconButton icon="Mic" label="Mute" />
      </Tooltip>,
    );
    hover(button());
    expect(screen.getAllByRole('tooltip')).toHaveLength(1);
    expect(tooltip()).toHaveTextContent('Outer');
  });
});

describe('other icon-only controls', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
  });

  it('a Button with a `tip` shows it, described only when it differs from the name', () => {
    renderWithKit(
      <>
        <Button aria-label="React with heart" tip="React with heart">
          h
        </Button>
        <Button>Save</Button>
      </>,
    );
    hover(button('React with heart'));
    expect(tooltip()).toHaveTextContent('React with heart');
    expect(button('React with heart')).not.toHaveAttribute('aria-describedby');
    fireEvent.pointerLeave(button('React with heart'));
    hover(button('Save'));
    expect(tooltip()).not.toBeInTheDocument();
  });

  it('a labelled Icon and an Icon with a `tip` say so on hover; a decorative one does not', () => {
    const { container } = renderWithKit(
      <>
        <Icon name="Lock" label="Private channel" />
        <Icon name="Pin" tip="Pinned" />
        <Icon name="Hash" />
      </>,
    );
    const [lock, pin, hash] = Array.from(container.querySelectorAll('svg'));
    hover(lock);
    expect(tooltip()).toHaveTextContent('Private channel');
    fireEvent.pointerLeave(lock);
    hover(pin);
    expect(tooltip()).toHaveTextContent('Pinned');
    expect(pin).toHaveAttribute('aria-hidden', 'true');
    fireEvent.pointerLeave(pin);
    hover(hash);
    expect(tooltip()).not.toBeInTheDocument();
  });
});
