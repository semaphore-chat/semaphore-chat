import type { User } from "../../types/auth.type";
import { queryClient } from "../../queryClient";
import { userControllerGetUserByIdOptions } from "../../api-client/@tanstack/react-query.gen";

/**
 * A user's public profile, through the query cache: a profile update
 * (handleUserProfileUpdated) invalidates it, and ending the session clears it.
 */
export async function getUserInfo(userId: string): Promise<User | null> {
  try {
    const user = await queryClient.fetchQuery(
      userControllerGetUserByIdOptions({ path: { id: userId } }),
    );
    return user as unknown as User;
  } catch {
    return null;
  }
}
