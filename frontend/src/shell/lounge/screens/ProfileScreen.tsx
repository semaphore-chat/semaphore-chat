/**
 * A person's profile by address (`/profile/:userId`, #848 C5): old links keep working. The profile itself is the
 * profile Sheet's view and actions, in the kit's one column, with a way back. Your own id is Settings > Profile.
 */
import { useEffect, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Button, Icon, SingleColumn, Stack } from '../../../kit';
import { useProfile } from '../../../data/profile';
import { useCurrentUser } from '../../../hooks/useCurrentUser';
import { INBOX_PATH } from '../../loungeRoutes';
import { noteReplacing, previousPathname } from '../../routeMemory';
import { ProfileBody } from '../pieces/profile/ProfileSheet';
import { ProfileSkeleton } from '../pieces/profile/ProfileView';
import type { BareScreen, LoungeParams, LoungeScreenProps } from '../screen';
import { userSettingsPath } from './settings/sections';

const TITLE = 'Profile';

const nothing = () => undefined;

export function ProfileScreenBody({ params }: LoungeScreenProps): JSX.Element {
  const userId = params.userId ?? '';
  const navigate = useNavigate();
  const { user, isLoading } = useCurrentUser();
  const own = user?.id === userId;

  useEffect(() => {
    if (!own) return;
    noteReplacing();
    void navigate(userSettingsPath('profile'), { replace: true });
  }, [own, navigate]);

  const back = () => {
    // A screen of this app came before (the route memory): back to it. A link opened on its own goes to the inbox.
    if (previousPathname() !== null) void navigate(-1);
    else void navigate(INBOX_PATH, { replace: true });
  };

  return (
    <SingleColumn title={TITLE} width="wide">
      <Stack gap="lg">
        {/* Until you are known, this may be your own link: no profile (or its buttons) flashes before the redirect. */}
        {own || isLoading ? (
          <ProfileSkeleton />
        ) : (
          <ProfileBody key={userId} userId={userId} communityId={null} open onLeave={nothing} />
        )}
        <Stack direction="row" gap="sm">
          <Button variant="ghost" startIcon={<Icon name="ArrowLeft" size="sm" />} onClick={back}>
            Back
          </Button>
        </Stack>
      </Stack>
    </SingleColumn>
  );
}

/** Their name once it is known; nothing while it loads, or for your own id (it is replaced at once). */
function useProfileTitle(params: LoungeParams): string | null {
  const load = useProfile(params.userId ?? null);
  if (load.state === 'ready') return load.own ? null : load.profile.name;
  return load.state === 'loading' ? null : TITLE;
}

const profileScreen: BareScreen = {
  template: 'bare',
  Body: ProfileScreenBody,
  useTitle: useProfileTitle,
};

export default profileScreen;
