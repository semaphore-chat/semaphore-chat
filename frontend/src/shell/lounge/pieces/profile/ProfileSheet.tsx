/**
 * The new shell's profile (#848 C4, U2), in place of the old profile dialog: a kit Sheet (centred above phone width,
 * a bottom sheet on a phone) with the person's `ProfileView` and its actions. Opened through `UserProfileContext`
 * (`LoungeProfileProvider`), so a members row, a message author, a mention, the voice tile menu and the account
 * menu's "Your profile" all open it.
 */
import type { JSX } from 'react';
import { Alert, Sheet, Stack, Text, type SheetCloseReason } from '../../../../kit';
import { useProfile } from '../../../../data/profile';
import { useProfileMembership } from '../../../../data/members';
import { useUserPresence } from '../../../../data/presence';
import { ProfileActions } from './ProfileActions';
import { ProfileSkeleton, ProfileViewConnected } from './ProfileView';
import { retryableLazy } from '../retryableLazy';
import { ClipsUnavailable } from '../replay/unavailable';

export const PROFILE_SHEET_TITLE = 'Profile';

const PublicClips = retryableLazy(() => import('../replay/PublicClips'));

interface ProfileBodyProps {
  userId: string;
  communityId: string | null;
  open: boolean;
  onLeave: () => void;
}

/** The profile with its loading, not-found and failed states. Also the `/profile/:userId` screen's body. */
export function ProfileBody({ userId, communityId, open, onLeave }: ProfileBodyProps): JSX.Element {
  const load = useProfile(userId);
  const presence = useUserPresence(userId, open && load.state === 'ready');
  const { pending: membershipPending, membership } = useProfileMembership(communityId, userId, open);
  // The skeleton stays until their member entry is answered too, so "Member since" and the roles don't push the
  // actions down after the profile shows.
  if (load.state === 'ready' && membershipPending) return <ProfileSkeleton />;
  switch (load.state) {
    case 'loading':
      return <ProfileSkeleton />;
    case 'notFound':
      return (
        <Stack gap="xs">
          <Text variant="title" as="h2">
            User not found
          </Text>
          <Text tone="secondary" as="p">
            This account may have been deleted.
          </Text>
        </Stack>
      );
    case 'error':
      return (
        <Alert severity="danger" action={{ label: 'Try again', onClick: load.retry }}>
          Couldn&apos;t load this profile.
        </Alert>
      );
    case 'ready':
      return (
        <Stack gap="lg">
          <ProfileViewConnected
            profile={load.profile}
            {...(presence === undefined ? {} : { presence })}
            {...(membership === undefined ? {} : { membership })}
            actions={<ProfileActions userId={load.profile.id} own={load.own} onLeave={onLeave} />}
          />
          {/* No placeholder: most people have no public clips, and then nothing shows. */}
          {!load.own && (
            <PublicClips
              resetKey={load.profile.id}
              pending={null}
              failed={(retry) => <ClipsUnavailable onRetry={retry} />}
              props={{ userId: load.profile.id, headingAs: 'h3' }}
            />
          )}
        </Stack>
      );
  }
}

export interface ProfileSheetProps {
  /** Whose profile; null before one was opened. Kept while the Sheet closes, so its content stays as it was. */
  userId: string | null;
  /** The community it was opened in, for their roles and "Member since"; null outside one. */
  communityId?: string | null;
  open: boolean;
  onClose(reason: SheetCloseReason): void;
}

export function ProfileSheet({ userId, communityId = null, open, onClose }: ProfileSheetProps): JSX.Element {
  return (
    <Sheet open={open && userId !== null} onClose={onClose} title={PROFILE_SHEET_TITLE}>
      {userId !== null && <ProfileBody key={userId} userId={userId} communityId={communityId} open={open} onLeave={() => onClose('button')} />}
    </Sheet>
  );
}
