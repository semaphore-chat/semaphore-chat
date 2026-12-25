/**
 * UserProfileContext
 *
  * Context for opening a person's profile.
 * Allows any component to trigger viewing a user's profile.
 *
  * The provider component (which also renders the profile Sheet) is
  * shell/lounge/pieces/profile/LoungeProfileProvider.tsx, so this module holds
  * only non-components (React Fast Refresh).
 */

import { createContext, useContext } from "react";

export interface UserProfileContextType {
  openProfile: (userId: string) => void;
  closeProfile: () => void;
}

export const UserProfileContext = createContext<UserProfileContextType | null>(null);

export const useUserProfile = () => {
  const context = useContext(UserProfileContext);
  if (!context) {
        throw new Error("useUserProfile must be used within a UserProfileContext provider");
  }
  return context;
};
