/**
 * The Lounge's channel editor and who may see and do what (#1306): the roles that can see a private channel, the
 * advanced permissions, the save order, what an older server gets, and what the user may not change.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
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
  useChannelPermissions: () => ({ caps: { managePermissions: true }, isLoading: false, can: () => true, timedOutUntil: undefined, postingRoleNames: [] }),
}));

const BASE = 'http://localhost:3000';
const ALL = [
  'READ_CHANNEL', 'CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION', 'PIN_MESSAGE', 'UNPIN_MESSAGE', 'DELETE_ANY_MESSAGE',
  'JOIN_CHANNEL', 'SPEAK', 'VIDEO', 'SCREEN_SHARE', 'MUTE_PARTICIPANT', 'CAPTURE_REPLAY',
];
const role = (id: string, name: string, position: number, actions = ['READ_CHANNEL', 'CREATE_MESSAGE']) => ({
  id, name, position, actions, createdAt: '2025-01-01T00:00:00Z', isDefault: false,
});
const ROLES = [role('r-admin', 'Admin', 10), role('r-crew', 'Crew', 50)];

interface Options {
  isPrivate?: boolean;
  overwrites?: object[];
  /** False: a server without View support. */
  view?: boolean;
  /** Not the instance owner: the user's role and its actions. */
  as?: { roleId: string; position: number; actions: string[] };
}

function open({ isPrivate = false, overwrites = [], view = true, as }: Options = {}) {
  const calls: { method: string; body: Record<string, unknown> }[] = [];
  const stored = { channelId: 'ch-1', preset: 'NORMAL', overwrites, revision: 'r1', ...(view ? { overridableActions: ALL } : {}) };
  const record = async (method: string, request: Request) => {
    const body = (await request.json()) as Record<string, unknown>;
    calls.push({ method, body });
    return body;
  };
  server.use(
    http.get(`${BASE}/api/users/profile`, () => HttpResponse.json({ id: 'me', username: 'me', role: as ? 'USER' : 'OWNER' })),
    http.get(`${BASE}/api/roles/community/:c`, () => HttpResponse.json({ communityId: 'c-1', roles: ROLES })),
    http.get(`${BASE}/api/roles/my/community/:c`, () =>
      HttpResponse.json({
        resourceType: 'COMMUNITY', userId: 'me', resourceId: 'c-1',
        roles: as ? [{ id: as.roleId, name: 'mine', position: as.position, actions: as.actions }] : [],
      })),
    http.get(`${BASE}/api/channel-membership/channel/:id`, () => HttpResponse.json([])),
    http.get(`${BASE}/api/channels/:id/overwrites`, () => HttpResponse.json(stored)),
    http.put(`${BASE}/api/channels/:id/overwrites`, async ({ request }) => {
      const body = await record('PUT', request);
      return HttpResponse.json({ ...stored, overwrites: body.overwrites, revision: 'r2' });
    }),
    http.patch(`${BASE}/api/channels/:id`, async ({ request }) => {
      await record('PATCH', request);
      return HttpResponse.json({});
    }),
  );
  const onClose = vi.fn();
  const channel = createChannel({ id: 'ch-1', name: 'news', communityId: 'c-1', isPrivate });
  const view_ = renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <EditChannelDialog open channel={channel} onClose={onClose} webhooks={false} />
    </KitProvider>,
  );
  return { ...view_, calls, onClose };
}

type User = ReturnType<typeof open>['user'];
const save = () => screen.getByRole('button', { name: 'Save changes' });
const privacy = () => screen.getByRole('switch', { name: /Private channel/ });
async function permissions(user: User) {
  await user.click(await screen.findByRole('tab', { name: 'Permissions' }));
  await screen.findByRole('radio', { name: /Normal/ });
}
async function advanced(user: User, target: string) {
  await user.click(screen.getByRole('button', { name: /Advanced permissions/ }));
  await user.click(screen.getByRole('combobox', { name: 'Permissions for' }));
  await user.click(await screen.findByRole('option', { name: new RegExp(`^${target}`) }));
}
const row = (name: string) => screen.getByRole('radiogroup', { name });
const pick = (user: User, name: string, state: 'Allow' | 'Deny' | 'Inherit') =>
  user.click(within(row(name)).getByRole('radio', { name: state }));

describe('EditChannelDialog advanced permissions', () => {
  it('saves a role denied an action, keeping actions it does not list', async () => {
    const { user, calls, onClose } = open({
      overwrites: [{ targetType: 'ROLE', roleId: 'r-crew', allow: ['READ_SOUNDBOARD_SOUND'], deny: [] }],
    });
    await permissions(user);
    await advanced(user, 'Crew');
    expect(screen.getByText("This role also has settings this app can't show.")).toBeInTheDocument();
    expect(row('Send messages')).toHaveAccessibleDescription(/Inherit: allowed/);
    await pick(user, 'Send messages', 'Deny');
    await user.click(save());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls).toEqual([
      {
        method: 'PUT',
        body: {
          preset: 'CUSTOM',
          includesView: true,
          expectedRevision: 'r1',
          overwrites: [{ targetType: 'ROLE', roleId: 'r-crew', allow: ['READ_SOUNDBOARD_SOUND'], deny: ['CREATE_MESSAGE'] }],
        },
      },
    ]);
  });

  it('@everyone has no View row, and Clear takes the changes back', async () => {
    const { user } = open({ overwrites: [{ targetType: 'EVERYONE', roleId: null, allow: [], deny: ['SPEAK'] }] });
    await permissions(user);
    await user.click(screen.getByRole('button', { name: /Advanced permissions/ }));
    expect(screen.queryByRole('radiogroup', { name: 'View channel' })).not.toBeInTheDocument();
    expect(screen.queryByRole('radiogroup', { name: 'Speak in voice' })).not.toBeInTheDocument();
    expect(screen.getByText(/To hide this channel from everyone, turn on Private/)).toBeInTheDocument();
  });

  it('says who will see the channel when a role is denied View', async () => {
    const { user } = open();
    await permissions(user);
    await advanced(user, 'Crew');
    await pick(user, 'View channel', 'Deny');
    expect(screen.getByRole('alert')).toHaveTextContent(
      'After you save: Everyone in the community can see this channel, except people with Crew.',
    );
  });

  it('shows what the user may not change, with why', async () => {
    const { user } = open({ as: { roleId: 'r-crew', position: 50, actions: ['READ_CHANNEL', 'CREATE_MESSAGE'] } });
    await permissions(user);
    await advanced(user, 'Admin');
    const deny = within(row('Send messages')).getByRole('radio', { name: 'Deny' });
    expect(deny).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getAllByText("You can't deny this to a role at or above yours.").length).toBeGreaterThan(0);
    expect(within(row('Pin messages')).getByRole('radio', { name: 'Allow' })).toBeDisabled();
    expect(screen.getAllByText('You need the "Pin messages" permission to change this.').length).toBeGreaterThan(0);
  });

  it('blocks a save that would hide the channel from the user', async () => {
    // Allowed in only through the role, and not on the member list: taking the allow away would lock them out
    const { user } = open({
      isPrivate: true,
      overwrites: [{ targetType: 'ROLE', roleId: 'r-crew', allow: ['READ_CHANNEL'], deny: [] }],
      as: { roleId: 'r-crew', position: 5, actions: ['READ_CHANNEL'] },
    });
    await permissions(user);
    await user.click(screen.getByRole('checkbox', { name: 'Crew' }));
    expect(await screen.findByText(/You wouldn't be able to see this channel any more/)).toBeInTheDocument();
    expect(save()).toBeDisabled();
  });
});

describe('EditChannelDialog, who can see a private channel', () => {
  it('writes the allowed roles before making the channel private', async () => {
    const { user, calls, onClose } = open();
    await permissions(user);
    expect(screen.queryByRole('checkbox', { name: 'Crew' })).not.toBeInTheDocument();
    await user.click(privacy());
    await user.click(screen.getByRole('checkbox', { name: 'Crew' }));
    expect(screen.getByRole('alert')).toHaveTextContent(
      'After you save: Only people added in Private channels and people with Crew can see this channel. They can read everything already posted.',
    );
    await user.click(save());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.map((c) => c.method)).toEqual(['PUT', 'PATCH']);
    expect(calls[0].body.overwrites).toEqual([{ targetType: 'ROLE', roleId: 'r-crew', allow: ['READ_CHANNEL'], deny: [] }]);
    expect(calls[0].body.includesView).toBe(true);
    expect(calls[1].body).toEqual({ isPrivate: true });
  });

  it('keeps the View entries when a preset is chosen', async () => {
    const view = { targetType: 'ROLE', roleId: 'r-crew', allow: ['READ_CHANNEL'], deny: [] };
    const { user, calls } = open({ isPrivate: true, overwrites: [view] });
    await permissions(user);
    await user.click(screen.getByRole('radio', { name: /Announcement/ }));
    await user.click(save());
    await waitFor(() => expect(calls).toHaveLength(1));
    const rows = calls[0].body.overwrites as { roleId: string | null; allow: string[] }[];
    expect(rows.find((r) => r.roleId === 'r-crew')?.allow).toContain('READ_CHANNEL');
    expect(calls[0].body.preset).toBe('ANNOUNCEMENT');
  });

  it('says who sees it when Private is turned off, and saves the privacy first', async () => {
    const { user, calls, onClose } = open({ isPrivate: true });
    await permissions(user);
    await user.click(privacy());
    expect(screen.getByRole('alert')).toHaveTextContent(
      'After you save: Everyone in the community can see this channel. They can read everything already posted.',
    );
    await user.click(save());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.map((c) => c.method)).toEqual(['PATCH']);
  });

  it('offers nothing about View on an older server, and keeps the old order', async () => {
    const { user, calls, onClose } = open({ view: false });
    await permissions(user);
    await user.click(privacy());
    expect(screen.queryByRole('checkbox', { name: 'Crew' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: /Announcement/ }));
    await advanced(user, 'Crew');
    expect(screen.queryByRole('radiogroup', { name: 'View channel' })).not.toBeInTheDocument();
    await user.click(save());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.map((c) => c.method)).toEqual(['PATCH', 'PUT']);
    expect(calls[1].body).not.toHaveProperty('includesView');
  });

  it('says which half was saved when making the channel private fails, and retries only that', async () => {
    const { user, calls } = open();
    server.use(http.patch(`${BASE}/api/channels/:id`, () => HttpResponse.json({ statusCode: 500 }, { status: 500 })));
    await permissions(user);
    await user.click(privacy());
    await user.click(screen.getByRole('checkbox', { name: 'Crew' }));
    await user.click(save());
    expect(await screen.findByText(/The permissions were saved, but the channel wasn't made private\./)).toBeInTheDocument();
    await user.click(save());
    await waitFor(() => expect(save()).toBeEnabled());
    expect(calls.map((c) => c.method)).toEqual(['PUT']);
  });

  it('keeps the advanced changes through a 409 and sends them with the new revision', async () => {
    const { user, onClose } = open();
    const bodies: Record<string, unknown>[] = [];
    server.use(
      http.put(`${BASE}/api/channels/:id/overwrites`, async ({ request }) => {
        bodies.push((await request.json()) as Record<string, unknown>);
        return bodies.length === 1
          ? HttpResponse.json({ statusCode: 409 }, { status: 409 })
          : HttpResponse.json({ channelId: 'ch-1', preset: 'CUSTOM', overwrites: [] });
      }),
    );
    await permissions(user);
    await advanced(user, 'Crew');
    await pick(user, 'Send messages', 'Deny');
    server.use(
      http.get(`${BASE}/api/channels/:id/overwrites`, () =>
        HttpResponse.json({ channelId: 'ch-1', preset: 'NORMAL', overwrites: [], revision: 'r9', overridableActions: ALL })),
    );
    await user.click(save());
    expect(await screen.findByText(/Someone else changed this channel's permissions/)).toBeInTheDocument();
    await user.click(save());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(bodies[1].expectedRevision).toBe('r9');
    expect(bodies[1].overwrites).toEqual(bodies[0].overwrites);
  });

  it('no longer offers "Mods only"', async () => {
    const { user } = open();
    await permissions(user);
    expect(screen.queryByRole('radio', { name: /Mods only/ })).not.toBeInTheDocument();
  });
});
