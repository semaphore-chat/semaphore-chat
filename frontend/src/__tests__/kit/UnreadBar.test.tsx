import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { KitProvider, UnreadBar } from '../../kit';
import { renderWithProviders } from '../test-utils';

describe('UnreadBar', () => {
  it('is a region with a button named by its label, which jumps, and Mark as read, which does not', async () => {
    const onJump = vi.fn();
    const onMarkRead = vi.fn();
    const { user } = renderWithProviders(
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <UnreadBar label="12 new messages since 3:42 PM" onJump={onJump} onMarkRead={onMarkRead} />
      </KitProvider>,
    );
    expect(screen.getByRole('region', { name: 'Unread messages' })).toBeInTheDocument();
    const jump = screen.getByRole('button', { name: '12 new messages since 3:42 PM' });
    expect(jump).toHaveAttribute('aria-description', 'Jump to the first unread message');

    await user.tab();
    expect(jump).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(onJump).toHaveBeenCalledTimes(1);
    expect(onMarkRead).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: 'Mark as read' }));
    expect(onMarkRead).toHaveBeenCalledTimes(1);
    expect(onJump).toHaveBeenCalledTimes(1);
  });
});
