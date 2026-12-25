/**
 * The web side of "Sign in with browser" for the native apps (#442, #1170): the
 * parameters the app opens `/#/desktop-login` with, and where the page sends
 * the browser afterwards.
 *
 * - The desktop app listens on the loopback interface
 *   (semaphore-platform-desktop): the page only ever redirects to
 *   `http://127.0.0.1:<port>/callback`.
 * - The Android app (`return=android`) can't count on a listener while the
 *   browser is in front, so the page hands the code to it in an `intent:` URL
 *   pinned to its package ([ANDROID_APP_PACKAGE]), which opens
 *   `app.semaphorechat.android://sign-in?code=…&state=…` (the scheme only its
 *   sign-in receiver answers, RFC 8252 section 7.1). Browsers that honour
 *   `package=` (Chrome) hand it to that app only; the code is useless anyway
 *   without the app's PKCE verifier.
 *
 * Neither target is ever taken from the link, so the page can't be turned
 * into an open redirect.
 */

export const DESKTOP_LOGIN_PATH = "/desktop-login";

/**
 * The Android app's package: the app the page hands an Android sign-in code
 * to (pinned in the `intent:` URL, for browsers that honour `package=`). A fork that ships the app under another applicationId
 * (native/android/app/build.gradle.kts) changes this one constant.
 */
export const ANDROID_APP_PACKAGE = "app.semaphorechat.android";

/**
 * The scheme of the link the Android app's sign-in receiver answers (core's
 * `APP_CALLBACK`, the app's BrowserSignInActivity). Fixed: a fork keeps it.
 */
const ANDROID_CALLBACK_SCHEME = "app.semaphorechat.android";

interface DesktopLoginBase {
  /** S256 PKCE challenge from the app. */
  challenge: string;
  /** The app's state for this attempt, echoed back so it can match it. */
  state: string;
}

/** The link's parameters: which app asked, and how its code goes back. */
export type DesktopLoginParams =
  | (DesktopLoginBase & {
      app: "desktop";
      /** The app's loopback port. */
      port: number;
    })
  | (DesktopLoginBase & { app: "android" });

/** Which app the sign-in is for. */
export type DesktopLoginApp = DesktopLoginParams["app"];

const CHALLENGE_RE = /^[A-Za-z0-9_-]{43}$/;
const STATE_RE = /^[A-Za-z0-9_-]{16,128}$/;

/** The app says its sign-in button named the provider (`via=oidc`): start there without a click. */
export function isViaProvider(returnTo: string | URLSearchParams): boolean {
  const search =
    typeof returnTo === "string" ? new URLSearchParams(returnTo.split("?")[1] ?? "") : returnTo;
  return search.get("via") === "oidc";
}

/**
 * The link's parameters, or null when any is missing or malformed. A link
 * names exactly one way back: a loopback `port` (desktop) or `return=android`.
 */
export function parseDesktopLoginParams(search: URLSearchParams): DesktopLoginParams | null {
  const challenge = search.get("challenge") ?? "";
  const state = search.get("state") ?? "";
  if (!CHALLENGE_RE.test(challenge) || !STATE_RE.test(state)) return null;
  const portText = search.get("port");
  const back = search.get("return");
  if (back !== null) {
    if (back !== "android" || portText !== null) return null;
    return { challenge, state, app: "android" };
  }
  if (portText === null || !/^\d{1,5}$/.test(portText)) return null;
  const port = Number(portText);
  if (port < 1024 || port > 65535) return null;
  return { challenge, state, app: "desktop", port };
}

function callback(params: DesktopLoginParams, query: Record<string, string>): string {
  const search = new URLSearchParams(query).toString();
  if (params.app === "android") {
    return `intent://sign-in?${search}#Intent;scheme=${ANDROID_CALLBACK_SCHEME};package=${ANDROID_APP_PACKAGE};end`;
  }
  return `http://127.0.0.1:${params.port}/callback?${search}`;
}

/** Hand the approved code to the app. */
export function desktopCallbackUrl(params: DesktopLoginParams, code: string): string {
  return callback(params, { code, state: params.state });
}

/** Tell the app the user cancelled, so it stops waiting. */
export function desktopCancelUrl(params: DesktopLoginParams): string {
  return callback(params, { error: "access_denied", state: params.state });
}

/** How the screens name the app and the device it runs on. */
export function desktopLoginWords(app: DesktopLoginApp): { app: string; device: string } {
  return app === "android"
    ? { app: "Android app", device: "phone" }
    : { app: "desktop app", device: "computer" };
}

/**
 * Where the login page may send the user back to after signing in: only the
 * desktop sign-in page (with its query). Anything else is dropped.
 */
export function safeLoginReturnTo(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  if (value !== DESKTOP_LOGIN_PATH && !value.startsWith(`${DESKTOP_LOGIN_PATH}?`)) return undefined;
  return value;
}
