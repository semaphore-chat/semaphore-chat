/**
 * The Lounge's channel editor (shell/lounge/pieces/channelAdmin/EditChannelDialog.tsx): a new webhook's secret URL
 * survives a tab switch, and closing while it is shown asks first; a 409 from the channel save lands on the name
 * field; and the permissions failure wording depends on whether a PATCH was sent.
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
    caps: { managePermissions: true },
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
    // The save runs the real PATCH/PUT; the preset counts as changed, so both steps can happen.
    presetChanged: () => true,
    useChannelPresetData: () => ({
      status: 'success',
      roles: [],
      actor: { bestPosition: null, held: 'all' },
      stored: stored.preset,
      overwrites: [],
      revision: stored.revision,
      refetch: () => {},
      reload: stored.reload,
    }),
  };
});

const stored = vi.hoisted(() => ({
  revision: undefined as string | undefined,
  reload: vi.fn(),
  preset: { preset: 'NORMAL' as const, postRoleIds: [] as string[], membersCanAttach: true },
}));

const BASE = 'http://localhost:3000';
const channel = createChannel({ id: 'ch-1', name: 'general', communityId: 'community-1' });
const WEBHOOK_URL = 'https://example.test/webhooks/wh-1/secret';

function renderEditor(onClose = vi.fn()) {
  const view = renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <EditChannelDialog open channel={channel} onClose={onClose} webhooks />
    </KitProvider>,
  );
  return { ...view, onClose };
}

const listWebhooks = () => http.get(`${BASE}/api/channels/ch-1/webhooks`, () => HttpResponse.json([]));
const createWebhook = () =>
  http.post(`${BASE}/api/channels/ch-1/webhooks`, () =>
    HttpResponse.json(
      { id: 'wh-1', name: 'CI bot', channelId: 'ch-1', createdAt: new Date().toISOString(), url: WEBHOOK_URL },
      { status: 201 },
    ),
  );

describe('EditChannelDialog webhooks', () => {
  it('keeps the secret URL across tabs and asks before closing while it is shown', async () => {
    server.use(listWebhooks(), createWebhook());
    const { user, onClose } = renderEditor();

    await user.click(await screen.findByRole('tab', { name: 'Webhooks' }));
    await user.type(await screen.findByLabelText('Webhook name'), 'CI bot');
    await user.click(screen.getByRole('button', { name: 'Create webhook' }));
    expect(await screen.findByText(WEBHOOK_URL)).toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: 'General' }));
    await user.click(screen.getByRole('tab', { name: 'Webhooks' }));
    expect(await screen.findByText(WEBHOOK_URL)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByRole('dialog', { name: 'Close the channel editor?' })).toHaveAccessibleDescription(
      "You haven't copied the webhook URL. Close anyway?",
    );
    expect(onClose).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: 'Close anyway' }));
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });
});

describe('EditChannelDialog save failures', () => {
  it('shows a 409 from the channel save on the name field and returns to General', async () => {
    let patches = 0;
    server.use(
      http.patch(`${BASE}/api/channels/ch-1`, () => {
        patches += 1;
        return HttpResponse.json(
          { statusCode: 409, message: 'A channel with that name already exists.' },
          { status: 409 },
        );
      }),
    );
    const { user } = renderEditor();

    const name = await screen.findByLabelText('Channel name');
    await user.clear(name);
    await user.type(name, 'lobby');
    await user.click(await screen.findByRole('tab', { name: 'Permissions' }));
    await user.click(screen.getByRole('button', { name: 'Save changes' }));

    expect(await screen.findByText('A channel with that name already exists. Pick another name.')).toBeInTheDocument();
    expect(screen.getByLabelText('Channel name')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByRole('tab', { name: 'General' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(patches).toBe(1);
  });

  it('says the channel was saved when only the permissions step fails after a PATCH', async () => {
    server.use(
      http.patch(`${BASE}/api/channels/ch-1`, () => HttpResponse.json(channel)),
      http.put(`${BASE}/api/channels/ch-1/overwrites`, () =>
        HttpResponse.json({ statusCode: 403, message: 'refused' }, { status: 403 }),
      ),
    );
    const { user } = renderEditor();

    const name = await screen.findByLabelText('Channel name');
    await user.clear(name);
    await user.type(name, 'lobby');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));

    expect(await screen.findByRole('alert')).toHaveTextContent(
      "The channel was saved, but its permissions weren't. Try again.",
    );
  });

  it('does not claim the channel was saved when no PATCH was sent', async () => {
    let patches = 0;
    server.use(
      http.patch(`${BASE}/api/channels/ch-1`, () => {
        patches += 1;
        return HttpResponse.json(channel);
      }),
      http.put(`${BASE}/api/channels/ch-1/overwrites`, () =>
        HttpResponse.json({ statusCode: 403, message: 'refused' }, { status: 403 }),
      ),
    );
    const { user } = renderEditor();

    await screen.findByLabelText('Channel name');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));

    expect(await screen.findByRole('alert')).toHaveTextContent("Couldn't save the permissions. Try again.");
    expect(patches).toBe(0);
  });
});

describe('EditChannelDialog, two admins editing at once', () => {
  const capture = (answer: (expected: string | undefined) => number) => {
    const bodies: { expectedRevision?: string }[] = [];
    server.use(
      http.put(`${BASE}/api/channels/ch-1/overwrites`, async ({ request }) => {
        const body = (await request.json()) as { expectedRevision?: string };
        bodies.push(body);
        const status = answer(body.expectedRevision);
        return HttpResponse.json(status === 200 ? { channelId: 'ch-1', preset: 'NORMAL', overwrites: [] } : { statusCode: status }, { status });
      }),
    );
    return bodies;
  };

  it('keeps the editor open on a 409, reloads, and saves again with the new revision', async () => {
    stored.revision = 'r1';
    stored.reload.mockResolvedValue({ stored: { preset: 'CUSTOM', postRoleIds: [], membersCanAttach: true }, revision: 'r2', rows: [], roles: [] });
    const bodies = capture((expected) => (expected === 'r2' ? 200 : 409));
    const { user, onClose } = renderEditor();

    await user.click(await screen.findByRole('button', { name: 'Save changes' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(
      "Someone else changed this channel's permissions. Your changes are now on top of theirs: check them, then save again.",
    );
    expect(stored.reload).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('tab', { name: 'Permissions' })).toHaveAttribute('aria-selected', 'true');
    // The preset was not touched, so it shows what is stored now
    expect(screen.getByRole('radio', { name: /Custom/ })).toBeChecked();
    expect(onClose).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(bodies.map((body) => body.expectedRevision)).toEqual(['r1', 'r2']);
  });

  it('sends no expectedRevision when the server gives no revision', async () => {
    stored.revision = undefined;
    const bodies = capture(() => 200);
    const { user, onClose } = renderEditor();
    await user.click(await screen.findByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(bodies).toHaveLength(1);
    expect(bodies[0]).not.toHaveProperty('expectedRevision');
  });
});
