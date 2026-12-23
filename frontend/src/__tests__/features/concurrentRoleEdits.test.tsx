/**
 * Two admins editing at once, in the classic UI and the instance roles hook: a role save sends the actions the editor
 * opened with and the name only when it changed, and says when someone else's changes were kept.
 */
import { describe, expect, it, vi } from 'vitest';
import { act, renderHook, screen, waitFor, within } from '@testing-library/react';
import type { QueryClient } from '@tanstack/react-query';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper, renderWithProviders } from '../test-utils';
import RoleManagement from '../../components/Community/RoleManagement';
import AdminRolesPage from '../../pages/admin/AdminRolesPage';
import { useInstanceRoleEditor } from '../../data/adminRoles';
import { KitProvider } from '../../kit';
import { RolesSection } from '../../shell/lounge/screens/instanceAdmin/RolesSection';
import { keptOtherChanges, roleUpdateBody } from '../../utils/concurrentEdits';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../features/roles/useUserPermissions', () => ({
  useUserPermissions: () => ({ hasPermissions: true, isLoading: false }),
}));

const BASE = 'http://localhost:3000';
const MERGED = "Saved. Changes made in the meantime were kept.";
const role = (name: string, actions: string[]) => ({
  id: 'r-1',
  name,
  position: 1,
  isDefault: false,
  createdAt: '2026-01-01T00:00:00.000Z',
  actions,
});

/** Serves one role; a PUT records its body and answers with the sent actions plus `kept`. */
function serve(path: 'community' | 'instance', kept: string[] = []) {
  const bodies: unknown[] = [];
  const stored = role('Helper', ['BAN_USER']);
  const put = async ({ request }: { request: Request }) => {
    const body = (await request.json()) as { actions: string[] };
    bodies.push(body);
    return HttpResponse.json({ ...stored, actions: [...body.actions, ...kept] });
  };
  if (path === 'community') {
    server.use(
      http.get(`${BASE}/api/roles/community/c-1`, () => HttpResponse.json({ communityId: 'c-1', roles: [stored] })),
      http.put(`${BASE}/api/roles/community/c-1/r-1`, put),
    );
  } else {
    server.use(
      http.get(`${BASE}/api/roles/instance/all`, () => HttpResponse.json([stored])),
      http.get(`${BASE}/api/roles/instance/r-1/users`, () => HttpResponse.json([])),
      http.put(`${BASE}/api/roles/instance/r-1`, put),
    );
  }
  return bodies;
}

describe('role edit helpers', () => {
  it('sends the name only when it changed', () => {
    const opened = { name: 'Helper', actions: ['A'] };
    expect(roleUpdateBody(opened, { name: ' Helper ', actions: ['B'] })).toEqual({ actions: ['B'], baseActions: ['A'] });
    expect(roleUpdateBody(opened, { name: 'Host', actions: ['A'] })).toEqual({ name: 'Host', actions: ['A'], baseActions: ['A'] });
  });

  it('sends colour and grouping only when changed, each with what it started from', () => {
    const opened = { name: 'Helper', actions: ['A'], colour: '#111111', hoist: false };
    const same = { actions: ['A'], baseActions: ['A'] };
    expect(roleUpdateBody(opened, { name: 'Helper', actions: ['A'], colour: '#111111', hoist: false })).toEqual(same);
    expect(roleUpdateBody(opened, { name: 'Helper', actions: ['A'], colour: null, hoist: false })).toEqual({ ...same, colour: null, baseColour: '#111111' });
    expect(roleUpdateBody(opened, { name: 'Helper', actions: ['A'], hoist: true })).toEqual({ ...same, hoist: true, baseHoist: false });
    expect(roleUpdateBody(opened, { name: 'Helper', actions: ['A'] })).toEqual(same);
  });

  it('ignores order when telling whether something else was kept', () => {
    expect(keptOtherChanges(['A', 'B'], ['B', 'A'])).toBe(false);
    expect(keptOtherChanges(['A'], ['A', 'B'])).toBe(true);
    expect(keptOtherChanges(['A', 'B'], ['A'])).toBe(true);
  });
});

describe('classic community roles', () => {
  it.each([
    ['no other change', [] as string[], false],
    ['a merged change', ['KICK_USER'], true],
  ])('sends the base and no unchanged name (%s)', async (_, kept, notice) => {
    const bodies = serve('community', kept);
    const { user } = renderWithProviders(<RoleManagement communityId="c-1" />);
    await user.click((await screen.findByTestId('EditIcon')).closest('button')!);
    await user.click(screen.getByRole('button', { name: 'Update Role' }));
    await waitFor(() => expect(bodies).toEqual([{ actions: ['BAN_USER'], baseActions: ['BAN_USER'] }]));
    await screen.findByText('Helper');
    expect(screen.queryByText(MERGED) !== null).toBe(notice);
  });
});

describe('classic instance roles', () => {
  it('sends the base and no unchanged name, and says a change was kept', async () => {
    const bodies = serve('instance', ['DELETE_USER']);
    const { user } = renderWithProviders(<AdminRolesPage />);
    await user.click((await screen.findByTestId('EditIcon')).closest('button')!);
    await user.click(screen.getByRole('button', { name: 'Save Changes' }));
    expect(await screen.findByText(MERGED)).toBeInTheDocument();
    expect(bodies).toEqual([{ actions: ['BAN_USER'], baseActions: ['BAN_USER'] }]);
  });
});

describe('useInstanceRoleEditor', () => {
  it('sends the base, a changed name, and reports a merge', async () => {
    const bodies = serve('instance', ['DELETE_USER']);
    const { result } = renderHook(() => useInstanceRoleEditor(), { wrapper: createTestWrapper({ queryClient: createTestQueryClient() }) });
    let merged = false;
    await act(async () => {
      merged = await result.current.update(role('Helper', ['BAN_USER']) as never, 'Host', ['BAN_USER', 'READ_USER']);
    });
    expect(merged).toBe(true);
    expect(bodies).toEqual([{ name: 'Host', actions: ['BAN_USER', 'READ_USER'], baseActions: ['BAN_USER'] }]);
  });
});

/** One role another admin can change after the editor opened; PUT and POST record, or refuse with `refusal`. */
function serveLive(path: 'community' | 'instance', refusal?: string) {
  const db = { role: role('Helper', ['BAN_USER']), gets: 0, bodies: [] as unknown[] };
  const list = () => {
    db.gets += 1;
    return HttpResponse.json(path === 'community' ? { communityId: 'c-1', roles: [db.role] } : [db.role]);
  };
  const write = async ({ request }: { request: Request }) => {
    const body = (await request.json()) as { actions: string[] };
    db.bodies.push(body);
    return refusal
      ? HttpResponse.json({ statusCode: 409, message: refusal }, { status: 409 })
      : HttpResponse.json({ ...db.role, actions: body.actions });
  };
  const url = path === 'community' ? `${BASE}/api/roles/community/c-1` : `${BASE}/api/roles/instance`;
  server.use(
    http.get(path === 'community' ? url : `${url}/all`, list),
    http.get(`${url}/r-1/users`, () => HttpResponse.json([])),
    http.put(`${url}/r-1`, write),
    http.post(url, write),
  );
  return db;
}

/** Another admin changes the role, and this page reloads it. */
async function changeElsewhere(db: ReturnType<typeof serveLive>, queryClient: QueryClient) {
  db.role = role('Helper', ['BAN_USER', 'KICK_USER']);
  const gets = db.gets;
  await act(() => queryClient.invalidateQueries());
  await waitFor(() => expect(db.gets).toBeGreaterThan(gets));
  await waitFor(() => expect(queryClient.isFetching()).toBe(0));
}

const ORIGINAL = [{ name: 'Host', actions: ['BAN_USER'], baseActions: ['BAN_USER'] }];

describe('the base is the role as the editor opened it, not as it was reloaded', () => {
  async function rename(user: ReturnType<typeof renderWithProviders>['user'], field: HTMLElement) {
    await user.clear(field);
    await user.type(field, 'Host');
  }

  it('classic community editor', async () => {
    const db = serveLive('community');
    const { user, queryClient } = renderWithProviders(<RoleManagement communityId="c-1" />);
    await user.click((await screen.findByTestId('EditIcon')).closest('button')!);
    await rename(user, screen.getByRole('textbox', { name: /Role Name/i }));
    await changeElsewhere(db, queryClient);
    await user.click(screen.getByRole('button', { name: 'Update Role' }));
    await waitFor(() => expect(db.bodies).toEqual(ORIGINAL));
  });

  it('classic instance editor', async () => {
    const db = serveLive('instance');
    const { user, queryClient } = renderWithProviders(<AdminRolesPage />);
    await user.click((await screen.findByTestId('EditIcon')).closest('button')!);
    await rename(user, screen.getByRole('textbox', { name: /Role Name/i }));
    await changeElsewhere(db, queryClient);
    await user.click(screen.getByRole('button', { name: 'Save Changes' }));
    await waitFor(() => expect(db.bodies).toEqual(ORIGINAL));
  });

  it('new instance editor', async () => {
    const db = serveLive('instance');
    const rights = { read: true, write: true, readUsers: true, assign: true, actorId: 'u-admin' };
    const { user, queryClient } = renderWithProviders(
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <RolesSection rights={rights} onBack={() => {}} />
      </KitProvider>,
    );
    await user.click(await screen.findByRole('button', { name: 'Edit Helper' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit Helper' });
    await rename(user, within(dialog).getByLabelText('Role name'));
    await changeElsewhere(db, queryClient);
    await user.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(db.bodies).toEqual(ORIGINAL));
  });
});

describe("a refused save shows the server's reason", () => {
  const REASON = 'The role changed, reload and try again';

  it.each(['create', 'update'])('classic community editor, %s', async (verb) => {
    serveLive('community', REASON);
    const { user } = renderWithProviders(<RoleManagement communityId="c-1" />);
    const edit = (await screen.findByTestId('EditIcon')).closest('button')!;
    if (verb === 'update') {
      await user.click(edit);
      await user.click(screen.getByRole('button', { name: 'Update Role' }));
    } else {
      await user.click(screen.getByRole('button', { name: 'Create Role' }));
      await user.type(screen.getByRole('textbox', { name: /Role Name/i }), 'Host');
      await user.click(screen.getAllByRole('checkbox')[0]);
      await user.click(screen.getByRole('button', { name: 'Create Role' }));
    }
    expect(await screen.findByText(`Failed to ${verb} role: ${REASON}`)).toBeInTheDocument();
  });

  it.each(['create', 'update'])('classic instance editor, %s', async (verb) => {
    serveLive('instance', REASON);
    const { user } = renderWithProviders(<AdminRolesPage />);
    const edit = (await screen.findByTestId('EditIcon')).closest('button')!;
    if (verb === 'update') {
      await user.click(edit);
      await user.click(screen.getByRole('button', { name: 'Save Changes' }));
    } else {
      await user.click(screen.getByRole('button', { name: 'Create Role' }));
      const dialog = await screen.findByRole('dialog');
      await user.type(within(dialog).getByRole('textbox', { name: /Role Name/i }), 'Host');
      await user.click(within(dialog).getAllByRole('checkbox')[0]);
      await user.click(within(dialog).getByRole('button', { name: 'Create Role' }));
    }
    expect(await screen.findByText(`Failed to ${verb} role: ${REASON}`)).toBeInTheDocument();
  });
});

