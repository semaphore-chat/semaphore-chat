/**
 * The server's own words for a refused request, else `fallback`. The generated client throws the response body (a
 * plain object, `{ message, errorCode, ... }`); NestJS's `message` is a string, or an array of rule messages (joined).
 * A thrown `Error` (no connection, a bug) is not the server talking, so it gets the fallback.
 */
export function serverErrorMessage(error: unknown, fallback: string): string {
  if (typeof error !== 'object' || error === null || error instanceof Error) return fallback;
  const message = (error as { message?: unknown }).message;
  if (typeof message === 'string' && message.trim() !== '') return message;
  if (Array.isArray(message)) {
    const parts = message.filter((part): part is string => typeof part === 'string' && part.trim() !== '');
    if (parts.length > 0) return parts.join('. ');
  }
  return fallback;
}
