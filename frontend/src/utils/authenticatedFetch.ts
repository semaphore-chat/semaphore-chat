/**
 * fetch() with the access token, for files and other requests made outside
 * the generated API client. Like the client's interceptor
 * (api-client-config.ts), a 401 gets one more try with a fresh token.
 */
import { getAccessToken, hasSessionEnded, refreshSessionWithRetry } from "./tokenService";

export async function fetchWithSession(url: string): Promise<Response> {
  const send = (token: string | null) =>
    fetch(url, { headers: { Authorization: `Bearer ${token}` } });

  const sent = getAccessToken();
  const response = await send(sent);
  if (response.status !== 401) return response;

  const current = getAccessToken();
  // Signed out meanwhile: nothing to refresh
  if (!current && hasSessionEnded()) return response;
  // Refreshed while the request was in flight
  if (current && current !== sent) return send(current);

  const result = await refreshSessionWithRetry();
  return result.status === "refreshed" ? send(result.token) : response;
}
