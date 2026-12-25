import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { screen } from '@testing-library/react';
import { Alert } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';
import { derivePalette } from '../../theme/derive/derivePalette';
import { contrastRatio, parseHex } from '../../theme/derive/oklch';
import { tokens } from '../../theme/generated/tokens';

let consoleError: MockInstance;
beforeEach(() => {
  consoleError = vi.spyOn(console, 'error');
});
afterEach(() => {
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

describe('Alert', () => {
  it.each([
    ['info', 'status'],
    ['success', 'status'],
    ['warning', 'alert'],
    ['danger', 'alert'],
  ] as const)('%s has role %s', (severity, role) => {
    renderWithKit(<Alert severity={severity}>Something happened</Alert>);
    expect(screen.getByRole(role)).toHaveTextContent('Something happened');
  });

  it.each([['info'], ['success'], ['warning'], ['danger']] as const)(
    'a %s alert present at page load (announce false) is a quiet note',
    (severity) => {
      renderWithKit(
        <Alert severity={severity} announce={false}>
          Static
        </Alert>,
      );
      expect(screen.queryByRole('alert')).toBeNull();
      expect(screen.queryByRole('status')).toBeNull();
      expect(screen.getByRole('note')).toHaveTextContent('Static');
    },
  );

  it('renders the title and the body', () => {
    renderWithKit(
      <Alert severity="info" title="Heads up">
        Body text
      </Alert>,
    );
    expect(screen.getByText('Heads up')).toBeInTheDocument();
    expect(screen.getByText('Body text')).toBeInTheDocument();
  });

  it('calls the action handler', async () => {
    const onClick = vi.fn();
    const { user } = renderWithKit(
      <Alert severity="warning" action={{ label: 'Retry', onClick }}>
        Failed
      </Alert>,
    );
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it('has a Dismiss button only with onClose', async () => {
    const onClose = vi.fn();
    const { user, rerender } = renderWithKit(<Alert severity="info">Hi</Alert>);
    expect(screen.queryByRole('button', { name: 'Dismiss' })).toBeNull();
    rerender(
      <Alert severity="info" onClose={onClose}>
        Hi
      </Alert>,
    );
    await user.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe('Alert secondaryAction (K5)', () => {
  it('shows both actions, in order, and each runs its own handler', async () => {
    const join = vi.fn();
    const decline = vi.fn();
    const { user } = renderWithKit(
      <Alert severity="info" action={{ label: 'Join', onClick: join }} secondaryAction={{ label: 'Decline', onClick: decline }}>
        dropbear is calling you in Squad Up.
      </Alert>,
    );
    const buttons = screen.getAllByRole('button');
    expect(buttons.map((button) => button.textContent)).toEqual(['Join', 'Decline']);
    await user.click(screen.getByRole('button', { name: 'Decline' }));
    expect(decline).toHaveBeenCalledTimes(1);
    expect(join).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Join' }));
    expect(join).toHaveBeenCalledTimes(1);
  });

  it('works without a primary action, and the row wraps instead of overflowing', () => {
    renderWithKit(
      <Alert severity="info" secondaryAction={{ label: 'Not now', onClick: () => undefined }}>
        text
      </Alert>,
    );
    const button = screen.getByRole('button', { name: 'Not now' });
    expect(getComputedStyle(button.parentElement as HTMLElement).flexWrap).toBe('wrap');
  });
});

describe('Alert error look (#941)', () => {
  const root = (node: HTMLElement) => getComputedStyle(node);

  it.each(['dark', 'light'] as const)('a danger alert has a danger border that stands out, in %s mode', (mode) => {
    renderWithKit(<Alert severity="danger">Failed</Alert>, { mode });
    const palette = derivePalette('#8E75FF', mode, 'minimal');
    const style = root(screen.getByRole('alert'));
    expect(style.borderStyle).toBe('solid');
    expect(style.borderWidth).toBe(`${tokens.border.selected}px`);
    expect(parseColour(style.borderColor)).toBe(palette.danger.toLowerCase());
    // A non-text mark needs 3:1: against the box itself and against what the box sits on.
    for (const under of [palette.fill, palette.surface, palette.ground]) {
      expect(contrastRatio(parseHex(palette.danger), parseHex(under))).toBeGreaterThanOrEqual(3);
    }
  });

  it('the border takes its room from the padding, so the words do not move', () => {
    renderWithKit(<Alert severity="danger">Failed</Alert>);
    expect(root(screen.getByRole('alert')).paddingTop).toBe(`${tokens.space.lg - tokens.border.selected}px`);
  });

  it.each(['info', 'success', 'warning'] as const)('a %s alert has no border', (severity) => {
    renderWithKit(<Alert severity={severity}>Hi</Alert>);
    expect(root(screen.getByRole(severity === 'warning' ? 'alert' : 'status')).borderStyle).not.toBe('solid');
  });
});

/** jsdom gives `rgb(r, g, b)`; the palette speaks hex. */
function parseColour(value: string): string {
  const channels = value.match(/\d+/g);
  if (channels === null) return value.toLowerCase();
  return `#${channels.slice(0, 3).map((c) => Number(c).toString(16).padStart(2, '0')).join('')}`;
}
