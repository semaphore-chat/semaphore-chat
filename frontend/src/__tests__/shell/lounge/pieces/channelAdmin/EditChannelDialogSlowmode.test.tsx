/**
 * The channel editor's Slow mode field: text channels only, the presets plus an unlisted value shown as it is,
 * and saved through the existing PATCH only when changed.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../../msw/server';
import { renderWithProviders } from '../../../../test-utils';
import { createChannel } from '../../../../test-utils/factories';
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
  useChannelPermissions: () => ({
    caps: { managePermissions: false },
    isLoading: false,
    can: () => true,
    timedOutUntil: undefined,
    postingRoleNames: [],
  }),
}));

vi.mock('../../../../../data/channelAdmin', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../../../data/channelAdmin')>();
  return {
    ...actual,
    useChannelPresetData: () => ({
      status: 'pending',
      roles: [],
      actor: { bestPosition: null, held: 'all' },
      stored: { preset: 'NORMAL', postRoleIds: [], membersCanAttach: true },
      overwrites: [],
      refetch: () => {},
      reload: async () => null,
    }),
  };
});

const BASE = 'http://localhost:3000';

function renderEditor(channel = createChannel({ id: 'ch-1', name: 'general', communityId: 'community-1', slowmodeSeconds: 0 })) {
  const onClose = vi.fn();
  const bodies: Record<string, unknown>[] = [];
  server.use(
    http.patch(`${BASE}/api/channels/ch-1`, async ({ request }) => {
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

describe('EditChannelDialog slow mode', () => {
  it('saves a changed slow mode only, not the name', async () => {
    const { user, onClose, bodies } = renderEditor();
    const picker = screen.getByRole('combobox', { name: 'Slow mode' });
    expect(picker).toHaveTextContent('Off');
    await user.click(picker);
    await user.click(await screen.findByRole('option', { name: '1 minute' }));
    expect(picker).toHaveTextContent('1 minute');

    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(bodies).toEqual([{ slowmodeSeconds: 60 }]);
  });

  it('shows an unlisted value as it is and leaves it alone unless picked', async () => {
    const { user, onClose, bodies } = renderEditor(
      createChannel({ id: 'ch-1', name: 'general', communityId: 'community-1', slowmodeSeconds: 45 }),
    );
    expect(screen.getByRole('combobox', { name: 'Slow mode' })).toHaveTextContent('45 seconds');
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();

    const name = screen.getByLabelText('Channel name');
    await user.clear(name);
    await user.type(name, 'lobby');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(bodies).toEqual([{ name: 'lobby' }]);
  });

  it('keeps an unlisted stored value in the list after another is picked', async () => {
    const { user } = renderEditor(
      createChannel({ id: 'ch-1', name: 'general', communityId: 'community-1', slowmodeSeconds: 45 }),
    );
    const picker = screen.getByRole('combobox', { name: 'Slow mode' });
    await user.click(picker);
    await user.click(await screen.findByRole('option', { name: '1 minute' }));
    await user.click(picker);
    await user.click(await screen.findByRole('option', { name: '45 seconds' }));
    expect(picker).toHaveTextContent('45 seconds');
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
  });

  it('shows no slow mode choice on a voice channel', () => {
    renderEditor(createChannel({ id: 'ch-1', name: 'Lounge', communityId: 'community-1', type: 'VOICE', slowmodeSeconds: 30 }));
    expect(screen.queryByRole('combobox', { name: 'Slow mode' })).toBeNull();
  });
});
