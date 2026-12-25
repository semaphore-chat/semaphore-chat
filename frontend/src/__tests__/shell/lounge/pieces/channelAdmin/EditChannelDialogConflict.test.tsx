/**
 * The Lounge's channel editor when two admins edit a channel's permissions, with the real preset data and
 * `presetChanged` (EditChannelDialog.test.tsx fakes both).
 */
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import type { QueryClient } from '@tanstack/react-query';
import { server } from '../../../../msw/server';
import { renderWithProviders } from '../../../../test-utils';
import { createChannel } from '../../../../test-utils/factories';
import { KitProvider } from '../../../../../kit';
import { useChannelDialogs } from '../../../../../shell/lounge/pieces/channelAdmin/useChannelDialogs';
import { invalidateChannelPermissionQueries } from '../../../../../socket-hub/handlers/communityHandlers';
import type { ChannelMembershipResponseDto } from '../../../../../api-client/types.gen';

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
const channel = createChannel({ id: 'ch-1', name: 'news', communityId: 'c-1', isPrivate: false });
const POSTING = ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'];
const role = (id: string, name: string, position: number) => ({ id, name, position, actions: POSTING, createdAt: '2025-01-01T00:00:00Z', isDefault: false });
const ROLES = [role('r-x', 'Xray', 50), role('r-y', 'Yankee', 60)];
const readOnly = (...ids: string[]) => ({
  preset: 'READ_ONLY',
  overwrites: [
    { targetType: 'EVERYONE', roleId: null, allow: [], deny: POSTING },
    ...ids.map((roleId) => ({ targetType: 'ROLE', roleId, allow: POSTING, deny: [] })),
  ],
});
const NORMAL = { preset: 'NORMAL', overwrites: [] };
const everyone = (...deny: string[]) => ({ targetType: 'EVERYONE', roleId: null, allow: [] as string[], deny });
const roleRow = (roleId: string, allow: string[], deny: string[] = []) => ({ targetType: 'ROLE', roleId, allow, deny });

/** A stored set another admin can move (`db.stored`); a PUT with an old revision is a 409. */
function serve(first: object) {
  const db = { stored: { ...first, revision: 'r1' } as Record<string, unknown>, roles: ROLES, puts: [] as Record<string, unknown>[] };
  server.use(
    http.get(`${BASE}/api/channel-membership/channel/:id`, () => HttpResponse.json<ChannelMembershipResponseDto[]>([])),
    http.get(`${BASE}/api/users/profile`, () => HttpResponse.json({ id: 'current-user-1', username: 'me', role: 'OWNER' })),
    http.get(`${BASE}/api/roles/community/:c`, () => HttpResponse.json({ communityId: 'c-1', roles: db.roles })),
    http.get(`${BASE}/api/roles/my/community/:c`, () =>
      HttpResponse.json({ resourceType: 'COMMUNITY', userId: 'current-user-1', resourceId: 'c-1', roles: [] })),
    http.get(`${BASE}/api/channels/:id/overwrites`, () => HttpResponse.json({ channelId: 'ch-1', ...db.stored })),
    http.put(`${BASE}/api/channels/:id/overwrites`, async ({ request }) => {
      const body = (await request.json()) as Record<string, unknown>;
      db.puts.push(body);
      if (body.expectedRevision !== db.stored.revision) return HttpResponse.json({ statusCode: 409, message: 'changed' }, { status: 409 });
      return HttpResponse.json({ channelId: 'ch-1', ...db.stored });
    }),
  );
  return db;
}

function Harness() {
  const dialogs = useChannelDialogs('c-1', { webhooks: false });
  const [label] = useState('open');
  return (
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <button onClick={() => dialogs.openEdit(channel)}>{label}</button>
      {dialogs.dialogs}
    </KitProvider>
  );
}

async function openPermissions(user: ReturnType<typeof renderWithProviders>['user']) {
  await user.click(screen.getByText('open', { selector: 'button' }));
  await user.click(await screen.findByRole('tab', { name: 'Permissions' }));
  await screen.findByRole('radio', { name: /Normal/ });
}

async function reload(queryClient: QueryClient) {
  await act(async () => invalidateChannelPermissionQueries(queryClient));
  await waitFor(() => expect(queryClient.isFetching()).toBe(0));
}

/** This user is a moderator, with an admin role above them. */
function asModerator(db: ReturnType<typeof serve>) {
  const mods = { ...role('r-mods', 'Mods', 40), actions: [...POSTING, 'READ_CHANNEL', 'MANAGE_CHANNEL_PERMISSIONS'] };
  db.roles = [role('r-admin', 'Admin', 10), mods, ...ROLES];
  server.use(
    http.get(`${BASE}/api/users/profile`, () => HttpResponse.json({ id: 'current-user-1', username: 'me', role: 'USER' })),
    http.get(`${BASE}/api/roles/my/community/:c`, () =>
      HttpResponse.json({ resourceType: 'COMMUNITY', userId: 'current-user-1', resourceId: 'c-1', roles: [mods] })),
  );
}

/** Deny @everyone "Send messages" in the advanced editor. */
async function denyEveryoneSend(user: ReturnType<typeof renderWithProviders>['user']) {
  await user.click(screen.getByRole('button', { name: /Advanced permissions/ }));
  await user.click(within(screen.getByRole('radiogroup', { name: 'Send messages' })).getByRole('radio', { name: 'Deny' }));
}

const save = () => screen.getByRole('button', { name: 'Save changes' });
const allowed = (body: Record<string, unknown>) => (body.overwrites as { roleId: string | null }[]).map((o) => o.roleId);

describe('EditChannelDialog permissions, two admins', () => {
  it('an untouched draft follows the reload of an old cached set', async () => {
    const db = serve(NORMAL);
    const { user, queryClient } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    db.stored = { ...readOnly('r-x'), revision: 'r2' };
    await reload(queryClient);
    await openPermissions(user);
    await waitFor(() => expect(screen.getByRole('radio', { name: /Read-only/ })).toBeChecked());
    await user.click(screen.getByRole('radio', { name: /Announcement/ }));
    await user.click(save());
    await waitFor(() => expect(db.puts).toHaveLength(1));
    expect(db.puts[0].expectedRevision).toBe('r2');
  });

  it('a touched draft sends the revision it was filled from, not the one a reload brought', async () => {
    const db = serve(NORMAL);
    const { user, queryClient } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('radio', { name: /Announcement/ }));
    db.stored = { ...readOnly('r-x'), revision: 'r2' };
    await reload(queryClient);
    expect(screen.getByRole('radio', { name: /Announcement/ })).toBeChecked();
    await user.click(save());
    await waitFor(() => expect(db.puts).toHaveLength(1));
    expect(db.puts[0].expectedRevision).toBe('r1');
  });

  it('after a 409 says what is saved now, and saving again keeps both changes', async () => {
    const db = serve(readOnly('r-y'));
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(await screen.findByRole('checkbox', { name: 'Xray' }));
    db.stored = { ...readOnly(), revision: 'r2' };
    await user.click(save());
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Your changes are now on top of theirs: check them, then save again.');
    expect(alert).toHaveTextContent("Now saved:Read-only@everyone: can't send messages");
    // They took Yankee off, which this user did not touch
    expect(screen.getByRole('checkbox', { name: 'Yankee' })).not.toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Xray' })).toBeChecked();
    await user.click(save());
    await waitFor(() => expect(db.puts).toHaveLength(2));
    expect(db.puts[1]).toEqual({ preset: 'READ_ONLY', overwrites: readOnly('r-x').overwrites, includesView: true, expectedRevision: 'r2' });
    expect(allowed(db.puts[1])).toEqual([null, 'r-x']);
  });

  it('turns Save off when they already saved what this user changed', async () => {
    const db = serve(NORMAL);
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('radio', { name: /Announcement/ }));
    db.stored = { preset: 'ANNOUNCEMENT', overwrites: [{ targetType: 'EVERYONE', roleId: null, allow: [], deny: ['CREATE_MESSAGE', 'ATTACH_FILES'] }], revision: 'r2' };
    await user.click(save());
    expect(await screen.findByRole('alert')).toHaveTextContent(
      "Someone else changed this channel's permissions, and nothing of yours is left to save.",
    );
    expect(screen.getByRole('alert')).not.toHaveTextContent('Your changes are now on top of theirs');
    expect(screen.getByRole('radio', { name: /Announcement/ })).toBeChecked();
    expect(save()).toBeDisabled();
  });

  it('keeps the privacy they saved when this user did not touch the switch', async () => {
    const db = serve({ ...NORMAL, isPrivate: false, overridableActions: ['READ_CHANNEL', ...POSTING] });
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('radio', { name: /Announcement/ }));
    db.stored = { ...db.stored, isPrivate: true, revision: 'r2' };
    await user.click(save());
    await screen.findByRole('alert');
    expect(screen.getByRole('switch', { name: /Private channel/ })).toBeChecked();
    await user.click(save());
    await waitFor(() => expect(db.puts).toHaveLength(2));
    expect(db.puts[1]).toMatchObject({ expectedIsPrivate: true, expectedRevision: 'r2' });
    expect(db.puts[1]).not.toHaveProperty('isPrivate');
  });

  it('keeps Save off for a stored role it does not know, until the roles load again', async () => {
    const db = serve(NORMAL);
    const { user, queryClient } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('radio', { name: /Announcement/ }));
    db.stored = { preset: 'CUSTOM', overwrites: [{ targetType: 'ROLE', roleId: 'r-z', allow: [], deny: ['CREATE_REACTION'] }], revision: 'r2' };
    let asked = 0;
    server.use(http.get(`${BASE}/api/roles/community/:c`, () => {
      asked += 1;
      return HttpResponse.json({ communityId: 'c-1', roles: db.roles });
    }));
    await user.click(save());
    await screen.findByText(/Someone else changed this channel's permissions/);
    // Asked again by the conflict, and once more for the role that is still missing
    await waitFor(() => expect(asked).toBeGreaterThanOrEqual(2));
    expect(save()).toBeDisabled();
    // The list catches up (a `rolesUpdated` event invalidates it)
    db.roles = [...ROLES, role('r-z', 'Zulu', 70)];
    await act(async () => queryClient.invalidateQueries());
    await waitFor(() => expect(save()).toBeEnabled());
    await user.click(save());
    await waitFor(() => expect(db.puts).toHaveLength(2));
    expect(allowed(db.puts[1])).toEqual(['r-z', null]);
  });

  it('"Use theirs" fills the form from the stored set and clears the message', async () => {
    const db = serve(NORMAL);
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('radio', { name: /Announcement/ }));
    db.stored = { ...readOnly('r-x'), revision: 'r2' };
    await user.click(save());
    await user.click(within(await screen.findByRole('alert')).getByRole('button', { name: 'Use theirs' }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByRole('radio', { name: /Read-only/ })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Xray' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Yankee' })).not.toBeChecked();
    expect(save()).toBeDisabled();
  });

  it("shows the server's words for a channel that changed during the save, not a taken name", async () => {
    serve(NORMAL);
    server.use(
      http.patch(`${BASE}/api/channels/:id`, () =>
        HttpResponse.json({ statusCode: 409, message: 'The channel just changed. Try again.' }, { status: 409 })),
    );
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('tab', { name: 'General' }));
    await user.type(await screen.findByRole('textbox', { name: /Channel name/ }), '-2');
    await user.click(save());
    expect(await screen.findByText('The channel just changed. Try again.')).toBeInTheDocument();
    expect(screen.queryByText(/already exists/)).not.toBeInTheDocument();
  });

  it('keeps both changes through two refused saves in a row', async () => {
    const db = serve(NORMAL);
    asModerator(db);
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await denyEveryoneSend(user);
    db.stored = { preset: 'CUSTOM', overwrites: [roleRow('r-x', [], ['CREATE_REACTION'])], revision: 'r2' };
    await user.click(save());
    await screen.findByRole('alert');
    db.stored = { preset: 'CUSTOM', overwrites: [roleRow('r-x', [], ['CREATE_REACTION']), roleRow('r-y', [], ['ATTACH_FILES'])], revision: 'r3' };
    await user.click(save());
    await waitFor(() => expect(db.puts).toHaveLength(2));
    await screen.findByRole('alert');
    await user.click(save());
    await waitFor(() => expect(db.puts).toHaveLength(3));
    expect(db.puts[2]).toMatchObject({ expectedRevision: 'r3' });
    expect(db.puts[2].overwrites).toEqual(
      expect.arrayContaining([
        everyone('CREATE_MESSAGE'),
        roleRow('r-x', [], ['CREATE_REACTION']),
        roleRow('r-y', [], ['ATTACH_FILES']),
        roleRow('r-admin', ['CREATE_MESSAGE']),
        roleRow('r-mods', ['CREATE_MESSAGE']),
      ]),
    );
    expect(db.puts[2].overwrites).toHaveLength(5);
  });

  it('after a merge, says who sees the channel and warns before a save that would hide it from this user', async () => {
    const db = serve({ ...NORMAL, isPrivate: false, overridableActions: ['READ_CHANNEL', ...POSTING] });
    asModerator(db);
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('switch', { name: /Private channel/ }));
    await user.click(screen.getByRole('checkbox', { name: 'Mods' }));
    db.stored = { ...db.stored, preset: 'CUSTOM', overwrites: [roleRow('r-x', ['READ_CHANNEL'])], revision: 'r2' };
    await user.click(save());
    expect(await screen.findByText(/Your changes are now on top of theirs/)).toBeInTheDocument();
    expect(screen.getByText(/people with Mods and Xray can see this channel/)).toBeInTheDocument();
    await user.click(save());
    await waitFor(() => expect(db.puts).toHaveLength(2));
    expect(db.puts[1]).toMatchObject({ includesView: true, isPrivate: true, expectedRevision: 'r2' });
    expect(db.puts[1].overwrites).toEqual([roleRow('r-x', ['READ_CHANNEL']), roleRow('r-mods', ['READ_CHANNEL'])]);
  });

  it('after a merge, keeps Save off when the draft would hide the channel from this user', async () => {
    const stored = [roleRow('r-mods', ['READ_CHANNEL'])];
    const db = serve({ preset: 'CUSTOM', overwrites: stored, isPrivate: true, overridableActions: ['READ_CHANNEL', ...POSTING] });
    asModerator(db);
    server.use(http.get(`${BASE}/api/channel-membership/channel/:id`, () => HttpResponse.json([])));
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('checkbox', { name: 'Xray' }));
    // Meanwhile the owner takes this user's role off; the merge keeps that
    db.stored = { ...db.stored, overwrites: [], revision: 'r2' };
    expect(screen.queryByText(/You wouldn't be able to see this channel/)).not.toBeInTheDocument();
    await user.click(save());
    expect(await screen.findByText(/You wouldn't be able to see this channel/)).toBeInTheDocument();
    expect(save()).toBeDisabled();
  });

  it('"Use theirs" puts the Private switch back', async () => {
    const db = serve({ ...NORMAL, isPrivate: false, overridableActions: ['READ_CHANNEL', ...POSTING] });
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('switch', { name: /Private channel/ }));
    db.stored = { ...db.stored, revision: 'r2' };
    await user.click(save());
    await user.click(await screen.findByRole('button', { name: 'Use theirs' }));
    expect(screen.getByRole('switch', { name: /Private channel/ })).not.toBeChecked();
    expect(save()).toBeDisabled();
  });

  it('keeps Save off for an unknown stored role when loading the roles again fails', async () => {
    const db = serve(NORMAL);
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('radio', { name: /Announcement/ }));
    db.stored = { preset: 'CUSTOM', overwrites: [roleRow('r-z', [], ['CREATE_REACTION'])], revision: 'r2' };
    let asked = 0;
    server.use(http.get(`${BASE}/api/roles/community/:c`, () => {
      asked += 1;
      // The conflict's own reload works; the one for the missing role does not
      return asked === 1 ? HttpResponse.json({ communityId: 'c-1', roles: db.roles }) : HttpResponse.json({}, { status: 503 });
    }));
    await user.click(save());
    expect(await screen.findByText("Couldn't load this channel's permissions.")).toBeInTheDocument();
    expect(asked).toBeGreaterThanOrEqual(2);
    expect(save()).toBeDisabled();
    expect(db.puts).toHaveLength(1);
  });

  it('says why Save is off for a role it does not know, and "Try again" loads the roles', async () => {
    const db = serve({ preset: 'CUSTOM', overwrites: [roleRow('r-z', [], ['CREATE_REACTION'])] });
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    expect(screen.queryByText('A new role is still loading.')).not.toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: /Announcement/ }));
    expect(screen.getByText('A new role is still loading.')).toBeInTheDocument();
    expect(save()).toBeDisabled();
    db.roles = [...ROLES, role('r-z', 'Zulu', 70)];
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(save()).toBeEnabled());
    expect(screen.queryByText('A new role is still loading.')).not.toBeInTheDocument();
  });

  it('a plain rename saves while a stored role is unknown', async () => {
    const db = serve({ preset: 'CUSTOM', overwrites: [roleRow('r-z', [], ['CREATE_REACTION'])] });
    const patched: unknown[] = [];
    server.use(
      http.patch(`${BASE}/api/channels/:id`, async ({ request }) => {
        patched.push(await request.json());
        return HttpResponse.json(channel);
      }),
    );
    const { user } = renderWithProviders(<Harness />);
    await openPermissions(user);
    await user.click(screen.getByRole('tab', { name: 'General' }));
    await user.type(screen.getByRole('textbox', { name: /Channel name/ }), '-2');
    expect(screen.queryByText('A new role is still loading.')).not.toBeInTheDocument();
    await user.click(save());
    await waitFor(() => expect(patched).toEqual([{ name: 'news-2' }]));
    expect(db.puts).toHaveLength(0);
  });
});
