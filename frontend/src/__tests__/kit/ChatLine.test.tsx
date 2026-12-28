import { describe, expect, it } from 'vitest';
import { screen } from '@testing-library/react';
import { renderWithKit as renderWithProviders } from '../test-utils/renderWithKit';
import { Button, ChatLine } from '../../kit';

describe('ChatLine', () => {
  it('shows the title, the sentence and what is under them', () => {
    renderWithProviders(
      <ChatLine variant="card" icon="MessageSquareLock" title="Waiting" text="Say yes there.">
        <Button>No devices</Button>
      </ChatLine>,
    );
    expect(screen.getByText('Waiting')).toBeInTheDocument();
    expect(screen.getByText('Say yes there.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'No devices' })).toBeInTheDocument();
  });

  it('keeps its icon out of the accessible text', () => {
    renderWithProviders(<ChatLine icon="LockOpen" tone="warning" title="Turned off" />);
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
  });
});
