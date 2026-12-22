import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { act, fireEvent, screen } from '@testing-library/react';
import { IconButton, ListRow } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';
import { LONG_PRESS_MS } from '../../kit/behaviour/press';

let consoleError: MockInstance;
beforeEach(() => {
  consoleError = vi.spyOn(console, 'error');
});
afterEach(() => {
  vi.useRealTimers();
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

const press = (element: Element, type: 'touch' | 'mouse' = 'touch') => fireEvent.pointerDown(element, { pointerType: type, clientX: 20, clientY: 30 });
const hold = () => act(() => void vi.advanceTimersByTime(LONG_PRESS_MS));

describe('ListRow with its own actions', () => {
  it('a right-click asks at the pointer, with the link as anchor, and keeps the browser menu away', () => {
    const ask = vi.fn();
    renderWithKit(<ListRow primary="general" href="#general" onOpenActions={ask} />);
    const link = screen.getByRole('link');
    fireEvent.pointerDown(link, { pointerType: 'mouse', button: 2 });
    // False: the default (the browser's menu) was prevented.
    expect(fireEvent.contextMenu(link, { clientX: 12, clientY: 34 })).toBe(false);
    expect(ask).toHaveBeenCalledTimes(1);
    expect(ask).toHaveBeenCalledWith({ via: 'pointer', x: 12, y: 34, anchor: link });
  });

  it('the context-menu key and Shift+F10 ask once each; Enter does not', async () => {
    const ask = vi.fn();
    const onClick = vi.fn();
    const { user } = renderWithKit(<ListRow primary="general" onClick={onClick} onOpenActions={ask} />);
    const button = screen.getByRole('button');
    button.focus();
    await user.keyboard('{ContextMenu}');
    // The browser's echo of the key.
    fireEvent.contextMenu(button);
    await user.keyboard('{Shift>}{F10}{/Shift}');
    expect(ask.mock.calls.map(([request]) => request)).toEqual([
      { via: 'keyboard', anchor: button },
      { via: 'keyboard', anchor: button },
    ]);
    await user.keyboard('{Enter}');
    expect(onClick).toHaveBeenCalledTimes(1);
    expect(ask).toHaveBeenCalledTimes(2);
  });

  it('a long press asks, and the click it leaves behind does not press the row', () => {
    vi.useFakeTimers();
    const ask = vi.fn();
    const onClick = vi.fn();
    renderWithKit(<ListRow primary="general" onClick={onClick} onOpenActions={ask} />);
    const button = screen.getByRole('button');
    press(button);
    hold();
    expect(ask).toHaveBeenCalledWith({ via: 'touch', x: 20, y: 30, anchor: button });
    fireEvent.pointerUp(button, { pointerType: 'touch' });
    fireEvent.click(button);
    expect(onClick).not.toHaveBeenCalled();
    // The next tap is a tap.
    press(button);
    fireEvent.pointerUp(button, { pointerType: 'touch' });
    fireEvent.click(button);
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("a finger that moves or lifts early, and a mouse held down, ask nothing", () => {
    vi.useFakeTimers();
    const ask = vi.fn();
    renderWithKit(<ListRow primary="general" onClick={() => undefined} onOpenActions={ask} />);
    const button = screen.getByRole('button');
    press(button);
    fireEvent.pointerMove(button, { pointerType: 'touch', clientX: 20, clientY: 90 });
    hold();
    press(button);
    fireEvent.pointerUp(button, { pointerType: 'touch' });
    hold();
    press(button, 'mouse');
    hold();
    expect(ask).not.toHaveBeenCalled();
  });

  it('a touch context menu (Android) asks once, as a touch', () => {
    vi.useFakeTimers();
    const ask = vi.fn();
    renderWithKit(<ListRow primary="general" onClick={() => undefined} onOpenActions={ask} />);
    const button = screen.getByRole('button');
    press(button);
    fireEvent.contextMenu(button);
    hold();
    expect(ask).toHaveBeenCalledTimes(1);
    expect(ask.mock.calls[0][0]).toMatchObject({ via: 'touch', x: 20, y: 30 });
  });

  it("a long press on a trailing control is that control's", () => {
    vi.useFakeTimers();
    const ask = vi.fn();
    renderWithKit(
      <ListRow primary="general" onClick={() => undefined} onOpenActions={ask} trailing={<IconButton icon="Settings" label="Edit" />} />,
    );
    press(screen.getByRole('button', { name: 'Edit' }));
    hold();
    expect(ask).not.toHaveBeenCalled();
  });

  it('a disabled row and a plain row ask nothing', () => {
    const ask = vi.fn();
    renderWithKit(
      <>
        <ListRow primary="off" onClick={() => undefined} disabled onOpenActions={ask} />
        <ListRow primary="plain" onOpenActions={ask} />
      </>,
    );
    expect(fireEvent.contextMenu(screen.getByText('off'))).toBe(true);
    expect(fireEvent.contextMenu(screen.getByText('plain'))).toBe(true);
    expect(ask).not.toHaveBeenCalled();
  });
});
