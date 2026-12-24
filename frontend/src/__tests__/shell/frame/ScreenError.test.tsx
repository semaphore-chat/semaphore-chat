/** The frame's "this screen could not be shown": Try again, Reload (with the call warning) and the way back. */
import { describe, it, expect, vi, afterEach } from 'vitest';
import { screen } from '@testing-library/react';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { VoiceProvider } from '../../../contexts/VoiceProvider';
import { VoiceSessionType, type VoiceState } from '../../../contexts/VoiceContext';
import { ScreenError } from '../../../shell/lounge/frame/ScreenError';

const WARNING = 'Your call is still connected. Reload ends it.';

function renderError(voice?: Partial<VoiceState>) {
  return renderWithProviders(
    <VoiceProvider initialState={voice}>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <ScreenError onRetry={() => {}} />
      </KitProvider>
    </VoiceProvider>,
  );
}

describe('ScreenError', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
  });

  it('offers Reload next to Try again', async () => {
    const reload = vi.fn();
    vi.spyOn(window, 'location', 'get').mockReturnValue({ ...window.location, reload } as Location);
    const { user } = renderError();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    expect(screen.queryByText(WARNING)).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Reload' }));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['connected', { contextType: VoiceSessionType.Channel, isConnected: true }],
    ['joining', { isConnecting: true }],
  ])('warns that Reload ends a call that is %s', (_name, voice) => {
    renderError(voice);
    expect(screen.getByText(WARNING)).toBeInTheDocument();
  });
});
