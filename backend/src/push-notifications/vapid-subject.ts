/**
 * The contact address in a VAPID claim (RFC 8292). Apple's push service
 * refuses the localhost default with 403; an https address or a mailto: link
 * is accepted.
 */
export const DEFAULT_VAPID_SUBJECT = 'mailto:admin@localhost';

export interface VapidSubjectInput {
  /** VAPID_SUBJECT from the environment, if set. */
  envSubject?: string | null;
  /** The instance's saved subject, if any. */
  storedSubject?: string | null;
  /** PUBLIC_APP_URL, the server's public web address, if set. */
  publicAppUrl?: string | null;
}

export interface VapidSubjectDecision {
  subject: string;
  /** True when the localhost fallback was chosen. */
  usesDefault: boolean;
  /** True when a saved blank or localhost subject should be replaced. */
  replaceStoredSubject: boolean;
}

function isLocalhost(hostname: string): boolean {
  const host = hostname.toLowerCase();
  return (
    host === 'localhost' ||
    host.endsWith('.localhost') ||
    host === '127.0.0.1' ||
    host === '0.0.0.0' ||
    host === '[::1]' ||
    host === '::1'
  );
}

/** The public address as an https contact, or null when it isn't one. */
function publicWebAddress(value: string | null | undefined): string | null {
  const trimmed = value?.trim();
  if (!trimmed) return null;
  let url: URL;
  try {
    url = new URL(trimmed);
  } catch {
    return null;
  }
  if (url.protocol !== 'https:') return null;
  if (url.username || url.password || url.search || url.hash) return null;
  if (isLocalhost(url.hostname)) return null;
  return url.href.replace(/\/+$/, '');
}

/**
 * Picks the VAPID contact: VAPID_SUBJECT if set, else a saved subject that
 * isn't the old localhost default, else the server's https public web
 * address, else the old default (with a warning from the caller).
 */
export function resolveVapidSubject({
  envSubject,
  storedSubject,
  publicAppUrl,
}: VapidSubjectInput): VapidSubjectDecision {
  const stored = storedSubject?.trim() || null;

  let subject: string;
  const env = envSubject?.trim();
  if (env) {
    subject = env;
  } else if (stored && stored !== DEFAULT_VAPID_SUBJECT) {
    subject = stored;
  } else {
    subject = publicWebAddress(publicAppUrl) ?? DEFAULT_VAPID_SUBJECT;
  }

  return {
    subject,
    usesDefault: subject === DEFAULT_VAPID_SUBJECT,
    replaceStoredSubject:
      subject !== DEFAULT_VAPID_SUBJECT &&
      subject !== stored &&
      (!stored || stored === DEFAULT_VAPID_SUBJECT),
  };
}
