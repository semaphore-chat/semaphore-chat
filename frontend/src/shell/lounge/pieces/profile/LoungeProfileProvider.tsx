/**
 * The new shell's `UserProfileContext` (#848 C4, U2): inside the Lounge, `openProfile(id)` opens the kit profile
 * Sheet instead of the old shell's dialog (the provider in AuthGate, which still serves the old shell). Every opener
 * reads the context, so none of them changes. Opened inside a community (`/community/:communityId/...`), the Sheet
 * also shows the person's roles and "Member since" there.
 */
import { useCallback, useMemo, useState, type JSX, type ReactNode } from 'react';
import { matchPath, useLocation } from 'react-router-dom';
import { UserProfileContext, type UserProfileContextType } from '../../../../contexts/UserProfileContext';
import { ProfileSheet } from './ProfileSheet';

export function LoungeProfileProvider({ children }: { children: ReactNode }): JSX.Element {
  const [userId, setUserId] = useState<string | null>(null);
  const [communityId, setCommunityId] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  // Where a profile opens decides its community: the one the route is inside, if any.
  const here = communityOf(useLocation().pathname);
  const close = useCallback(() => setOpen(false), []);
  const value = useMemo<UserProfileContextType>(
    () => ({
      openProfile: (id: string) => {
        setUserId(id);
        setCommunityId(here);
        setOpen(true);
      },
      closeProfile: close,
    }),
    [close, here],
  );
  return (
    <UserProfileContext.Provider value={value}>
      {children}
      <ProfileSheet userId={userId} communityId={communityId} open={open} onClose={close} />
    </UserProfileContext.Provider>
  );
}

/** The community a path is inside: `/community/:communityId` and below (not `/community/create`). */
function communityOf(pathname: string): string | null {
  const id = matchPath({ path: '/community/:communityId', end: false }, pathname)?.params.communityId;
  return id === undefined || id === 'create' ? null : id;
}
