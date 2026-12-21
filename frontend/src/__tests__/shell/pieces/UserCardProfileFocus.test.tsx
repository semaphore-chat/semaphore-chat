/**
 * Opening "Your profile" from the account menu closes that menu and opens the profile Sheet in the same moment. The
 * Sheet must still give focus back to the account menu's button when it closes, though the menu it was opened from
 * has gone.
 */
import { useContext, type JSX } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { LoungeProfileProvider } from '../../../shell/lounge/pieces/profile/LoungeProfileProvider';
import { UserCard } from '../../../shell/lounge/pieces/community/UserCard';

vi.mock('../../../data/profile', () => ({
  useProfile: () => ({
    state: 'ready',
    own: false,
    profile: {
      id: 'u-aiko',
      username: 'aiko',
      name: 'Aiko',
      displayName: 'Aiko',
      avatarFileId: null,
      bannerFileId: null,
      bio: null,
      status: null,
    },
  }),
  useFriendship: () => ({ state: 'unavailable', busy: false, act: vi.fn() }),
  useStartConversation: () => ({ start: vi.fn(), starting: false }),
}));
vi.mock('../../../data/presence', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useUserPresence: () => undefined,
}));

vi.mock('../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));

function Account(): JSX.Element {
  const openProfile = useContext(UserProfileContext)?.openProfile;
  return (
    <UserCard
      name="Alex K"
      online
      line={null}
      call={null}
      onSettings={vi.fn()}
      onProfile={() => openProfile?.('u-aiko')}
      onSignOut={vi.fn()}
    />
  );
}

function renderAccount() {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <LoungeProfileProvider>
        <Account />
      </LoungeProfileProvider>
    </KitProvider>,
  );
}

describe('a profile opened from the account menu', () => {
  it('gives focus back to the account menu button when it closes', async () => {
    const { user } = renderAccount();
    const button = screen.getByRole('button', { name: 'Account menu' });
    await user.click(button);
    await user.click(await screen.findByRole('menuitem', { name: 'Your profile' }));
    const sheet = await screen.findByRole('dialog', { name: 'Profile' });
    expect(await within(sheet).findByRole('heading', { name: 'Aiko' })).toBeInTheDocument();

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(button).toHaveFocus());
  });
});
