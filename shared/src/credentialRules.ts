/**
 * Username and password rules shared by every endpoint that accepts new
 * credentials (registration and first-run setup) and by the clients' forms,
 * so the two agree on what the server will accept.
 *
 * The backend DTOs keep the username pattern as a literal regex: the Swagger
 * plugin only publishes `pattern` for a literal.
 */
export const USERNAME_MIN_LENGTH = 2;
export const USERNAME_MAX_LENGTH = 32;
export const USERNAME_PATTERN = /^[a-zA-Z0-9_-]+$/;

export const PASSWORD_MIN_LENGTH = 8;
export const PASSWORD_MAX_LENGTH = 128;
