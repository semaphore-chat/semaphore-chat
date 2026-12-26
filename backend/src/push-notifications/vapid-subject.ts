/**
 * The contact address in a VAPID claim (RFC 8292). Apple's push service
 * refuses the localhost default with 403; an https address or a mailto: link
 * is accepted.
 */
export const DEFAULT_VAPID_SUBJECT = 'mailto:admin@localhost';

export interface VapidSubjectInput {
  /** VAPID_SUBJECT from the environment, if set. */
  envSubject?: string | null;
  /** The instance's saved subject, if any (an explicit VAPID_SUBJECT). */
  storedSubject?: string | null;
  /** PUBLIC_APP_URL, the server's public web address, if set. */
  publicAppUrl?: string | null;
  /** The public address saved on the Sign-in page, if any. */
  savedPublicUrl?: string | null;
}

export interface VapidSubjectDecision {
  subject: string;
  /** True when the contact names this computer only: Apple refuses it. */
  localContact: boolean;
}

/** `localhost` in any form, including `127.0.0.0/8` and a trailing dot. */
function isLocalhost(hostname: string): boolean {
  let host = hostname.toLowerCase();
  try {
    // Writes short and hexadecimal IPv4 forms out in full
    host = new URL(`https://${host}`).hostname;
  } catch {
    // Not a host name a URL accepts: read it as it is
  }
  host = host.replace(/\.+$/, '');
  return (
    host === 'localhost' ||
    host.endsWith('.localhost') ||
    /^127(\.\d{1,3}){3}$/.test(host) ||
    host === '0.0.0.0' ||
    host === '[::1]' ||
    host === '::1'
  );
}

/** Whether a `mailto:` or `https:` contact points at localhost. */
function isLocalContact(subject: string): boolean {
  if (/^mailto:/i.test(subject)) {
    const address = subject.slice('mailto:'.length).split('?')[0];
    return isLocalhost(address.slice(address.lastIndexOf('@') + 1));
  }
  return URL.canParse(subject) && isLocalhost(new URL(subject).hostname);
}

/** The origin of a public https address as a contact, or null. */
function publicWebAddress(value: string | null | undefined): string | null {
  const trimmed = value?.trim();
  if (!trimmed || !URL.canParse(trimmed)) return null;
  const url = new URL(trimmed);
  if (url.protocol !== 'https:') return null;
  if (url.username || url.password || url.search || url.hash) return null;
  if (isLocalhost(url.hostname)) return null;
  return url.origin;
}

/**
 * Picks the VAPID contact: VAPID_SUBJECT if set, else a saved subject that
 * isn't a localhost one, else the server's https public web address
 * (PUBLIC_APP_URL, then the saved one), else the localhost default (with a
 * warning from the caller). A derived address is never saved, so a changed
 * one is picked up at the next start.
 */
export function resolveVapidSubject({
  envSubject,
  storedSubject,
  publicAppUrl,
  savedPublicUrl,
}: VapidSubjectInput): VapidSubjectDecision {
  const env = envSubject?.trim();
  const stored = storedSubject?.trim();
  const subject =
    env ||
    (stored && !isLocalContact(stored) ? stored : null) ||
    publicWebAddress(publicAppUrl) ||
    publicWebAddress(savedPublicUrl) ||
    DEFAULT_VAPID_SUBJECT;

  return { subject, localContact: isLocalContact(subject) };
}
