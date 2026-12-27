/**
 * Signing in with a code, on the device that isn't signed in yet (#1170): type or scan the code a signed-in
 * device shows, wait while it approves, and take the session. The same steps and words as core's
 * `commands/device_link.rs`; the other half is `data/deviceLink`.
 *
 * The secret, the letters, the code, the PKCE verifier and the digits live in this hook's memory only: the calls
 * go straight to the SDK (nothing in a query or mutation cache), and nothing here logs or stores them.
 *
 * Headless: no UI imports.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { ErrorCode } from '@semaphore-chat/shared';
import { instanceControllerGetPublicSettingsOptions } from '../api-client/@tanstack/react-query.gen';
import {
  authControllerRedeemDesktopLogin,
  deviceLinkControllerClaim,
  deviceLinkControllerPoll,
  userControllerGetProfile,
} from '../api-client/sdk.gen';
import { allowAutoLaunch } from '../utils/autoLaunch';
import { ANDROID_APP_PACKAGE } from '../utils/desktopLogin';
import { isIPhone } from '../utils/iphone';
import { leavePage } from '../utils/leavePage';
import { logger } from '../utils/logger';
import { NATIVE_APP_RELEASE_PAGE } from '../utils/nativeApps';
import { isAndroid } from '../utils/platform';
import { sha256 } from '../utils/sha256';
import {
  forgetOpenedLink,
  onOpenedLink,
  openedLink,
  readScannedLink,
  readTypedCode,
} from '../utils/signInLink';
import { settleOwedServerSignOut } from '../utils/serverSignOut';
import { getAccessToken, markServerSignOutOwed, refreshSession, setAccessToken } from '../utils/tokenService';
import type { CameraStatus } from './codeScanner';
import { setCodeSignInNotice } from './codeSignInNotice';
import { POLL_BACKOFF_MAX_MS, POLL_MS, ask, formatDigits, transient, type Refusal } from './deviceLink';
import * as words from './deviceLinkWords';

export type { CameraStatus } from './codeScanner';

/** How long the server is tried for: the code's own life. */
const CONNECT_MS = 5 * 60_000;
/** An approval can come at the last moment of the claim, and then has this long to be redeemed. */
const APPROVED_GRACE_MS = 60_000;
/** A request that hangs must not stop the waiting. */
const REQUEST_LIMIT_MS = 30_000;
/** The profile only names the account: a sign-in that worked is not held up for it. */
const PROFILE_LIMIT_MS = 5_000;

export type CodeSignInView =
  | { step: 'checking' }
  | { step: 'signedIn' }
  /** No code sign-in here: switched off, a server without it, or no answer (then `retry`). */
  | { step: 'unavailable'; message: string; retry: boolean }
  | { step: 'enter'; alert: string | null; canScan: boolean; insecure: boolean }
  | { step: 'scan'; camera: CameraStatus; hint: string | null }
  /** Opened by a link: nothing happens until the person says so. */
  | { step: 'confirm'; server: string; insecure: boolean; android: boolean; iPhone: boolean }
  | { step: 'connecting'; server: string; alert: string | null }
  | { step: 'waiting'; server: string; digits: string; secondsLeft: number; alert: string | null }
  | { step: 'signingIn'; server: string }
  | { step: 'done' }
  | { step: 'failed'; message: string };

export interface CodeSignIn {
  view: CodeSignInView;
  /** False while the server has password sign-in off. */
  passwordSignIn: boolean;
  submit(typed: string): void;
  scan(): void;
  /** The `<video>` of the scan step. */
  videoRef(video: HTMLVideoElement | null): void;
  /** The press on a link's "Sign in here". */
  signInHere(): void;
  openInApp(): void;
  /** Cancel, "Type the code" and "Try again": back to typing. */
  restart(): void;
  /** Ask the server again what it offers. */
  retry(): void;
  /** Before leaving for the password form. */
  forget(): void;
}

interface Presented {
  secret?: string;
  userCode?: string;
}

const canScan = () => window.isSecureContext && typeof navigator.mediaDevices?.getUserMedia === 'function';
const enter = (alert: string | null = null): CodeSignInView => ({
  step: 'enter',
  alert,
  canScan: canScan(),
  insecure: !window.isSecureContext,
});

function base64Url(bytes: Uint8Array): string {
  return btoa(String.fromCharCode(...bytes))
    .replace(/\+/g, '-')
    .replace(/\//g, '_')
    .replace(/=+$/, '');
}

/** Whether this browser has a session: a code must not replace one without a word. */
type Session = 'yes' | 'no' | 'unknown';

/** Only the server refusing the refresh says there is none. */
async function checkSession(): Promise<Session> {
  if (getAccessToken()) return 'yes';
  const { status } = await refreshSession();
  if (status === 'refreshed') return 'yes';
  return status === 'rejected' ? 'no' : 'unknown';
}

/** A request given up on after `limit`. */
async function within<T>(request: (signal: AbortSignal) => Promise<T>, limit = REQUEST_LIMIT_MS): Promise<T> {
  const abort = new AbortController();
  const hung = setTimeout(() => abort.abort(), limit);
  try {
    return await request(abort.signal);
  } finally {
    clearTimeout(hung);
  }
}

/** The username an access token names, or null. Only for saying whose account it is. */
function usernameIn(token: string): string | null {
  try {
    const part = (token.split('.')[1] ?? '').replace(/-/g, '+').replace(/_/g, '/');
    const bytes = Uint8Array.from(atob(part), (c) => c.charCodeAt(0));
    const { username } = JSON.parse(new TextDecoder().decode(bytes)) as { username?: unknown };
    return typeof username === 'string' && username ? username : null;
  } catch {
    return null;
  }
}

/**
 * Signs out the session a redeem made after the screen was left. Its cookie is set already: until the server
 * confirms, the sign-out stays owed and nothing restores the session.
 */
function dropSession(): void {
  markServerSignOutOwed();
  void settleOwedServerSignOut();
}

/** The end a refused request leads to; null when it is worth trying again. A limit ends only the claim. */
function ending(refusal: Refusal, server: string, claiming: boolean): CodeSignInView | null {
  const failed = (message: string): CodeSignInView => ({ step: 'failed', message });
  if (refusal.code === ErrorCode.DEVICE_LINK_USED) return failed(words.CODE_USED);
  if (refusal.code === ErrorCode.DEVICE_LINK_EXPIRED) return failed(words.CODE_USED_UP);
  if (refusal.code === ErrorCode.DEVICE_LINK_OFF) {
    return { step: 'unavailable', message: words.SHOW_CODE_OFF, retry: false };
  }
  if (refusal.status === 429 && claiming) return failed(words.TOO_MANY_TRIES);
  return transient(refusal) ? null : failed(words.cantReach(server));
}

export function useCodeSignIn(): CodeSignIn {
  const [view, setState] = useState<CodeSignInView>({ step: 'checking' });
  const viewRef = useRef(view);
  const settings = useQuery({ ...instanceControllerGetPublicSettingsOptions(), staleTime: 0 });
  const [session, setSession] = useState<Session | null>(null);
  const [checks, setChecks] = useState(0);
  /** What "Try again" does after a step that couldn't check for a session. */
  const again = useRef<() => void>(undefined);
  /** Drops a redeemed session that this screen hasn't taken yet. */
  const unfinished = useRef<() => void>(undefined);
  /** Leaving a step takes a new number, so an answer that arrives afterwards changes nothing. */
  const attempt = useRef(0);
  const wake = useRef<() => void>(undefined);
  const expiresAt = useRef(0);
  const [video, setVideo] = useState<HTMLVideoElement | null>(null);
  const started = useRef(false);

  const show = useCallback((next: CodeSignInView) => {
    viewRef.current = next;
    setState(next);
  }, []);

  const next = useCallback(() => {
    attempt.current += 1;
    wake.current?.();
    again.current = undefined;
    unfinished.current?.();
    unfinished.current = undefined;
    return attempt.current;
  }, []);

  useEffect(() => {
    let current = true;
    void checkSession().then((found) => {
      if (current) setSession(found);
    });
    return () => {
      current = false;
    };
  }, [checks]);

  /** The step when there was no answer about the session: nothing goes on, and "Try again" runs `retried`. */
  const unchecked = useCallback(
    (retried: () => void) => {
      again.current = retried;
      show({ step: 'unavailable', message: words.cantReach(window.location.host), retry: true });
    },
    [show],
  );

  // Leaving the screen ends the waiting.
  useEffect(
    () => () => {
      next();
    },
    [next],
  );

  /** What a link the page was opened with leads to. */
  const fromLink = useCallback(() => {
    const link = openedLink();
    if (link === null) return null;
    if (link.kind === 'ok') {
      return {
        step: 'confirm',
        server: window.location.host,
        insecure: !window.isSecureContext,
        android: isAndroid(),
        iPhone: isIPhone() && !window.matchMedia?.('(display-mode: standalone)').matches,
      } as const;
    }
    forgetOpenedLink();
    return link.kind === 'newer'
      ? ({ step: 'failed', message: words.CODE_NEEDS_NEWER_APP } as const)
      : enter(words.NOT_A_SIGN_IN_CODE);
  }, []);

  const offered = settings.data?.deviceLinkSignIn;
  const loaded = settings.data !== undefined;
  const unreachable = settings.isError;
  // The first step, once it is known who is here and what the server offers.
  useEffect(() => {
    if (started.current) return;
    if (session === 'yes') {
      forgetOpenedLink();
      show({ step: 'signedIn' });
    } else if (session === null) {
      return;
    } else if (session === 'unknown') {
      unchecked(() => {
        started.current = false;
        setSession(null);
        setChecks((n) => n + 1);
        show({ step: 'checking' });
      });
    } else if (!loaded) {
      if (unreachable) {
        show({ step: 'unavailable', message: words.cantReach(window.location.host), retry: true });
      }
      return;
    } else if (offered !== true) {
      forgetOpenedLink();
      const message = offered === false ? words.SHOW_CODE_OFF : words.CODE_SERVER_TOO_OLD;
      show({ step: 'unavailable', message, retry: false });
    } else {
      show(fromLink() ?? enter());
    }
    started.current = true;
  }, [session, loaded, offered, unreachable, show, fromLink, unchecked]);

  // A link opened in this tab while the screen waits for nothing.
  useEffect(
    () =>
      onOpenedLink(() => {
        const { step } = viewRef.current;
        if (step === 'enter' || step === 'scan' || step === 'confirm' || step === 'failed') {
          const to = fromLink();
          if (to) show(to);
        }
      }),
    [show, fromLink],
  );

  /** Resolves after `ms` on a visible page, at once on coming back to it, or when the attempt ends. */
  const pause = useCallback(
    (ms: number) =>
      new Promise<void>((resolve) => {
        const done = () => {
          clearTimeout(timer);
          document.removeEventListener('visibilitychange', onVisibility);
          resolve();
        };
        const onVisibility = () => {
          if (document.visibilityState === 'visible') done();
        };
        const timer = setTimeout(onVisibility, ms);
        document.addEventListener('visibilitychange', onVisibility);
        wake.current = done;
      }),
    [],
  );

  const redeem = useCallback(
    async function redeemApproved(number: number, code: string, codeVerifier: string, server: string) {
      const current = () => attempt.current === number;
      show({ step: 'signingIn', server });
      // Again: another tab may have signed in while this one waited.
      const found = await checkSession();
      if (!current()) return;
      if (found === 'yes') return show({ step: 'signedIn' });
      if (found === 'unknown') return unchecked(() => void redeemApproved(number, code, codeVerifier, server));
      const result = await ask<{ accessToken: string }>(() =>
        within((signal) =>
          authControllerRedeemDesktopLogin({ body: { code, codeVerifier }, signal, throwOnError: false }),
        ),
      );
      if (result.refusal) {
        logger.error('[CodeSignIn] signing in failed:', result.refusal.status || 'no status');
        if (current()) show({ step: 'failed', message: words.CODE_DID_NOT_FINISH });
        return;
      }
      if (!current()) return dropSession();
      unfinished.current = dropSession;
      const { accessToken } = result.data;
      // With the token by hand: it is stored only if the screen is still here afterwards.
      const profile = await ask<{ username: string; displayName?: string | null }>(() =>
        within(
          (signal) =>
            userControllerGetProfile({
              headers: { Authorization: `Bearer ${accessToken}` },
              signal,
              throwOnError: false,
            }),
          PROFILE_LIMIT_MS,
        ),
      );
      // Left meanwhile: `next` dropped the session.
      if (!current()) return;
      unfinished.current = undefined;
      // As a password sign-in.
      setAccessToken(accessToken);
      allowAutoLaunch();
      const username = profile.refusal ? usernameIn(accessToken) : profile.data.username;
      const displayName = profile.refusal ? null : profile.data.displayName;
      setCodeSignInNotice({ name: username === null ? null : words.accountName(username, displayName) });
      show({ step: 'done' });
    },
    [show, unchecked],
  );

  /** Claims the code, waits for the answer and signs in. */
  const run = useCallback(
    async function claimAndWait(presented: Presented) {
      const number = next();
      const current = () => attempt.current === number;
      const server = window.location.host;
      show({ step: 'connecting', server, alert: null });
      const found = await checkSession();
      if (!current()) return;
      if (found === 'yes') return show({ step: 'signedIn' });
      if (found === 'unknown') return unchecked(() => void claimAndWait(presented));
      const verifier = base64Url(crypto.getRandomValues(new Uint8Array(32)));
      const codeChallenge = base64Url(sha256(new TextEncoder().encode(verifier)));
      let deadline = Date.now() + CONNECT_MS;
      let failures = 0;
      const backoff = () => {
        failures += 1;
        const ms = Math.min(POLL_MS * 2 ** Math.min(failures, 8), POLL_BACKOFF_MAX_MS);
        return Math.min(ms, Math.max(deadline - Date.now(), POLL_MS));
      };

      let code: string;
      for (;;) {
        const claim = await ask<{ code: string; digits: string; expiresInSeconds: number }>(() =>
          within((signal) =>
            deviceLinkControllerClaim({
              body: { ...presented, codeChallenge, codeChallengeMethod: 'S256' },
              signal,
              throwOnError: false,
            }),
          ),
        );
        if (!current()) return;
        if (!claim.refusal) {
          code = claim.data.code;
          expiresAt.current = Date.now() + claim.data.expiresInSeconds * 1000;
          deadline = expiresAt.current + APPROVED_GRACE_MS;
          failures = 0;
          show({
            step: 'waiting',
            server,
            digits: formatDigits(claim.data.digits),
            secondsLeft: claim.data.expiresInSeconds,
            alert: null,
          });
          break;
        }
        const end = ending(claim.refusal, server, true);
        if (end) return show(end);
        if (Date.now() >= deadline) return show({ step: 'failed', message: words.CODE_USED_UP });
        show({ step: 'connecting', server, alert: words.cantReachRetrying(server) });
        await pause(backoff());
        if (!current()) return;
      }

      let delay = POLL_MS;
      for (;;) {
        await pause(delay);
        if (!current()) return;
        const poll = await ask<{ status: string }>(() =>
          within((signal) =>
            deviceLinkControllerPoll({ body: { code, codeVerifier: verifier }, signal, throwOnError: false }),
          ),
        );
        if (!current()) return;
        const now = viewRef.current;
        if (now.step !== 'waiting') return;
        if (!poll.refusal) {
          failures = 0;
          delay = POLL_MS;
          const { status } = poll.data;
          if (status === 'approved') return redeem(number, code, verifier, server);
          if (status === 'refused') return show({ step: 'failed', message: words.CODE_REFUSED });
          if (status === 'expired') return show({ step: 'failed', message: words.CODE_USED_UP });
          if (now.alert) show({ ...now, alert: null });
        } else {
          const end = ending(poll.refusal, server, false);
          if (end) return show(end);
          if (Date.now() >= deadline) return show({ step: 'failed', message: words.CODE_USED_UP });
          delay = backoff();
          show({ ...now, alert: words.cantReachRetrying(server) });
        }
      }
    },
    [next, show, pause, redeem, unchecked],
  );

  const counting = view.step === 'waiting';
  useEffect(() => {
    if (!counting) return undefined;
    const tick = setInterval(() => {
      const current = viewRef.current;
      if (current.step !== 'waiting') return;
      const secondsLeft = Math.max(0, Math.ceil((expiresAt.current - Date.now()) / 1000));
      if (secondsLeft !== current.secondsLeft) show({ ...current, secondsLeft });
    }, 1000);
    return () => clearInterval(tick);
  }, [counting, show]);

  // The camera, from the moment the scan step has its video until the step is left.
  const scanning = view.step === 'scan';
  useEffect(() => {
    if (!scanning || !video) return undefined;
    let stop: (() => void) | undefined;
    let left = false;
    const update = (change: Partial<Extract<CodeSignInView, { step: 'scan' }>>) => {
      const current = viewRef.current;
      if (!left && current.step === 'scan') show({ ...current, ...change });
    };
    const onText = (text: string) => {
      const link = readScannedLink(text, window.location.origin);
      if (link.kind === 'ok') void run({ secret: link.secret });
      else if (link.kind === 'newer') show({ step: 'failed', message: words.CODE_NEEDS_NEWER_APP });
      else {
        update({ hint: link.kind === 'otherServer' ? words.otherServer(link.host) : words.NOT_A_SIGN_IN_CODE });
        return false;
      }
      return true;
    };
    void import('./codeScanner').then(
      ({ startScanner }) => {
        if (!left) stop = startScanner(video, onText, (camera) => update({ camera }));
      },
      () => update({ camera: 'failed' }),
    );
    return () => {
      left = true;
      stop?.();
    };
  }, [scanning, video, show, run]);

  const submit = useCallback(
    (typed: string) => {
      if (viewRef.current.step !== 'enter') return;
      const userCode = readTypedCode(typed);
      if (userCode === null) show(enter(words.NOT_A_SIGN_IN_CODE));
      else void run({ userCode });
    },
    [show, run],
  );

  const scan = useCallback(() => {
    next();
    show({ step: 'scan', camera: 'starting', hint: null });
  }, [next, show]);

  const signInHere = useCallback(() => {
    const link = openedLink();
    if (viewRef.current.step !== 'confirm' || link?.kind !== 'ok') return;
    forgetOpenedLink();
    void run({ secret: link.secret });
  }, [run]);

  const openInApp = useCallback(() => {
    const link = openedLink();
    if (link?.kind !== 'ok') return;
    const query = new URLSearchParams({ server: window.location.origin, v: '1', s: link.secret });
    // Pinned to the app's package; without the app the browser goes to the download page.
    leavePage(
      `intent://link?${query}#Intent;scheme=${ANDROID_APP_PACKAGE};package=${ANDROID_APP_PACKAGE};` +
        `S.browser_fallback_url=${encodeURIComponent(NATIVE_APP_RELEASE_PAGE)};end`,
    );
  }, []);

  const restart = useCallback(() => {
    forgetOpenedLink();
    next();
    show(enter());
  }, [next, show]);

  const { refetch } = settings;
  const retry = useCallback(() => {
    const retried = again.current;
    if (retried) {
      again.current = undefined;
      retried();
      return;
    }
    started.current = false;
    show({ step: 'checking' });
    void refetch();
  }, [refetch, show]);

  return {
    view,
    passwordSignIn: settings.data?.passwordSignIn !== false,
    submit,
    scan,
    videoRef: setVideo,
    signInHere,
    openInApp,
    restart,
    retry,
    forget: forgetOpenedLink,
  };
}
