/** The dialog's "Until ..." is when the chosen length would end if confirmed now, however long it stays open. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, screen } from '@testing-library/react';
import { ModerationDialogView } from '../../../shell/lounge/pieces/moderation/ModerationDialog';
import { renderWithKit } from '../../test-utils/renderWithKit';

const until = (at: number) => `Until ${new Date(at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}`;

afterEach(() => vi.useRealTimers());

describe('the dialog’s end time', () => {
  it('moves on while the dialog is open', () => {
    vi.useFakeTimers({ now: new Date('2026-03-01T12:00:00Z') });
    renderWithKit(<ModerationDialogView open kind="timeout" name="Priya" busy={false} error={null} onConfirm={vi.fn()} onClose={vi.fn()} />);
    const first = screen.getByText(/^Until /).textContent;
    act(() => void vi.advanceTimersByTime(5 * 60_000));
    expect(screen.getByText(/^Until /).textContent).not.toBe(first);
    // The default length is 10 minutes.
    expect(screen.getByText(/^Until /).textContent).toBe(until(Date.now() + 10 * 60_000));
  });
});
