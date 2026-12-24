import { useRef, useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { Button, Dialog, Menu, type MenuEntry, type MenuProps, type MenuRowItem } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';

let consoleError: MockInstance;
beforeEach(() => {
  consoleError = vi.spyOn(console, 'error');
});
afterEach(() => {
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

function items(handlers: Record<string, () => void> = {}): MenuEntry[] {
  const on = (id: string) => handlers[id] ?? (() => {});
  return [
    { id: 'reply', label: 'Reply', icon: 'Reply', shortcut: ['R'], onSelect: on('reply') },
    { id: 'pin', label: 'Pin message', disabled: true, onSelect: on('pin') },
    { id: 'edit', label: 'Edit', onSelect: on('edit') },
    { id: 'd1', divider: true },
    { id: 'delete', label: 'Delete', icon: 'Trash2', tone: 'danger', shortcut: ['Shift', 'D'], onSelect: on('delete') },
  ];
}

/** A trigger button that owns the menu, as a screen would. */
function Harness({ handlers, onClose, ...rest }: { handlers?: Record<string, () => void>; onClose?: () => void } & Partial<MenuProps>) {
  const ref = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  return (
    <>
      <Button
        ref={(node) => {
          ref.current = node;
          setAnchor(node);
        }}
        onClick={() => setOpen(true)}
        aria-haspopup="menu"
        aria-expanded={open}
      >
        Options
      </Button>
      <Menu
        open={open}
        anchor={anchor}
        onClose={() => {
          onClose?.();
          setOpen(false);
        }}
        label="Message options"
        items={items(handlers)}
        {...rest}
      />
    </>
  );
}

const trigger = () => screen.getByRole('button', { name: 'Options' });

describe('Menu', () => {
  it('opens at a point (a right-click) and still returns focus to what had it', async () => {
    const { user } = renderWithKit(<Harness point={{ x: 120, y: 80 }} />);
    await user.click(trigger());
    const menu = await screen.findByRole('menu');
    // MUI places it from the point, not from the anchor's box.
    const paper = menu.closest<HTMLElement>('.MuiPaper-root')!;
    expect(paper.style.top).toBe('80px');
    expect(paper.style.left).toBe('120px');
    fireEvent.keyDown(menu, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    await waitFor(() => expect(trigger()).toHaveFocus());
  });

  it('renders nothing while closed', () => {
    renderWithKit(<Harness />);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('opens a menu named by label with its items', async () => {
    const { user } = renderWithKit(<Harness />);
    await user.click(trigger());
    const menu = screen.getByRole('menu', { name: 'Message options' });
    expect(menu).toBeInTheDocument();
    expect(screen.getAllByRole('menuitem').map((item) => item.textContent)).toEqual([
      'ReplyR',
      'Pin message',
      'Edit',
      'DeleteShiftD',
    ]);
  });

  it('focuses the first item on open', async () => {
    const { user } = renderWithKit(<Harness />);
    await user.click(trigger());
    expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: /^Reply/ }));
  });

  it('arrows move focus and skip a disabled item; Home and End jump', async () => {
    const { user } = renderWithKit(<Harness />);
    await user.click(trigger());
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: 'Edit' }));
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: /^Delete/ }));
    await user.keyboard('{ArrowUp}');
    expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: 'Edit' }));
    await user.keyboard('{Home}');
    expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: /^Reply/ }));
    await user.keyboard('{End}');
    expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: /^Delete/ }));
  });

  it('typing a letter focuses the first item starting with it', async () => {
    const { user } = renderWithKit(<Harness />);
    await user.click(trigger());
    await user.keyboard('d');
    expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: /^Delete/ }));
    await user.keyboard('e');
    expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: /^Delete/ }));
  });

  it('Enter calls onSelect, then onClose', async () => {
    const order: string[] = [];
    const { user } = renderWithKit(
      <Harness handlers={{ edit: () => order.push('select') }} onClose={() => order.push('close')} />,
    );
    await user.click(trigger());
    await user.keyboard('{ArrowDown}{Enter}');
    expect(order).toEqual(['select', 'close']);
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
  });

  it('a click selects an item', async () => {
    const onSelect = vi.fn();
    const { user } = renderWithKit(<Harness handlers={{ reply: onSelect }} />);
    await user.click(trigger());
    await user.click(screen.getByRole('menuitem', { name: /^Reply/ }));
    expect(onSelect).toHaveBeenCalledTimes(1);
  });

  it('a disabled item is exposed as disabled and a scripted click does nothing', async () => {
    const onSelect = vi.fn();
    const onClose = vi.fn();
    const { user } = renderWithKit(<Harness handlers={{ pin: onSelect }} onClose={onClose} />);
    await user.click(trigger());
    const pin = screen.getByRole('menuitem', { name: 'Pin message' });
    expect(pin).toHaveAttribute('aria-disabled', 'true');
    fireEvent.click(pin);
    fireEvent.keyDown(pin, { key: 'Enter' });
    expect(onSelect).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole('menu')).toBeInTheDocument();
  });

  it('Escape calls onClose and returns focus to the trigger', async () => {
    const onClose = vi.fn();
    const { user } = renderWithKit(<Harness onClose={onClose} />);
    await user.click(trigger());
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    expect(document.activeElement).toBe(trigger());
  });

  it('an outside press calls onClose', async () => {
    const onClose = vi.fn();
    const { user } = renderWithKit(<Harness onClose={onClose} />);
    await user.click(trigger());
    const menu = screen.getByRole('menu');
    // The press lands on MUI's invisible catcher, the menu root's first child.
    await user.click(menu.closest('[role="presentation"]')!.firstElementChild as HTMLElement);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('a press inside the menu, on a disabled item or a divider, does not close it', async () => {
    const onClose = vi.fn();
    const { user } = renderWithKit(<Harness onClose={onClose} />);
    await user.click(trigger());
    const mouse = { button: 0, pointerType: 'mouse', isPrimary: true };
    fireEvent.pointerDown(screen.getByRole('separator'), mouse);
    fireEvent.pointerUp(screen.getByRole('separator'), mouse);
    fireEvent.pointerDown(screen.getByRole('menuitem', { name: 'Pin message' }), mouse);
    fireEvent.pointerUp(screen.getByRole('menuitem', { name: 'Pin message' }), mouse);
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole('menu')).toBeInTheDocument();
  });

  it('a divider is a separator and takes no focus', async () => {
    const { user } = renderWithKit(<Harness />);
    await user.click(trigger());
    expect(screen.getAllByRole('separator')).toHaveLength(1);
    await user.keyboard('{ArrowDown}{ArrowDown}');
    expect(screen.getByRole('menuitem', { name: /^Delete/ })).toHaveFocus();
  });

  it('shortcut keys render as kbd, one per key', async () => {
    const { user } = renderWithKit(<Harness />);
    await user.click(trigger());
    const keys = screen.getAllByText((_, node) => node?.tagName === 'KBD');
    expect(keys.map((key) => key.textContent)).toEqual(['R', 'Shift', 'D']);
  });

  it('a danger item is an ordinary menuitem to assistive technology', async () => {
    const { user } = renderWithKit(<Harness />);
    await user.click(trigger());
    const del = screen.getByRole('menuitem', { name: /^Delete/ });
    expect(del).not.toHaveAttribute('aria-disabled');
    expect(del).not.toHaveAttribute('aria-invalid');
  });

  it('does not accept className', () => {
    renderWithKit(
      // @ts-expect-error -- closed props.
      <Menu open={false} anchor={null} onClose={() => {}} label="x" items={[]} className="x" />,
    );
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('an item that opens a Dialog: closing the Dialog returns focus to the menu trigger', async () => {
    function Screen() {
      const [menu, setMenu] = useState(false);
      const [dialog, setDialog] = useState(false);
      const [anchor, setAnchor] = useState<HTMLElement | null>(null);
      return (
        <>
          <Button ref={setAnchor} onClick={() => setMenu(true)}>
            Options
          </Button>
          <Menu
            open={menu}
            anchor={anchor}
            onClose={() => setMenu(false)}
            label="Options"
            items={[{ id: 'del', label: 'Delete', onSelect: () => setDialog(true) }]}
          />
          <Dialog open={dialog} onClose={() => setDialog(false)} title="Delete it?" actions={<Button onClick={() => setDialog(false)}>Cancel</Button>} />
        </>
      );
    }
    const { user } = renderWithKit(<Screen />);
    await user.click(trigger());
    await user.click(await screen.findByRole('menuitem', { name: 'Delete' }));
    await screen.findByRole('dialog', { name: 'Delete it?' });
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(trigger()).toHaveFocus());
  });

  it('an item that opens a Dialog and leaves the menu with it: focus still returns to the trigger', async () => {
    function Screen() {
      const [menu, setMenu] = useState(false);
      const [dialog, setDialog] = useState(false);
      const [anchor, setAnchor] = useState<HTMLElement | null>(null);
      return (
        <>
          <Button ref={setAnchor} onClick={() => setMenu(true)}>
            Options
          </Button>
          <Menu
            open={menu}
            anchor={anchor}
            onClose={() => setMenu(false)}
            label="Options"
            // Entries that are asked for only while the menu is open: gone in the commit that closes it.
            items={menu ? [{ id: 'del', label: 'Delete', onSelect: () => setDialog(true) }] : []}
          />
          <Dialog open={dialog} onClose={() => setDialog(false)} title="Delete it?" actions={<Button onClick={() => setDialog(false)}>Cancel</Button>} />
        </>
      );
    }
    const { user } = renderWithKit(<Screen />);
    for (let round = 0; round < 2; round++) {
      await user.click(trigger());
      await user.click(await screen.findByRole('menuitem', { name: 'Delete' }));
      await screen.findByRole('dialog', { name: 'Delete it?' });
      await user.keyboard('{Escape}');
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      await waitFor(() => expect(trigger()).toHaveFocus());
    }
  });

  it('a divider that comes first or follows a disabled first item never takes focus', async () => {
    const { user } = renderWithKit(
      <Harness
        items={[
          { id: 'd0', divider: true },
          { id: 'a', label: 'Alpha', disabled: true, onSelect: () => {} },
          { id: 'd1', divider: true },
          { id: 'b', label: 'Beta', onSelect: () => {} },
        ]}
      />,
    );
    await user.click(trigger());
    await waitFor(() => expect(screen.getByRole('menuitem', { name: 'Beta' })).toHaveFocus());
    for (const separator of screen.getAllByRole('separator')) {
      expect(separator).not.toHaveAttribute('tabindex');
    }
  });
});

describe('Menu and the browser context menu', () => {
  it('opened without a point, a context menu on an item is prevented and the menu stays open', async () => {
    const onClose = vi.fn();
    const { user } = renderWithKit(<Harness onClose={onClose} />);
    await user.click(trigger());
    // What Windows Chromium sends on the Menu key's release, at the focused item. False: default prevented.
    expect(fireEvent.contextMenu(screen.getByRole('menuitem', { name: /Reply/ }))).toBe(false);
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole('menu')).toBeInTheDocument();
  });
});

describe('Menu row entry (#1356)', () => {
  const rowItems = (select: (id: string) => void, disabled: string[] = []): MenuRowItem[] =>
    ['one', 'two', 'three'].map((id) => ({
      id,
      glyph: id[0],
      label: `React ${id}`,
      selected: id === 'two',
      disabled: disabled.includes(id),
      onSelect: () => select(id),
    }));
  const entries = (select: (id: string) => void, disabled: string[] = [], onReply = () => {}): MenuEntry[] => [
    { id: 'quick', label: 'Quick reactions', row: rowItems(select, disabled) },
    { id: 'reply', label: 'Reply', onSelect: onReply },
    { id: 'copy', label: 'Copy', onSelect: () => {} },
  ];

  function RowHarness({ items }: { items: MenuEntry[] }) {
    const [open, setOpen] = useState(true);
    return <Menu open={open} anchor={document.body} onClose={() => setOpen(false)} label="Actions" items={items} />;
  }

  const item = (name: string) => screen.getByRole('menuitemcheckbox', { name });
  const reply = () => screen.getByRole('menuitem', { name: 'Reply' });

  /** Opens on Reply, then one Up into the row. */
  async function intoRow(user: ReturnType<typeof renderWithKit>['user']) {
    await waitFor(() => expect(reply()).toHaveFocus());
    await user.keyboard('{ArrowUp}');
  }

  it('is a named group of toggles; focus starts below it, on the first ordinary item', async () => {
    renderWithKit(<RowHarness items={entries(() => {})} />);
    expect(screen.getByRole('group', { name: 'Quick reactions' })).toBeInTheDocument();
    expect(item('React two')).toHaveAttribute('aria-checked', 'true');
    expect(item('React one')).toHaveAttribute('aria-checked', 'false');
    await waitFor(() => expect(reply()).toHaveFocus());
  });

  it('Enter right after opening chooses the ordinary item, not a row item', async () => {
    const select = vi.fn();
    const onReply = vi.fn();
    const { user } = renderWithKit(<RowHarness items={entries(select, [], onReply)} />);
    await waitFor(() => expect(reply()).toHaveFocus());
    await user.keyboard('{Enter}');
    expect(onReply).toHaveBeenCalledTimes(1);
    expect(select).not.toHaveBeenCalled();
  });

  it('is one stop for Up and Down, and Left and Right move inside it and wrap', async () => {
    const { user } = renderWithKit(<RowHarness items={entries(() => {})} />);
    await intoRow(user);
    expect(item('React one')).toHaveFocus();
    await user.keyboard('{ArrowRight}');
    expect(item('React two')).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    expect(reply()).toHaveFocus();
    // Back up into the row: the item it was left on.
    await user.keyboard('{ArrowUp}');
    expect(item('React two')).toHaveFocus();
    await user.keyboard('{ArrowLeft}{ArrowLeft}');
    expect(item('React three')).toHaveFocus();
    await user.keyboard('{ArrowRight}');
    expect(item('React one')).toHaveFocus();
    await user.keyboard('{ArrowUp}');
    expect(screen.getByRole('menuitem', { name: 'Copy' })).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    expect(item('React one')).toHaveFocus();
  });

  it('Home goes to the row', async () => {
    const { user } = renderWithKit(<RowHarness items={entries(() => {})} />);
    await waitFor(() => expect(reply()).toHaveFocus());
    await user.keyboard('{Home}');
    expect(item('React one')).toHaveFocus();
  });

  it('skips a disabled item', async () => {
    const { user } = renderWithKit(<RowHarness items={entries(() => {}, ['one'])} />);
    await intoRow(user);
    expect(item('React two')).toHaveFocus();
    await user.keyboard('{ArrowRight}{ArrowRight}');
    expect(item('React two')).toHaveFocus();
  });

  it('is not a stop with nothing to choose', async () => {
    const { user } = renderWithKit(<RowHarness items={entries(() => {}, ['one', 'two', 'three'])} />);
    await intoRow(user);
    expect(screen.getByRole('menuitem', { name: 'Copy' })).toHaveFocus();
  });

  it.each([
    ['the row alone', () => [entries(() => {})[0]]],
    ['every ordinary item disabled', () => entries(() => {}).map((entry) => ('row' in entry ? entry : { ...entry, disabled: true }))],
  ])('with %s, focus starts on the menu itself and Down leads into the row', async (_name, build) => {
    const { user } = renderWithKit(<RowHarness items={build() as MenuEntry[]} />);
    await waitFor(() => expect(screen.getByRole('menu')).toHaveFocus());
    await user.keyboard('{Enter}');
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.keyboard('{ArrowDown}');
    expect(item('React one')).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    await waitFor(() => expect(item('React one')).toHaveFocus());
  });

  it('a repeated (held) Enter or Space chooses nothing, on a row item or an ordinary one', async () => {
    const select = vi.fn();
    const onReply = vi.fn();
    const { user } = renderWithKit(<RowHarness items={entries(select, [], onReply)} />);
    await waitFor(() => expect(reply()).toHaveFocus());
    expect(fireEvent.keyDown(reply(), { key: 'Enter', repeat: true })).toBe(false);
    expect(onReply).not.toHaveBeenCalled();
    await user.keyboard('{ArrowUp}');
    // False: the default (the button's click) is prevented.
    expect(fireEvent.keyDown(item('React one'), { key: 'Enter', repeat: true })).toBe(false);
    expect(fireEvent.keyDown(item('React one'), { key: ' ', repeat: true })).toBe(false);
    expect(select).not.toHaveBeenCalled();
  });

  it.each(['{Enter}', ' '])('%j chooses the focused item and closes', async (key) => {
    const select = vi.fn();
    const { user } = renderWithKit(<RowHarness items={entries(select)} />);
    await intoRow(user);
    await user.keyboard('{ArrowRight}');
    await user.keyboard(key);
    expect(select).toHaveBeenCalledExactlyOnceWith('two');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
  });

  it('a click chooses', async () => {
    const select = vi.fn();
    const { user } = renderWithKit(<RowHarness items={entries(select)} />);
    await user.click(item('React three'));
    expect(select).toHaveBeenCalledExactlyOnceWith('three');
  });

  it('draws nothing for an empty row', async () => {
    renderWithKit(<RowHarness items={[{ id: 'quick', label: 'Quick reactions', row: [] }, ...entries(() => {}).slice(1)]} />);
    expect(screen.queryByRole('group')).toBeNull();
    await waitFor(() => expect(reply()).toHaveFocus());
  });
});
