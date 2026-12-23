import { describe, it, expect, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { ThemeProvider, useTheme } from '../../contexts/ThemeContext';
import { createFakeElectronAPI, renderWithProviders } from '../test-utils';
import { setElectronAPIOverride } from '../../utils/electronBridge';

vi.mock('../../hooks/useResponsive', () => ({ useResponsive: () => ({ isDesktop: true }) }));
vi.mock('../../components/Settings/NotificationSettings', () => ({ default: () => null }));
vi.mock('../../components/Settings/InstallAppSettings', () => ({ default: () => null }));
vi.mock('../../components/Settings/VoiceSettings', () => ({ default: () => null }));
vi.mock('../../components/Settings/SessionsSettings', () => ({ default: () => null }));
vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

import SettingsPage from '../../pages/SettingsPage';
import { readDesignPreview, setDesignPreview } from '../../shell/designPreview';

function Setting() {
  return <p data-testid="setting">{String(useTheme().newDesign)}</p>;
}

const page = () => (
  <ThemeProvider>
    <SettingsPage />
    <Setting />
  </ThemeProvider>
);

describe('SettingsPage: New design switch (old shell)', () => {
  it('flips the setting both ways', async () => {
    const { user } = renderWithProviders(page());
    const toggle = await screen.findByRole('switch', { name: 'New design' });
    expect(toggle).toBeChecked();
    expect(
      screen.getByText('The old design will be removed in the next release. Synced to your account.'),
    ).toBeInTheDocument();
    await user.click(toggle);
    expect(screen.getByTestId('setting')).toHaveTextContent('false');
    expect(screen.getByRole('switch', { name: 'New design' })).not.toBeChecked();
    await user.click(screen.getByRole('switch', { name: 'New design' }));
    expect(screen.getByTestId('setting')).toHaveTextContent('true');
  });

  it('the switch drops this tab\'s design preview, so it shows what it says', async () => {
    setDesignPreview('classic');
    const { user } = renderWithProviders(page());
    await user.click(await screen.findByRole('switch', { name: 'New design' }));
    expect(readDesignPreview()).toBeNull();
  });

  it('has a "Get the app" card and nav entry where there is a native app', async () => {
    const agent = vi
      .spyOn(navigator, 'userAgent', 'get')
      .mockReturnValue('Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/140.0.0.0');
    renderWithProviders(page());
    expect(await screen.findByRole('heading', { name: 'Get the desktop app' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Download' })).toBeInTheDocument();
    expect(screen.getByText('Get the app')).toBeInTheDocument();
    agent.mockRestore();
  });

  it('is not offered in the desktop app', async () => {
    setElectronAPIOverride(createFakeElectronAPI());
    renderWithProviders(page());
    await screen.findByRole('navigation', { name: 'Settings sections' });
    expect(screen.queryByRole('switch', { name: 'New design' })).toBeNull();
  });
});
