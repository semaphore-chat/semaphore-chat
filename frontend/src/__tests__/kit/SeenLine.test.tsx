import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { SeenLine } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';

describe('SeenLine', () => {
  it('without onShow is plain words', () => {
    renderWithKit(<SeenLine names="Seen by aiko" />);
    expect(screen.getByText('Seen by aiko')).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('with onShow is a button named by the names and the count, which opens a dialog', async () => {
    const onShow = vi.fn();
    const { user } = renderWithKit(<SeenLine names="Seen by aiko, ben" more="+3" onShow={onShow} />);
    const button = screen.getByRole('button', { name: /Seen by aiko, ben\s?\+3/ });
    expect(button).toHaveAttribute('aria-haspopup', 'dialog');
    await user.click(button);
    expect(onShow).toHaveBeenCalledTimes(1);
  });
});
