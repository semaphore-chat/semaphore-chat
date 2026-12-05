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
    expect(toggle).not.toBeChecked();
    expect(screen.getByText('Try the redesigned app. Synced to your account.')).toBeInTheDocument();
    await user.click(toggle);
    expect(screen.getByTestId('setting')).toHaveTextContent('true');
    expect(screen.getByRole('switch', { name: 'New design' })).toBeChecked();
    await user.click(screen.getByRole('switch', { name: 'New design' }));
    expect(screen.getByTestId('setting')).toHaveTextContent('false');
  });

  it('is not offered in the desktop app', async () => {
    setElectronAPIOverride(createFakeElectronAPI());
    renderWithProviders(page());
    await screen.findByRole('navigation', { name: 'Settings sections' });
    expect(screen.queryByRole('switch', { name: 'New design' })).toBeNull();
  });
});
