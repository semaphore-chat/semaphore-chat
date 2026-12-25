/** This server's public address, as the provider's redirect is built from it. */

export const trimSlashes = (url: string) => url.replace(/\/+$/, '');

/** An http(s) address with nothing in it but where it is. */
export function isPlainWebAddress(value: string): boolean {
  if (!URL.canParse(value)) return false;
  const url = new URL(value);
  return (
    (url.protocol === 'https:' || url.protocol === 'http:') &&
    !url.username &&
    !url.password &&
    !url.search &&
    !url.hash
  );
}

/** In the form `URL` writes it; null unless it is such an address. */
function normalized(value: string | null | undefined): string | null {
  const address = value?.trim() ?? '';
  return isPlainWebAddress(address) ? trimSlashes(new URL(address).href) : null;
}

/**
 * PUBLIC_APP_URL, else the saved setting; never from the Host header, which a
 * proxy may drop the port from. Normalised, because the token request sends
 * the redirect address as `URL` writes it, and it has to be the one the
 * authorization request sent.
 */
export function publicBaseUrl(
  environment: string | undefined,
  saved: string | null,
): string | null {
  return normalized(environment) ?? normalized(saved);
}
