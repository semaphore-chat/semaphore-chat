/**
 * The instance admin frame (shell/lounge/screens/InstanceAdminScreen.tsx): the nav shows only the pages the user may
 * open, "Back to the app" leaves, a page without its permission says so, and the phone shows the list before a page.
 */
import { describe, expect, it, vi } from 'vitest';
import type { ReactNode } from 'react';
import { screen } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import {
  instanceAdminScreen,
  instanceAdminUsersScreen,
} from '../../../../../shell/lounge/screens/InstanceAdminScreen';
import { instanceAdminAccess } from '../../../../../data/instanceAdmin';

const { access } = vi.hoisted(() => ({ access: vi.fn() }));

vi.mock('../../../../../data/instanceAdmin', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../../../data/instanceAdmin')>();
  return { ...actual, useInstanceAdminAccess: access };
});

const render = (ui: ReactNode, path = '/admin') =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      {ui}
    </KitProvider>,
    { routerProps: { initialEntries: [path] } },
  );

function LocationProbe() {
  return <p data-testid="location">{useLocation().pathname}</p>;
}

describe('InstanceAdminScreen', () => {
  it('lists only the pages the user may open', () => {
    access.mockReturnValue({ ...instanceAdminAccess(new Set(['READ_INSTANCE_INVITE'])), ready: true });
    render(<instanceAdminScreen.Nav params={{}} />);
    expect(screen.getByRole('button', { name: 'Back to the app' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Invites' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Users' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Roles' })).toBeNull();
  });

  it('links an admin to the Debug page, and nobody else', async () => {
    access.mockReturnValue({ ...instanceAdminAccess(new Set(['READ_INSTANCE_INVITE'])), ready: true });
    const { user, unmount } = render(
      <>
        <instanceAdminScreen.Nav params={{}} />
        <LocationProbe />
      </>,
    );
    await user.click(screen.getByRole('button', { name: 'Debug' }));
    expect(screen.getByTestId('location')).toHaveTextContent('/admin/debug');
    unmount();

    access.mockReturnValue({ ...instanceAdminAccess(new Set()), ready: true });
    render(<instanceAdminScreen.Nav params={{}} />);
    expect(screen.queryByRole('button', { name: 'Debug' })).toBeNull();
  });

  it('shows the dashboard only with its permission, and says so without it', () => {
    access.mockReturnValue({ ...instanceAdminAccess(new Set(['READ_INSTANCE_INVITE'])), ready: true });
    render(<instanceAdminScreen.Content params={{}} />);
    expect(screen.getByText("You don't have access")).toBeInTheDocument();
  });

  it('the list path shows the list on a phone; a page shows the page', () => {
    expect(instanceAdminScreen.phonePane).toBe('nav');
    expect(instanceAdminUsersScreen.phonePane).toBe('content');
    expect(instanceAdminScreen.phoneBackTo({})).toBe('/admin');
    expect(instanceAdminUsersScreen.phoneBackTo({})).toBe('/admin');
  });
});
