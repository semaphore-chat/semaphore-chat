/**
 * Two admins editing at once, in the classic UI and the instance roles hook: a role save sends the actions the editor
 * opened with and the name only when it changed, and says when someone else's changes were kept.
 */
import { describe, expect, it, vi } from 'vitest';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper, renderWithProviders } from '../test-utils';
import RoleManagement from '../../components/Community/RoleManagement';
import AdminRolesPage from '../../pages/admin/AdminRolesPage';
import { useInstanceRoleEditor } from '../../data/adminRoles';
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
const MERGED = "Saved. Another admin's changes were kept.";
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
