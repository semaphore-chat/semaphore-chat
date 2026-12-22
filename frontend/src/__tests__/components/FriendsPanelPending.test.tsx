import { describe, it, expect, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { useLocation, useNavigate } from 'react-router-dom';
import { renderWithProviders } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../components/Friends/FriendList', () => ({ default: () => <div data-testid="all" /> }));
vi.mock('../../components/Friends/FriendRequestList', () => ({ default: () => <div data-testid="requests" /> }));
vi.mock('../../components/Friends/AddFriendDialog', () => ({ default: () => null }));

import FriendsPanel from '../../components/Friends/FriendsPanel';

function Alert() {
  const navigate = useNavigate();
  return <button onClick={() => navigate('/friends?tab=pending')}>click the alert</button>;
}

function Where() {
  return <div data-testid="url">{useLocation().search}</div>;
}

const render = (entry: string) =>
  renderWithProviders(
    <>
      <FriendsPanel />
      <Alert />
      <Where />
    </>,
    { routerProps: { initialEntries: [entry] } },
  );

describe('FriendsPanel and a friend request alert', () => {
  it('starts on Pending when the URL asks for it', () => {
    render('/friends?tab=pending');
    expect(screen.getByTestId('requests')).toBeInTheDocument();
  });

  it('switches to Pending when already open, and again after leaving the tab', async () => {
    const { user } = render('/friends');
    expect(screen.getByTestId('all')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'click the alert' }));
    expect(screen.getByTestId('requests')).toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: /All/ }));
    await user.click(screen.getByRole('button', { name: 'click the alert' }));
    expect(screen.getByTestId('requests')).toBeInTheDocument();
  });

  it('drops ?tab when a tab is picked, keeping the rest of the URL', async () => {
    const { user } = render('/friends?tab=pending&x=1');

    await user.click(screen.getByRole('tab', { name: /All/ }));

    expect(screen.getByTestId('url')).toHaveTextContent('?x=1');
    expect(screen.getByTestId('all')).toBeInTheDocument();
  });
});
