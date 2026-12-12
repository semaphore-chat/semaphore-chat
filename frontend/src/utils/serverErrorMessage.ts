/**
 * The server's own words for a refused request, else `fallback`. The generated client throws the response body (a
 * plain object, `{ message, errorCode, ... }`); NestJS's `message` is a string, or an array of rule messages (joined).
 * A thrown `Error` (no connection, a bug) is not the server talking, so it gets the fallback. So does a server error
 * (5xx), a rate limit (429) and any answer marked `retryable: true`: their words are about the server, not about what
 * the user asked, and "Try again" is the right advice. Other 4xx answers keep the server's words (the owner's refusal,
 * a message over the limit).
 */
export function serverErrorMessage(error: unknown, fallback: string): string {
  if (typeof error !== 'object' || error === null || error instanceof Error) return fallback;
  const { message, statusCode, retryable } = error as { message?: unknown; statusCode?: unknown; retryable?: unknown };
  if (retryable === true) return fallback;
  if (typeof statusCode === 'number' && (statusCode >= 500 || statusCode === 429)) return fallback;
  if (typeof message === 'string' && message.trim() !== '') return message;
  if (Array.isArray(message)) {
    const parts = message.filter((part): part is string => typeof part === 'string' && part.trim() !== '');
    if (parts.length > 0) return parts.join('. ');
  }
  return fallback;
}
