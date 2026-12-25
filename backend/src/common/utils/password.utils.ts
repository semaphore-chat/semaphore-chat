/**
 * How a password is stored and replaced: shared by UserService and the server
 * command (scripts/semaphore-admin.ts), which runs without the application.
 */
import { Prisma, User } from '@prisma/client';
import * as bcrypt from 'bcrypt';
import { lockUserForSessionRevocation } from '@/auth/session-lock.util';

/** A password hashed for storing (hashPassword). */
export type HashedPassword = string & { readonly __hashedPassword: true };

/** bcrypt is slow: call it before a transaction takes locks. */
export async function hashPassword(password: string): Promise<HashedPassword> {
  return (await bcrypt.hash(password, 10)) as HashedPassword;
}

/**
 * Store a new password and delete what keeps the old sessions alive: refresh
 * tokens and push subscriptions. The caller then revokes the access tokens.
 */
export async function replacePassword(
  tx: Prisma.TransactionClient,
  userId: string,
  hashedPassword: HashedPassword,
): Promise<User> {
  // Serialized with refreshes (see session-lock.util): the delete below
  // also removes the token a racing refresh rotated in
  await lockUserForSessionRevocation(tx, userId);
  const user = await tx.user.update({
    where: { id: userId },
    data: { hashedPassword },
  });
  await deleteSessions(tx, userId);

  return user;
}

/**
 * Delete the account's links to the provider and what keeps its sessions
 * alive. The caller then revokes the access tokens. A password reset keeps the
 * links (without passwords they may be the only way in), so this is separate.
 */
export async function removeProviderLinks(
  tx: Prisma.TransactionClient,
  userId: string,
): Promise<void> {
  await lockUserForSessionRevocation(tx, userId);
  // Sessions first: the lock order is User, RefreshToken, UserIdentity
  await deleteSessions(tx, userId);
  await tx.userIdentity.deleteMany({ where: { userId } });
}

async function deleteSessions(
  tx: Prisma.TransactionClient,
  userId: string,
): Promise<void> {
  await tx.refreshToken.deleteMany({
    where: { userId },
  });
  // A subscription outlives sessions, so whoever had the account could
  // otherwise keep receiving message previews on a device of their own.
  await tx.pushSubscription.deleteMany({
    where: { userId },
  });
}
