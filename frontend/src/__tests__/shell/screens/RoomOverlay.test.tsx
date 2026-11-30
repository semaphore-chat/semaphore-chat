/**
 * The stage's small panel (`RoomOverlay`): a phone or a touch-first device gets the kit Sheet (a bottom sheet, with
 * its title and Close); anything else gets the kit Popover anchored to its control. Both are the same layer, so
 * Escape and the scrim close either.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { useState, type JSX } from 'react';

const layout = vi.hoisted(() => ({ range: 'wide' as 'phone' | 'compact' | 'wide', touch: false }));
vi.mock('../../../kit', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../kit')>()),
  useWidthRange: () => layout.range,
}));
vi.mock('../../../data/touchFirst', () => ({ useTouchFirst: () => layout.touch }));

import { RoomOverlay } from '../../../shell/lounge/screens/room/RoomOverlay';
import { renderWithKit } from '../../test-utils/renderWithKit';

function Harness({ point }: { point?: { x: number; y: number } }): JSX.Element {
  const [open, setOpen] = useState(true);
  return (
    <RoomOverlay open={open} anchor={document.body} point={point} title="Soundboard" onClose={() => setOpen(false)}>
      <button type="button">Airhorn</button>
    </RoomOverlay>
  );
}

beforeEach(() => {
  layout.range = 'wide';
  layout.touch = false;
});

describe('RoomOverlay', () => {
  it('is a Popover anchored to its control away from touch layouts', () => {
    renderWithKit(<Harness />);
    expect(screen.getByRole('dialog', { name: 'Soundboard' })).toBeInTheDocument();
    // The Sheet's visible header and Close are absent: this is the anchored panel.
    expect(screen.queryByRole('heading', { name: 'Soundboard' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Close' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Airhorn' })).toBeInTheDocument();
  });

  it('opens at a point when given one (a right-click)', () => {
    renderWithKit(<Harness point={{ x: 40, y: 60 }} />);
    expect(screen.getByRole('dialog', { name: 'Soundboard' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Soundboard' })).toBeNull();
  });

  it('is a Sheet on a phone, with its title and Close', async () => {
    layout.range = 'phone';
    const { user } = renderWithKit(<Harness />);
    expect(screen.getByRole('heading', { name: 'Soundboard' })).toBeInTheDocument();
    const close = screen.getByRole('button', { name: 'Close' });
    await user.click(close);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Soundboard' })).toBeNull());
  });

  it('is a Sheet on a touch-first device, whatever its width', () => {
    layout.range = 'wide';
    layout.touch = true;
    renderWithKit(<Harness />);
    expect(screen.getByRole('heading', { name: 'Soundboard' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Close' })).toBeInTheDocument();
  });
});
