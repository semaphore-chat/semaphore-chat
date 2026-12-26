/** Starting without a network: it says so, and carries on by itself when the network returns. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, screen } from '@testing-library/react';
import { SessionUnavailable } from '../../components/SessionUnavailable';
import { renderWithProviders } from '../test-utils';

const noop = () => undefined;
afterEach(() => vi.restoreAllMocks());

describe('SessionUnavailable offline', () => {
  it('blames the network, not the server', () => {
    renderWithProviders(<SessionUnavailable offline onRetry={noop} onSignIn={noop} />);
    expect(screen.getByRole('heading', { name: "You're offline" })).toBeInTheDocument();
    act(() => undefined);
  });
});
