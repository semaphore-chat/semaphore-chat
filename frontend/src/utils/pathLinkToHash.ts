/**
 * Password-reset links in emails sent before the token moved into the URL
 * fragment look like `/reset-password?token=...`. The app uses HashRouter, so
 * map such a path link onto its hash route. Returns null when no rewrite is
 * needed.
 */
export function pathLinkToHash(loc: {
  pathname: string;
  search: string;
  hash: string;
}): string | null {
  if (loc.pathname === '/reset-password' && loc.hash === '') {
    return `/#/reset-password${loc.search}`;
  }
  return null;
}
