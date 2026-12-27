/**
 * Instance admin > Settings (shell/lounge/screens/instanceAdmin/SettingsSection.tsx): the form, its save call, the
 * server's refusal, and the read/write gates.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { SettingsSection } from '../../../../../shell/lounge/screens/instanceAdmin/SettingsSection';
import type { AdminSettingsRights } from '../../../../../data/instanceAdmin';
import type { InstanceSettingsResponseDto } from '../../../../../api-client/types.gen';

const RIGHTS: AdminSettingsRights = { read: true, write: true };

const settings = (overrides: Partial<InstanceSettingsResponseDto> = {}): InstanceSettingsResponseDto => ({
  id: 'instance-1',
  name: 'Semaphore',
  description: null,
  registrationMode: 'INVITE_ONLY',
  defaultStorageQuotaBytes: 50 * 1024 ** 3,
  maxFileSizeBytes: 500 * 1024 ** 2,
  createdAt: '2026-01-01T00:00:00.000Z',
  updatedAt: '2026-01-01T00:00:00.000Z',
  vapidPublicKey: null,
  vapidSubject: null,
  passwordSignIn: true,
  deviceLinkSignIn: true,
  encryptedDms: false,
  ...overrides,
});

const m = vi.hoisted(() => ({ save: vi.fn(), settings: vi.fn() }));

vi.mock('../../../../../data/adminSettings', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../../../data/adminSettings')>();
  return {
    ...actual,
    useInstanceSettings: () => m.settings(),
    useSaveInstanceSettings: () => ({ save: m.save, saving: false }),
  };
});

const render = (rights: AdminSettingsRights = RIGHTS) =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <SettingsSection rights={rights} onBack={() => {}} />
    </KitProvider>,
  );

describe('SettingsSection', () => {
  it('starts from the saved settings with plain registration labels', () => {
    m.settings.mockReturnValue({ settings: settings(), query: { isPending: false, isError: false, refetch: vi.fn() } });
    render();
    expect(screen.getByLabelText('Instance name')).toHaveValue('Semaphore');
    expect(screen.getByText('Registration needs an invite code.')).toBeInTheDocument();
    expect(screen.getByText('Invite only')).toBeInTheDocument();
  });

  it('saves the changed fields', async () => {
    m.save.mockResolvedValue(undefined);
    m.settings.mockReturnValue({ settings: settings(), query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user } = render();
    await user.clear(screen.getByLabelText('Instance name'));
    await user.type(screen.getByLabelText('Instance name'), 'Semaphore Chat');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(m.save).toHaveBeenCalledWith({
      name: 'Semaphore Chat',
      description: '',
      registrationMode: 'INVITE_ONLY',
      defaultQuotaGb: 50,
      maxFileSizeMb: 500,
    });
  });

  it("shows the server's refusal for a bad quota", async () => {
    m.save.mockRejectedValue({ statusCode: 400, message: 'The default quota must be at least 1 GB.' });
    m.settings.mockReturnValue({ settings: settings(), query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user } = render();
    const quota = screen.getByLabelText('Default storage quota (GB)');
    await user.clear(quota);
    await user.type(quota, '10');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('The default quota must be at least 1 GB.');
  });

  it('cannot save without changes or without UPDATE_INSTANCE_SETTINGS', () => {
    m.save.mockResolvedValue(undefined);
    m.settings.mockReturnValue({ settings: settings(), query: { isPending: false, isError: false, refetch: vi.fn() } });
    render({ read: true, write: false });
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
    expect(screen.getByLabelText('Instance name')).toBeDisabled();
  });

  it('a user without READ_INSTANCE_SETTINGS gets the no-access notice', () => {
    m.settings.mockReturnValue({ settings: undefined, query: { isPending: false, isError: false, refetch: vi.fn() } });
    render({ read: false, write: false });
    expect(screen.getByText("You don't have access")).toBeInTheDocument();
  });
});
