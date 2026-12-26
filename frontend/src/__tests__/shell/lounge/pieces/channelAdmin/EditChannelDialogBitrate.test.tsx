/** The channel editor's Bitrate field: voice channels only, saved only when changed, and cleared with null. */
import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../../msw/server';
import { renderWithProviders } from '../../../../test-utils';
import { createChannel } from '../../../../test-utils/factories';
import { voiceMegabytesPerHour } from '../../../../../data/channelAdmin';
import { KitProvider } from '../../../../../kit';
import { EditChannelDialog } from '../../../../../shell/lounge/pieces/channelAdmin/EditChannelDialog';

vi.mock('../../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

vi.mock('../../../../../hooks/useChannelPermissions', () => ({
  useChannelPermissions: () => ({ caps: { managePermissions: false }, can: () => true }),
}));

vi.mock('../../../../../data/channelAdmin', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../../../data/channelAdmin')>()),
  useChannelPresetData: () => ({
    status: 'pending',
    roles: [],
    actor: { bestPosition: null, held: 'all' },
    stored: { preset: 'NORMAL', postRoleIds: [], membersCanAttach: true },
    overwrites: [],
    refetch: () => {},
    reload: async () => null,
  }),
}));

function renderEditor(type: 'TEXT' | 'VOICE', voiceBitrateKbps: number | null | undefined) {
  const channel = createChannel({ id: 'ch-1', name: 'lounge', communityId: 'community-1', type, voiceBitrateKbps: voiceBitrateKbps as number | null });
  const onClose = vi.fn();
  const bodies: Record<string, unknown>[] = [];
  server.use(
    http.patch('http://localhost:3000/api/channels/ch-1', async ({ request }) => {
      bodies.push((await request.json()) as Record<string, unknown>);
      return HttpResponse.json(channel);
    }),
  );
  const view = renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <EditChannelDialog open channel={channel} onClose={onClose} webhooks={false} />
    </KitProvider>,
  );
  return { ...view, onClose, bodies };
}

async function pick(user: ReturnType<typeof renderEditor>['user'], option: string) {
  await user.click(screen.getByRole('combobox', { name: 'Bitrate' }));
  await user.click(await screen.findByRole('option', { name: option }));
  await user.click(screen.getByRole('button', { name: 'Save changes' }));
}

describe('EditChannelDialog bitrate', () => {
  it('is not offered on a text channel', () => {
    renderEditor('TEXT', null);
    expect(screen.queryByRole('combobox', { name: 'Bitrate' })).not.toBeInTheDocument();
  });

  it('reads a field an older server leaves out as Default, and does not send it', async () => {
    const { user, onClose, bodies } = renderEditor('VOICE', undefined);
    expect(screen.getByRole('combobox', { name: 'Bitrate' })).toHaveTextContent('Default');

    await user.type(screen.getByRole('textbox', { name: /name/i }), '-2');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(bodies).toEqual([{ name: 'lounge-2' }]);
  });

  it('saves a chosen bitrate alone', async () => {
    const { user, onClose, bodies } = renderEditor('VOICE', null);
    await pick(user, '64 kbps');

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(bodies).toEqual([{ voiceBitrateKbps: 64 }]);
  });

  it('sends null to go back to the default', async () => {
    const { user, onClose, bodies } = renderEditor('VOICE', 128);
    await pick(user, 'Default');

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(bodies).toEqual([{ voiceBitrateKbps: null }]);
  });

  it('says what it costs, and what browsers really send above 256', async () => {
    const { user } = renderEditor('VOICE', 64);
    expect(screen.getByText(/up to about 67 MB an hour/)).toBeInTheDocument();

    await user.click(screen.getByRole('combobox', { name: 'Bitrate' }));
    await user.click(await screen.findByRole('option', { name: '384 kbps' }));
    expect(screen.getByText(/at most about 256 kbps/)).toBeInTheDocument();
    expect(screen.getByText(/up to about 124 MB an hour/)).toBeInTheDocument();
  });

  it('counts redundant audio only up to 192 kbps, and at most 256 kbps of voice above it', () => {
    expect([64, 192, 256, 384].map(voiceMegabytesPerHour)).toEqual([67, 182, 124, 124]);
  });
});
