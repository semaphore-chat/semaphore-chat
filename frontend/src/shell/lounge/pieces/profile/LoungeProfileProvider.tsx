/**
 * The new shell's `UserProfileContext` (#848 C4, U2): inside the Lounge, `openProfile(id)` opens the kit profile
 * Sheet instead of the old shell's dialog (the provider in AuthGate, which still serves the old shell). Every opener
 * reads the context, so none of them changes.
 */
import { useCallback, useMemo, useState, type JSX, type ReactNode } from 'react';
import { UserProfileContext, type UserProfileContextType } from '../../../../contexts/UserProfileContext';
import { ProfileSheet } from './ProfileSheet';

export function LoungeProfileProvider({ children }: { children: ReactNode }): JSX.Element {
  const [userId, setUserId] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  const value = useMemo<UserProfileContextType>(
    () => ({
      openProfile: (id: string) => {
        setUserId(id);
        setOpen(true);
      },
      closeProfile: close,
    }),
    [close],
  );
  return (
    <UserProfileContext.Provider value={value}>
      {children}
      <ProfileSheet userId={userId} open={open} onClose={close} />
    </UserProfileContext.Provider>
  );
}
