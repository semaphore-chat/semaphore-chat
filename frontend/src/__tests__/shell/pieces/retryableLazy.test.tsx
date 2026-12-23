/** A lazy piece that could not load fails on its own, and a retry asks for its chunk again. */
import type { JSX } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { retryableLazy } from '../../../shell/lounge/pieces/retryableLazy';

describe('retryableLazy', () => {
  it('shows the failure beside its siblings, and loads again on retry', async () => {
    const load = vi
      .fn<() => Promise<{ default: () => JSX.Element }>>()
      .mockRejectedValueOnce(new Error('Failed to fetch dynamically imported module'))
      .mockResolvedValue({ default: () => <p>the piece</p> });
    const Piece = retryableLazy<object>(load);
    render(
      <>
        <p>the rest</p>
        <Piece resetKey="a" pending={null} props={{}} failed={(retry) => <button onClick={retry}>Try again</button>} />
      </>,
    );
    await userEvent.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('the piece')).toBeInTheDocument();
    expect(screen.getByText('the rest')).toBeInTheDocument();
    expect(load).toHaveBeenCalledTimes(2);
  });
});
