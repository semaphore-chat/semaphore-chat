/**
 * Whether a push endpoint belongs to Apple's web push service
 * (web.push.apple.com and its sibling subdomains of push.apple.com).
 * The host is read with WHATWG URL, never matched as a substring, so a
 * lookalike such as push.apple.com.example.org is not Apple.
 */
export function isApplePushEndpoint(endpoint: string): boolean {
  let url: URL;
  try {
    url = new URL(endpoint);
  } catch {
    return false;
  }
  const host = url.hostname.toLowerCase();
  return host === 'push.apple.com' || host.endsWith('.push.apple.com');
}
