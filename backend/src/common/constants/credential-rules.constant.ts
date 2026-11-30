/**
 * Username and password rules shared by every endpoint that accepts new
 * credentials (registration and first-run setup). The values live in
 * `@semaphore-chat/shared` so the clients' forms use the same ones; the
 * messages stay here, with the backend's own wording.
 */
import {
  PASSWORD_MAX_LENGTH,
  PASSWORD_MIN_LENGTH,
  USERNAME_MAX_LENGTH,
  USERNAME_MIN_LENGTH,
} from '@semaphore-chat/shared';

export {
  PASSWORD_MAX_LENGTH,
  PASSWORD_MIN_LENGTH,
  USERNAME_MAX_LENGTH,
  USERNAME_MIN_LENGTH,
};

/**
 * The pattern itself is a literal in each DTO: the Swagger plugin only
 * publishes `pattern` for a literal regex.
 */
export const USERNAME_PATTERN_MESSAGE =
  'Username can only contain letters, numbers, underscores, and hyphens';

export const USERNAME_MIN_LENGTH_MESSAGE = `Username must be at least ${USERNAME_MIN_LENGTH} characters`;
export const USERNAME_MAX_LENGTH_MESSAGE = `Username must be at most ${USERNAME_MAX_LENGTH} characters`;
export const PASSWORD_MIN_LENGTH_MESSAGE = `Password must be at least ${PASSWORD_MIN_LENGTH} characters`;
export const PASSWORD_MAX_LENGTH_MESSAGE = `Password must be at most ${PASSWORD_MAX_LENGTH} characters`;
