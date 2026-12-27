/**
 * Settings > Sessions > "Sign in on your phone" (#1170): this signed-in browser shows a code, the other device
 * reads it, and this one approves. The same steps as core's `commands/device_link.rs`.
 *
 * The secret, the letters, the digits and the password live in this hook's memory only: the calls go straight to
 * the SDK (nothing in a query or mutation cache), and nothing here logs or stores them.
 *
 * Headless: no UI imports.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { ErrorCode } from '@semaphore-chat/shared';
import {
  authMethodsControllerMethods,
  deviceLinkControllerApprove,
  deviceLinkControllerRefuse,
  deviceLinkControllerStart,
  deviceLinkControllerStatus,
  instanceControllerGetPublicSettings,
  oidcControllerStartLinked,
} from '../api-client/sdk.gen';
import type { ClientType, DeviceLinkResponseDto } from '../api-client/types.gen';
import { leavePage } from '../utils/leavePage';
import { logger } from '../utils/logger';
import { clearCodeProof, errorCodeOf, goToServer, oidcErrorMessage, readCodeProof, rememberAttempt } from './oidc';
import { SIGN_IN_METHODS_PATH } from './signInMethods';
import * as words from './deviceLinkWords';
import type { DeviceKind } from './deviceLinkWords';

export const POLL_MS = 2_000;
export const POLL_BACKOFF_MAX_MS = 30_000;
/** How long the server gives an approved device to sign in. */
const APPROVED_GRACE_MS = 60_000;
/** A press meant for what was there before must not approve. */
export const APPROVE_DELAY_MS = 1_000;

export type ShowCodeView =
  | { step: 'closed' }
  | { step: 'checking' }
  | { step: 'checkFailed' }
  | { step: 'off'; justNow: boolean }
  | { step: 'noWayToProve'; passwordsOff: boolean }
  | { step: 'localAddress'; host: string }
  | {
      step: 'prove';
      password: boolean;
      /** The provider's button text, when this account can prove itself there. */
      providerButton: string | null;
      /** Making the code, or leaving for the provider. */
      busy: boolean;
      alert: string | null;
    }
  | { step: 'waiting'; qrText: string; letters: string; server: string; alert: string | null }
  | {
      step: 'scanned';
      kind: DeviceKind;
      deviceName: string;
      /** '' when the server sent none: nothing to compare, so no approving. */
      digits: string;
      /** The step has been on screen long enough for a press on approve to count. */
      ready: boolean;
      /** Approved, or being approved, and not signed in yet. */
      approving: boolean;
      alert: string | null;
    }
  | { step: 'done'; kind: DeviceKind; deviceName: string }
  | { step: 'expired' }
  | { step: 'couldNotTell'; kind: DeviceKind };

export interface ShowCode {
  view: ShowCodeView;
  /** "Show code", "Show a new code" and "try again". */
  open(): void;
  prove(password: string): void;
  proveAtProvider(): void;
  approve(): void;
  /**
   * "Don't sign in", Cancel, Escape, "Done". After the approve button it takes the approval back, and the
   * dialog stays if the phone signed in already, or nothing says whether it did.
   */
  close(): void;
}

const KINDS: Record<ClientType, DeviceKind> = {
  'mobile-native': 'phone',
  'desktop-native': 'computer',
  electron: 'computer',
  web: 'browser',
};

interface Answer {
  data?: unknown;
  error?: unknown;
  response?: Response;
}

/** A refusal: the HTTP status (0 with no answer) and the server's error code. */
export interface Refusal {
  status: number;
  code: string | undefined;
}

export async function ask<T>(request: () => Promise<Answer>): Promise<{ data: T; refusal: null } | { refusal: Refusal }> {
  try {
    const { data, error, response } = await request();
    if (response?.ok) return { data: data as T, refusal: null };
    return { refusal: { status: response?.status ?? 0, code: errorCodeOf(error) } };
  } catch {
    return { refusal: { status: 0, code: undefined } };
  }
}

/** Nothing says the request was refused: no answer, a server error, a limit, or a 404 that isn't about the code. */
export function transient({ status, code }: Refusal): boolean {
  if (status === 0 || status === 429 || status >= 500) return true;
  return status === 404 && !code?.startsWith('DEVICE_LINK_');
}

/** The host, if only this computer can reach it. */
export function localHost(serverUrl: string): string | null {
  let host: string;
  try {
    host = new URL(serverUrl).hostname.replace(/\.$/, '');
  } catch {
    return null;
  }
  const local =
    host === 'localhost' ||
    host.endsWith('.localhost') ||
    /^127\.\d+\.\d+\.\d+$/.test(host) ||
    ['0.0.0.0', '[::1]', '[::]'].includes(host);
  return local ? host : null;
}

export const formatLetters = (code: string) => `${code.slice(0, 4)}-${code.slice(4)}`;
export const formatDigits = (digits: string) =>
  digits.length === 6 ? `${digits.slice(0, 3)} ${digits.slice(3)}` : digits;

function newNonce(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(32));
  return btoa(String.fromCharCode(...bytes))
    .replace(/\+/g, '-')
    .replace(/\//g, '_')
    .replace(/=+$/, '');
}

/** The code this screen has open. */
interface Attempt {
  /** Leaving a step takes a new number, so an answer that arrives afterwards changes nothing. */
  number: number;
  id: string | null;
  /** The approve button was pressed: closing has to hear the server take it back. */
  approvalSent: boolean;
  closing: boolean;
  kind: DeviceKind;
  expiresAt: number;
  failures: number;
  /** The provider's sign-in page, for `proveAtProvider`. */
  startUrl: string | null;
}

export function useShowCode(): ShowCode {
  const [view, setState] = useState<ShowCodeView>({ step: 'closed' });
  const viewRef = useRef(view);
  const attempt = useRef<Attempt>({
    number: 0,
    id: null,
    approvalSent: false,
    closing: false,
    kind: 'device',
    expiresAt: 0,
    failures: 0,
    startUrl: null,
  });
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const polling = useRef(0);

  const show = useCallback((next: ShowCodeView) => {
    viewRef.current = next;
    setState(next);
  }, []);

  /** Takes a new number: whatever was being waited for no longer counts. */
  const next = useCallback(() => {
    clearTimeout(timer.current);
    const a = attempt.current;
    Object.assign(a, { number: a.number + 1, id: null, approvalSent: false, closing: false, kind: 'device', failures: 0 });
    return a.number;
  }, []);

  /** The code's last word: nothing left to watch or close. */
  const finish = useCallback(
    (last: ShowCodeView) => {
      next();
      show(last);
    },
    [next, show],
  );

  /** Best effort: an unapproved code signs nobody in, and runs out by itself. */
  const closeOnServer = useCallback((id: string | null) => {
    if (id) void ask(() => deviceLinkControllerRefuse({ path: { id }, throwOnError: false }));
  }, []);

  const hearStatus = useCallback(
    (answer: DeviceLinkResponseDto) => {
      const a = attempt.current;
      a.failures = 0;
      const expiresAt = Date.now() + answer.expiresInSeconds * 1000;
      // An answer from before the approval arrived must not shorten the time an approval has.
      a.expiresAt = a.approvalSent && answer.status === 'scanned' ? Math.max(a.expiresAt, expiresAt) : expiresAt;
      if (answer.device) a.kind = KINDS[answer.device.clientType] ?? 'device';
      const deviceName = answer.device?.name ?? '';
      let current = viewRef.current;
      // A successful answer ends "Trying again".
      if ('alert' in current && current.alert === words.SHOW_CODE_OFFLINE) current = { ...current, alert: null };
      const scanned = {
        step: 'scanned',
        kind: a.kind,
        deviceName,
        digits: formatDigits(answer.digits ?? ''),
        alert: null,
      } as const;
      if (answer.status === 'done') {
        finish({ step: 'done', kind: a.kind, deviceName });
      } else if (answer.status === 'approved') {
        a.approvalSent = true;
        show({ ...scanned, approving: true, ready: true });
      } else if (
        answer.status === 'scanned' &&
        (current.step === 'waiting' || (current.step === 'scanned' && current.digits === ''))
      ) {
        show({ ...scanned, approving: false, ready: false });
      } else {
        show(current);
      }
    },
    [finish, show],
  );

  const poll = useCallback(
    async (number: number) => {
      clearTimeout(timer.current);
      const a = attempt.current;
      const id = a.id;
      if (a.number !== number || !id || a.closing || polling.current === number) return;
      // Nothing is asked while nobody looks.
      if (document.visibilityState === 'hidden') return;
      polling.current = number;
      // A request that hangs must not keep a lapsed code on screen.
      const abort = new AbortController();
      const limit = Math.min(POLL_BACKOFF_MAX_MS, Math.max(a.expiresAt - Date.now(), POLL_MS));
      const hung = setTimeout(() => abort.abort(), limit);
      const result = await ask<DeviceLinkResponseDto>(() =>
        deviceLinkControllerStatus({ path: { id }, signal: abort.signal, throwOnError: false }),
      );
      clearTimeout(hung);
      polling.current = 0;
      if (a.number !== number || a.closing) return;
      let delay = POLL_MS;
      if (!result.refusal) {
        hearStatus(result.data);
      } else {
        const { refusal } = result;
        const over = Date.now() >= a.expiresAt;
        if (refusal.code === ErrorCode.DEVICE_LINK_EXPIRED) {
          finish(a.approvalSent ? { step: 'couldNotTell', kind: a.kind } : { step: 'expired' });
        } else if (refusal.code === ErrorCode.DEVICE_LINK_OFF) {
          finish({ step: 'off', justNow: true });
        } else if (over) {
          finish(a.approvalSent ? { step: 'couldNotTell', kind: a.kind } : { step: 'expired' });
        } else if (transient(refusal)) {
          a.failures += 1;
          const backoff = Math.min(POLL_MS * 2 ** Math.min(a.failures, 8), POLL_BACKOFF_MAX_MS);
          // Not past the code's life: it leaves the screen on time.
          delay = Math.min(backoff, Math.max(a.expiresAt - Date.now(), POLL_MS));
          const current = viewRef.current;
          if (current.step === 'waiting' || current.step === 'scanned') {
            show({ ...current, alert: words.SHOW_CODE_OFFLINE });
          }
        }
      }
      if (a.number === number) timer.current = setTimeout(() => void poll(number), delay);
    },
    [finish, hearStatus, show],
  );

  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState === 'visible') void poll(attempt.current.number);
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => document.removeEventListener('visibilitychange', onVisible);
  }, [poll]);

  // Approve counts only once the step has been in view for a moment.
  const arming = view.step === 'scanned' && !view.ready && view.digits !== '';
  useEffect(() => {
    if (!arming) return;
    let delay: ReturnType<typeof setTimeout> | undefined;
    const arm = () => {
      clearTimeout(delay);
      if (document.visibilityState === 'hidden') return;
      delay = setTimeout(() => {
        const current = viewRef.current;
        if (current.step === 'scanned') show({ ...current, ready: true });
      }, APPROVE_DELAY_MS);
    };
    arm();
    document.addEventListener('visibilitychange', arm);
    return () => {
      clearTimeout(delay);
      document.removeEventListener('visibilitychange', arm);
    };
  }, [arming, show]);

  // Leaving the screen closes the code on the server.
  useEffect(
    () => () => {
      const { id } = attempt.current;
      next();
      closeOnServer(id);
    },
    [next, closeOnServer],
  );

  /** Makes the code, with the proof that it is the account's owner asking. */
  const make = useCallback(
    async (
      proof: { password: string } | { oidcFlow: string; proofNonce: string },
      prove: Extract<ShowCodeView, { step: 'prove' }>,
    ) => {
      const number = attempt.current.number;
      show({ ...prove, busy: true, alert: null });
      // Sent now, so used up: the server takes it once.
      if ('oidcFlow' in proof) clearCodeProof();
      const result = await ask<{
        id: string;
        secret: string;
        userCode: string;
        serverUrl: string | null;
        expiresInSeconds: number;
      }>(() => deviceLinkControllerStart({ body: proof, throwOnError: false }));
      const current = attempt.current.number === number;
      if (result.refusal) {
        if (!current) return;
        const { status, code } = result.refusal;
        logger.error('[ShowCode] making a code failed:', status || 'no status');
        if (code === ErrorCode.DEVICE_LINK_OFF) {
          finish({ step: 'off', justNow: true });
          return;
        }
        if (code === ErrorCode.PASSWORD_SIGN_IN_OFF) {
          // Turned off since it was asked: offer only what still works.
          if (prove.providerButton === null) finish({ step: 'noWayToProve', passwordsOff: true });
          else show({ ...prove, password: false, busy: false, alert: oidcErrorMessage(code, status) });
          return;
        }
        let alert: string;
        if (code) alert = oidcErrorMessage(code, status);
        else if (status === 403) alert = words.WRONG_PASSWORD;
        else if (status === 429) alert = words.TOO_MANY_TRIES;
        else if (transient(result.refusal)) alert = words.SHOW_CODE_UNREACHABLE;
        else alert = oidcErrorMessage(undefined, status);
        show({ ...prove, busy: false, alert });
        return;
      }
      const { id, secret, userCode, serverUrl, expiresInSeconds } = result.data;
      // Closed while it was being made: close it there too.
      if (!current) {
        closeOnServer(id);
        return;
      }
      const server = (serverUrl ?? window.location.origin).replace(/\/+$/, '');
      const host = localHost(server);
      if (host) {
        finish({ step: 'localAddress', host });
        closeOnServer(id);
        return;
      }
      Object.assign(attempt.current, { id, expiresAt: Date.now() + expiresInSeconds * 1000 });
      show({
        step: 'waiting',
        qrText: `${server}/#/link?v=1&s=${secret}`,
        letters: formatLetters(userCode),
        server: server.replace(/^https:\/\//, ''),
        alert: null,
      });
      timer.current = setTimeout(() => void poll(number), POLL_MS);
    },
    [show, finish, closeOnServer, poll],
  );

  /** Asks what the server offers and how this account can prove itself, before any password is asked for. */
  const start = useCallback(
    async () => {
      const old = attempt.current.id;
      const number = next();
      show({ step: 'checking' });
      closeOnServer(old);
      const settings = await ask<{
        deviceLinkSignIn?: boolean;
        oidc: { startUrl: string } | null;
      }>(() => instanceControllerGetPublicSettings({ throwOnError: false }));
      if (attempt.current.number !== number) return;
      if (settings.refusal) {
        show({ step: 'checkFailed' });
        return;
      }
      if (settings.data.deviceLinkSignIn !== true) {
        show({ step: 'off', justNow: false });
        return;
      }
      attempt.current.startUrl = settings.data.oidc?.startUrl ?? null;
      const methods = await ask<{
        hasPassword: boolean;
        passwordSignIn: boolean;
        provider: { linked: boolean; buttonText: string } | null;
      }>(() => authMethodsControllerMethods({ throwOnError: false }));
      if (attempt.current.number !== number) return;
      if (methods.refusal) {
        show({ step: 'checkFailed' });
        return;
      }
      const { hasPassword, passwordSignIn, provider } = methods.data;
      const password = hasPassword && passwordSignIn;
      const providerButton = provider?.linked ? provider.buttonText : null;
      const prove = { step: 'prove', password, providerButton, busy: false, alert: null } as const;
      const proof = readCodeProof();
      if (proof) {
        await make({ oidcFlow: proof.flow, proofNonce: proof.nonce }, prove);
      } else if (!password && providerButton === null) {
        show({ step: 'noWayToProve', passwordsOff: !passwordSignIn });
      } else {
        show(prove);
      }
    },
    [next, show, closeOnServer, make],
  );

  // Back from the provider. A tick late, so a remount in between asks the server nothing twice.
  useEffect(() => {
    const resume = setTimeout(() => {
      if (readCodeProof()) void start();
    }, 0);
    return () => clearTimeout(resume);
  }, [start]);

  const open = useCallback(() => void start(), [start]);

  const prove = useCallback(
    (password: string) => {
      const current = viewRef.current;
      if (current.step !== 'prove' || !current.password || current.busy || password === '') return;
      void make({ password }, current);
    },
    [make],
  );

  const proveAtProvider = useCallback(async () => {
    const current = viewRef.current;
    const { startUrl, number } = attempt.current;
    if (current.step !== 'prove' || current.busy || !startUrl) return;
    show({ ...current, busy: true, alert: null });
    if (goToServer(startUrl, SIGN_IN_METHODS_PATH)) return;
    const nonce = newNonce();
    const result = await ask<{ url: string; flow: string }>(() =>
      oidcControllerStartLinked({
        body: { purpose: 'confirm', confirmFor: 'makeCode', codeChallenge: nonce },
        throwOnError: false,
      }),
    );
    if (attempt.current.number !== number) return;
    if (result.refusal) {
      const { status, code } = result.refusal;
      show({ ...current, busy: false, alert: oidcErrorMessage(code, status || undefined) });
      return;
    }
    rememberAttempt(result.data.flow, { purpose: 'confirm', returnTo: SIGN_IN_METHODS_PATH, codeNonce: nonce });
    leavePage(result.data.url);
  }, [show]);

  // Back from the provider can restore this page as it was left.
  useEffect(() => {
    const restored = (event: PageTransitionEvent) => {
      const current = viewRef.current;
      if (event.persisted && current.step === 'prove') show({ ...current, busy: false });
    };
    window.addEventListener('pageshow', restored);
    return () => window.removeEventListener('pageshow', restored);
  }, [show]);

  const approve = useCallback(async () => {
    const a = attempt.current;
    const current = viewRef.current;
    const { id, number } = a;
    if (current.step !== 'scanned' || current.approving || !current.ready || !current.digits || !id) return;
    const sentBefore = a.approvalSent;
    a.approvalSent = true;
    a.expiresAt = Math.max(a.expiresAt, Date.now() + APPROVED_GRACE_MS);
    show({ ...current, approving: true, alert: null });
    const result = await ask(() => deviceLinkControllerApprove({ path: { id }, throwOnError: false }));
    // Success: the watch hears when the device is in.
    if (a.number !== number || a.closing || !result.refusal) return;
    const { status, code } = result.refusal;
    if (code === ErrorCode.DEVICE_LINK_OFF) {
      finish({ step: 'off', justNow: true });
    } else if (code === ErrorCode.DEVICE_LINK_EXPIRED) {
      // An earlier approval may have arrived, and been used.
      finish(sentBefore ? { step: 'couldNotTell', kind: a.kind } : { step: 'expired' });
    } else if (status === 409) {
      // Approved already: the watch says how it went.
      void poll(number);
    } else {
      // It may have arrived: `approvalSent` stands, and the watch would say so.
      const latest = viewRef.current;
      if (latest.step === 'scanned') show({ ...latest, approving: false, alert: words.SHOW_CODE_UNREACHABLE });
    }
  }, [show, finish, poll]);

  const close = useCallback(async () => {
    const a = attempt.current;
    if (a.closing) return;
    const { id } = a;
    // Giving up: a provider sign-in not sent yet is not kept for later.
    clearCodeProof();
    if (!a.approvalSent || !id) {
      finish({ step: 'closed' });
      closeOnServer(id);
      return;
    }
    a.closing = true;
    const { number } = a;
    const result = await ask(() => deviceLinkControllerRefuse({ path: { id }, throwOnError: false }));
    if (a.number !== number) return;
    if (!result.refusal) {
      finish({ step: 'closed' });
      return;
    }
    const { refusal } = result;
    const over = Date.now() >= a.expiresAt;
    const current = viewRef.current;
    // Too late: it has signed in.
    if (refusal.status === 409) {
      if (current.step === 'scanned') finish({ step: 'done', kind: a.kind, deviceName: current.deviceName });
    } else if (transient(refusal) && !over) {
      a.closing = false;
      if (current.step === 'scanned') show({ ...current, alert: words.SHOW_CODE_UNREACHABLE });
      void poll(number);
    } else {
      // Whatever else was said, nothing says the approval was taken back.
      finish({ step: 'couldNotTell', kind: a.kind });
    }
  }, [finish, closeOnServer, show, poll]);

  return {
    view,
    open,
    prove,
    proveAtProvider: () => void proveAtProvider(),
    approve: () => void approve(),
    close: () => void close(),
  };
}
