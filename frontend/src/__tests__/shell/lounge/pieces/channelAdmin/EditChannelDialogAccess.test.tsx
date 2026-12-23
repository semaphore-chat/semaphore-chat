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
  preset?: string;
  keptOnListCount?: number;
  /** The server says the channel's privacy with the permissions. */
  saysPrivacy?: boolean;
  /** The user is on the private channel's member list. */
  listed?: boolean;
  roles?: ReturnType<typeof role>[];
}

function open({ isPrivate = false, overwrites = [], view = true, as, preset = 'NORMAL', keptOnListCount, roles = ROLES, saysPrivacy = false, listed = false }: Options = {}) {
  const calls: { method: string; body: Record<string, unknown> }[] = [];
  const stored = { channelId: 'ch-1', preset, overwrites, revision: 'r1', keptOnListCount, ...(saysPrivacy ? { isPrivate } : {}), ...(view ? { overridableActions: ALL } : {}) };
  const record = async (method: string, request: Request) => {
    const body = (await request.json()) as Record<string, unknown>;
    calls.push({ method, body });
    return body;
  };
  server.use(
    http.get(`${BASE}/api/users/profile`, () => HttpResponse.json({ id: 'me', username: 'me', role: as ? 'USER' : 'OWNER' })),
    http.get(`${BASE}/api/roles/community/:c`, () => HttpResponse.json({ communityId: 'c-1', roles })),
    http.get(`${BASE}/api/roles/my/community/:c`, () =>
      HttpResponse.json({
        resourceType: 'COMMUNITY', userId: 'me', resourceId: 'c-1',
        roles: as ? [{ id: as.roleId, name: 'mine', position: as.position, actions: as.actions }] : [],
      })),
    http.get(`${BASE}/api/channel-membership/channel/:id`, () =>
      HttpResponse.json(listed ? [{ id: 'm-1', userId: 'me', channelId: 'ch-1', user: { username: 'me', displayName: null, avatarUrl: null } }] : [])),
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
    const { user, calls } = open({ overwrites: [{ targetType: 'EVERYONE', roleId: null, allow: [], deny: ['CREATE_MESSAGE'] }] });
    await permissions(user);
    await user.click(screen.getByRole('button', { name: /Advanced permissions/ }));
    expect(screen.queryByRole('radiogroup', { name: 'View channel' })).not.toBeInTheDocument();
    expect(screen.queryByRole('radiogroup', { name: 'Speak in voice' })).not.toBeInTheDocument();
    expect(screen.getByText(/To hide this channel from everyone, turn on Private/)).toBeInTheDocument();
    expect(within(row('Send messages')).getByRole('radio', { name: 'Deny' })).toBeChecked();
    await user.click(screen.getByRole('button', { name: "Clear @everyone's changes" }));
    expect(within(row('Send messages')).getByRole('radio', { name: 'Inherit' })).toBeChecked();
    await user.click(save());
    await waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0].body.overwrites).toEqual([]);
  });

  it('marks the targets with their own settings "(custom)"', async () => {
    const { user } = open({ overwrites: [{ targetType: 'ROLE', roleId: 'r-crew', allow: [], deny: ['CREATE_MESSAGE'] }] });
    await permissions(user);
    await user.click(screen.getByRole('button', { name: /Advanced permissions/ }));
    await user.click(screen.getByRole('combobox', { name: 'Permissions for' }));
    expect(await screen.findByRole('option', { name: 'Crew (custom)' })).toBeInTheDocument();
  });

  it('warns that denying a lower role takes it from people above, and offers to keep it for them', async () => {
    const roles = [role('r-admin', 'Admin', 10), role('r-mod', 'Moderator', 20), role('r-crew', 'Crew', 50)];
    const { user, calls } = open({ roles, as: { roleId: 'r-mod', position: 20, actions: ['READ_CHANNEL', 'CREATE_MESSAGE'] } });
    await permissions(user);
    await advanced(user, 'Crew');
    expect(screen.queryByText(/would lose this/)).not.toBeInTheDocument();
    await pick(user, 'Send messages', 'Deny');
    expect(screen.getByText(/People ranked at or above you who also have Crew would lose this/)).toBeInTheDocument();
    expect(screen.getByText(/It can be allowed for Admin and Moderator too/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Allow it for them' }));
    expect(screen.queryByText(/would lose this/)).not.toBeInTheDocument();
    await user.click(save());
    await waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0].body.overwrites).toEqual([
      { targetType: 'ROLE', roleId: 'r-crew', allow: [], deny: ['CREATE_MESSAGE'] },
      { targetType: 'ROLE', roleId: 'r-admin', allow: ['CREATE_MESSAGE'], deny: [] },
      { targetType: 'ROLE', roleId: 'r-mod', allow: ['CREATE_MESSAGE'], deny: [] },
    ]);
  });

  it.each([
    ['one role', 'r-admin', 10, 'Kept for Admin, which ranks at or above yours.'],
    ['several roles', 'r-mod', 20, 'Kept for Admin, Moderator, which rank at or above yours.'],
  ])('says which roles keep what @everyone loses: %s', async (_name, roleId, position, note) => {
    const roles = [role('r-admin', 'Admin', 10), role('r-mod', 'Moderator', 20), role('r-crew', 'Crew', 50)];
    const { user } = open({ roles, as: { roleId, position, actions: ['READ_CHANNEL', 'CREATE_MESSAGE'] } });
    await permissions(user);
    await user.click(screen.getByRole('button', { name: /Advanced permissions/ }));
    await pick(user, 'Send messages', 'Deny');
    expect(screen.getByText(note)).toBeInTheDocument();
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
  it('sends the allowed roles and the privacy in one save', async () => {
    const { user, calls, onClose } = open({ keptOnListCount: 212 });
    await permissions(user);
    expect(screen.queryByRole('checkbox', { name: 'Crew' })).not.toBeInTheDocument();
    await user.click(privacy());
    await user.click(screen.getByRole('checkbox', { name: 'Crew' }));
    expect(screen.getByRole('alert')).toHaveTextContent(
      'After you save: Only people added in Private channels and people with Crew can see this channel. ' +
        '212 people already on its list keep seeing it. The instance owner always sees it. ' +
        'People with Crew can read everything already posted.',
    );
    await user.click(save());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls).toEqual([
      {
        method: 'PUT',
        body: {
          preset: 'NORMAL',
          isPrivate: true,
          includesView: true,
          expectedRevision: 'r1',
          overwrites: [{ targetType: 'ROLE', roleId: 'r-crew', allow: ['READ_CHANNEL'], deny: [] }],
        },
      },
    ]);
  });

  it('says one person, or no one, on the list keeps seeing it', async () => {
    const one = open({ keptOnListCount: 1 });
    await permissions(one.user);
    await one.user.click(privacy());
    expect(screen.getByRole('alert')).toHaveTextContent('1 person already on its list keeps seeing it.');
    one.unmount();
    const none = open({ keptOnListCount: 0 });
    await permissions(none.user);
    await none.user.click(privacy());
    expect(screen.getByRole('alert')).toHaveTextContent('No one already on its list keeps seeing it.');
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
    expect(calls[0].body).not.toHaveProperty('isPrivate');
  });

  it('says who sees it when Private is turned off, and sends one save', async () => {
    const { user, calls, onClose } = open({ isPrivate: true });
    await permissions(user);
    await user.click(privacy());
    expect(screen.getByRole('alert')).toHaveTextContent(
      'After you save: Everyone in the community can see this channel. Anyone who can see it can read everything already posted.',
    );
    await user.click(save());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls).toEqual([
      { method: 'PUT', body: { preset: 'NORMAL', isPrivate: false, includesView: true, expectedRevision: 'r1', overwrites: [] } },
    ]);
  });

  it('keeps the name on the PATCH, without the privacy', async () => {
    const { user, calls, onClose } = open();
    await permissions(user);
    await user.click(privacy());
    await user.click(screen.getByRole('tab', { name: 'General' }));
    await user.type(screen.getByRole('textbox', { name: /Channel name/ }), '-2');
    await user.click(save());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.map((c) => c.method)).toEqual(['PATCH', 'PUT']);
    expect(calls[0].body).toEqual({ name: 'news-2' });
    expect(calls[1].body.isPrivate).toBe(true);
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
    expect(calls[0].body).toEqual({ isPrivate: true });
    expect(calls[1].body).not.toHaveProperty('includesView');
    expect(calls[1].body).not.toHaveProperty('isPrivate');
  });

  it('says why a refused save saved nothing, and sends all of it again', async () => {
    const { user } = open();
    const bodies: Record<string, unknown>[] = [];
    server.use(
      http.put(`${BASE}/api/channels/:id/overwrites`, async ({ request }) => {
        bodies.push((await request.json()) as Record<string, unknown>);
        return HttpResponse.json({ statusCode: 403, message: 'No.' }, { status: 403 });
      }),
    );
    await permissions(user);
    await user.click(privacy());
    await user.click(screen.getByRole('checkbox', { name: 'Crew' }));
    await user.click(save());
    expect(await screen.findByText("Couldn't save the permissions. Try again. No.")).toBeInTheDocument();
    await user.click(save());
    await waitFor(() => expect(bodies).toHaveLength(2));
    expect(bodies[1]).toEqual(bodies[0]);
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

  it('after a 409, a preset this user did not touch follows what is stored now', async () => {
    const { user, onClose } = open({ isPrivate: true });
    const bodies: Record<string, unknown>[] = [];
    const theirs = [{ targetType: 'EVERYONE', roleId: null, allow: [], deny: ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'] }];
    server.use(
      http.put(`${BASE}/api/channels/:id/overwrites`, async ({ request }) => {
        bodies.push((await request.json()) as Record<string, unknown>);
        return bodies.length === 1
          ? HttpResponse.json({ statusCode: 409 }, { status: 409 })
          : HttpResponse.json({ channelId: 'ch-1', preset: 'READ_ONLY', overwrites: [] });
      }),
    );
    await permissions(user);
    await user.click(screen.getByRole('checkbox', { name: 'Crew' }));
    server.use(
      http.get(`${BASE}/api/channels/:id/overwrites`, () =>
        HttpResponse.json({ channelId: 'ch-1', preset: 'READ_ONLY', overwrites: theirs, revision: 'r9', overridableActions: ALL })),
    );
    await user.click(save());
    expect(await screen.findByText(/Someone else changed this channel's permissions/)).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: /Read-only/ })).toBeChecked();
    await user.click(save());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(bodies[1].preset).toBe('READ_ONLY');
    expect(bodies[1].overwrites).toEqual([...theirs, { targetType: 'ROLE', roleId: 'r-crew', allow: ['READ_CHANNEL'], deny: [] }]);
  });

  it('shows Custom, and keeps the rows, for a role allowed only part of what a preset takes', async () => {
    const overwrites = [
      { targetType: 'EVERYONE', roleId: null, allow: [], deny: ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'] },
      { targetType: 'ROLE', roleId: 'r-crew', allow: ['CREATE_REACTION'], deny: [] },
    ];
    const { user, calls } = open({ isPrivate: true, preset: 'READ_ONLY', overwrites });
    await permissions(user);
    expect(screen.getByRole('radio', { name: /Custom/ })).toBeChecked();
    expect(screen.getByRole('button', { name: /Advanced permissions/ })).toHaveTextContent('Custom');
    await user.click(screen.getByRole('checkbox', { name: 'Crew' }));
    await user.click(save());
    await waitFor(() => expect(calls).toHaveLength(1));
    // Only who sees it changed: the stored preset value stays
    expect(calls[0].body.preset).toBe('READ_ONLY');
    expect(calls[0].body.overwrites).toContainEqual({ targetType: 'ROLE', roleId: 'r-crew', allow: ['CREATE_REACTION', 'READ_CHANNEL'], deny: [] });
  });

  it('leaves a role deleted meanwhile out of the save', async () => {
    const { user, queryClient } = open();
    const bodies: { overwrites: { roleId: string | null }[] }[] = [];
    server.use(
      http.put(`${BASE}/api/channels/:id/overwrites`, async ({ request }) => {
        bodies.push((await request.json()) as (typeof bodies)[number]);
        return HttpResponse.json({ channelId: 'ch-1', preset: 'CUSTOM', overwrites: [] });
      }),
    );
    await permissions(user);
    await advanced(user, 'Crew');
    await pick(user, 'Send messages', 'Deny');
    await user.click(screen.getByRole('combobox', { name: 'Permissions for' }));
    await user.click(await screen.findByRole('option', { name: /^Admin/ }));
    await pick(user, 'Send messages', 'Allow');
    server.use(http.get(`${BASE}/api/roles/community/:c`, () => HttpResponse.json({ communityId: 'c-1', roles: [ROLES[0]] })));
    await queryClient.invalidateQueries();
    await waitFor(() => expect(screen.queryByText(/Crew/)).not.toBeInTheDocument());
    await user.click(save());
    await waitFor(() => expect(bodies).toHaveLength(1));
    expect(bodies[0].overwrites.map((o) => o.roleId)).toEqual(['r-admin']);
  });

  describe('a save refused because the privacy changed since it was loaded', () => {
    /** The channel is `from` until the first save, which is refused; then it is the other. */
    async function refusedOnce(from: boolean, edit: (user: User) => Promise<void>) {
      const opened = open({ isPrivate: from, saysPrivacy: true });
      const bodies: Record<string, unknown>[] = [];
      server.use(
        http.put(`${BASE}/api/channels/:id/overwrites`, async ({ request }) => {
          bodies.push((await request.json()) as Record<string, unknown>);
          return bodies.length === 1
            ? HttpResponse.json({ statusCode: 409 }, { status: 409 })
            : HttpResponse.json({ channelId: 'ch-1', preset: 'NORMAL', overwrites: [] });
        }),
      );
      await permissions(opened.user);
      await edit(opened.user);
      server.use(
        http.get(`${BASE}/api/channels/:id/overwrites`, () =>
          HttpResponse.json({ channelId: 'ch-1', preset: 'NORMAL', isPrivate: !from, overwrites: [], revision: 'r1', overridableActions: ALL })),
      );
      await opened.user.click(save());
      expect(await screen.findByText(/Someone else changed this channel's permissions/)).toBeInTheDocument();
      expect(bodies[0].expectedIsPrivate).toBe(from);
      return { ...opened, bodies };
    }
    const announce = (user: User) => user.click(screen.getByRole('radio', { name: /Announcement/ }));
    const toggle = (user: User) => user.click(privacy());

    it.each([false, true])('an untouched switch follows the server (private was %s)', async (from) => {
      const { user, bodies, onClose } = await refusedOnce(from, announce);
      if (from) expect(privacy()).not.toBeChecked();
      else expect(privacy()).toBeChecked();
      // Worked out from the new state: nothing about privacy changes with this save
      expect(screen.queryByText(/already on its list/)).not.toBeInTheDocument();
      expect(screen.queryByText(/Anyone who can see it can read/)).not.toBeInTheDocument();
      expect(screen.queryByText(/After you save/)).not.toBeInTheDocument();
      if (!from) expect(screen.getByText('Only people added in Private channels can see this channel.')).toBeInTheDocument();
      await user.click(save());
      await waitFor(() => expect(onClose).toHaveBeenCalled());
      expect(bodies[1]).not.toHaveProperty('isPrivate');
      expect(bodies[1].expectedIsPrivate).toBe(!from);
    });

    it.each([false, true])('a touched switch stays (private was %s)', async (from) => {
      const { user, bodies, onClose } = await refusedOnce(from, async (u) => {
        await toggle(u);
        await announce(u);
      });
      if (from) expect(privacy()).not.toBeChecked();
      else expect(privacy()).toBeChecked();
      // The server is there already: the save no longer changes it
      expect(screen.queryByText(/already on its list/)).not.toBeInTheDocument();
      await user.click(save());
      await waitFor(() => expect(onClose).toHaveBeenCalled());
      expect(bodies[1]).not.toHaveProperty('isPrivate');
      expect(bodies[1].expectedIsPrivate).toBe(!from);
    });

    it('sends no expectation to a server that does not say the privacy', async () => {
      const { user, calls } = open();
      await permissions(user);
      await announce(user);
      await user.click(save());
      await waitFor(() => expect(calls).toHaveLength(1));
      expect(calls[0].body).not.toHaveProperty('expectedIsPrivate');
    });
  });

  describe('a preset with an automatic allow for part of what it takes', () => {
    const MANAGES = 'MANAGE_CHANNEL_PERMISSIONS';
    const roles = [
      role('r-admin', 'Admin', 10, ['READ_CHANNEL', 'CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION', MANAGES]),
      // The author's role: only part of what the presets take
      role('r-mod', 'Moderator', 20, ['READ_CHANNEL', 'CREATE_MESSAGE', MANAGES]),
      role('r-crew', 'Crew', 50),
    ];
    const viewers = [
      ['the author', { roleId: 'r-mod', position: 20 }],
      ['an admin', { roleId: 'r-admin', position: 10 }],
      ['the owner', null],
    ] as const;
    const sets = [
      ['READ_ONLY', /Read-only/, ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION']],
      ['ANNOUNCEMENT', /Announcement/, ['CREATE_MESSAGE', 'ATTACH_FILES']],
    ] as const;
    const cases = sets.flatMap(([preset, name, deny]) => viewers.map(([who, as]) => [preset, who, name, deny, as] as const));

    it.each(cases)('%s reads as itself to %s, and keeps its value and rows', async (preset, _who, name, deny, as) => {
      const overwrites = [
        { targetType: 'EVERYONE', roleId: null, allow: [], deny: [...deny] },
        { targetType: 'ROLE', roleId: 'r-mod', allow: ['CREATE_MESSAGE'], deny: [] },
      ];
      const actions = ALL.concat(MANAGES);
      const { user, calls } = open({ preset, overwrites, roles, isPrivate: true, listed: true, ...(as ? { as: { ...as, actions } } : {}) });
      await permissions(user);
      expect(screen.getByRole('radio', { name })).toBeChecked();
      expect(screen.queryByRole('radio', { name: /Custom/ })).not.toBeInTheDocument();
      // A save that leaves the preset alone: the first "Crew" is under who can see it
      await user.click(screen.getAllByRole('checkbox', { name: 'Crew' })[0]);
      await user.click(save());
      await waitFor(() => expect(calls).toHaveLength(1));
      expect(calls[0].body.preset).toBe(preset);
      expect(calls[0].body.overwrites).toEqual(
        expect.arrayContaining([...overwrites, { targetType: 'ROLE', roleId: 'r-crew', allow: ['READ_CHANNEL'], deny: [] }]),
      );
    });

    it.each(viewers)('changing who posts keeps it (%s)', async (_who, as) => {
      const overwrites = [
        { targetType: 'EVERYONE', roleId: null, allow: [], deny: ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'] },
        { targetType: 'ROLE', roleId: 'r-mod', allow: ['CREATE_MESSAGE'], deny: [] },
      ];
      const { user, calls } = open({ preset: 'READ_ONLY', overwrites, roles, ...(as ? { as: { ...as, actions: ALL.concat(MANAGES) } } : {}) });
      await permissions(user);
      await user.click(screen.getByRole('checkbox', { name: 'Crew' }));
      await user.click(save());
      await waitFor(() => expect(calls).toHaveLength(1));
      const rows = calls[0].body.overwrites as { roleId: string | null; allow: string[] }[];
      expect(rows.find((r) => r.roleId === 'r-mod')?.allow).toContain('CREATE_MESSAGE');
      expect(rows.find((r) => r.roleId === 'r-crew')?.allow).toContain('CREATE_MESSAGE');
    });

    it('a save of a set shown as Custom keeps the stored preset value', async () => {
      const overwrites = [{ targetType: 'ROLE', roleId: 'r-crew', allow: ['CREATE_MESSAGE'], deny: [] }];
      const { user, calls } = open({ preset: 'NORMAL', overwrites, isPrivate: true });
      await permissions(user);
      await user.click(screen.getByRole('checkbox', { name: 'Crew' }));
      await user.click(save());
      await waitFor(() => expect(calls).toHaveLength(1));
      expect(calls[0].body.preset).toBe('NORMAL');
    });
  });

  it('no longer offers "Mods only"', async () => {
    const { user } = open();
    await permissions(user);
    expect(screen.queryByRole('radio', { name: /Mods only/ })).not.toBeInTheDocument();
  });
});
