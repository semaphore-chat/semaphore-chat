/**
 * "I don't have my other devices" on a browser that waits (#1576): the person
 * proves it is them, with the password or at the provider, and the engine
 * starts a new list with new keys.
 *
 * The password lives in this hook's memory only until it is sent.
 *
 * Headless: no UI imports.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { ErrorCode } from '@semaphore-chat/shared';
import {
  authMethodsControllerMethods,
  instanceControllerGetPublicSettings,
  oidcControllerStartLinked,
} from '../api-client/sdk.gen';
import { leavePage } from '../utils/leavePage';
import { ask } from './deviceLink';
import { SHOW_CODE_UNREACHABLE, TOO_MANY_TRIES, WRONG_PASSWORD } from './deviceLinkWords';
import { useE2eeSource, useE2eeView, type ListProof, type TapAnswer } from './e2eeDevices';
import { CLOCK_WRONG, FAILED } from './e2eeDeviceWords';
import { clearListProof, goToServer, oidcErrorMessage, readListProof, rememberAttempt } from './oidc';
import { SIGN_IN_METHODS_PATH } from './signInMethods';

export type StartOverView =
  | { step: 'closed' }
  | { step: 'checking' }
  | { step: 'failed' }
  | {
      step: 'prove';
      /** Whether something was ever sealed to the list being replaced. */
      warn: boolean;
      password: boolean;
      providerButton: string | null;
      busy: boolean;
      alert: string | null;
    };

export interface StartOver {
  view: StartOverView;
  open(): void;
  prove(password: string): void;
  proveAtProvider(): void;
  close(): void;
}

/** Whether "I don't have my other devices" has anything to do here. */
export function useCanStartOver(): boolean {
  const view = useE2eeView();
  return view.phase === 'waiting' || (view.phase === 'starting' && view.startingOver);
}

function alertFor(answer: TapAnswer | null): string {
  if (answer?.type === 'clock_wrong') return CLOCK_WRONG;
  if (answer?.type !== 'refused') return FAILED;
  const { status, code } = answer;
  if (status === null) return SHOW_CODE_UNREACHABLE;
  if (status === 429) return TOO_MANY_TRIES;
  if (code === ErrorCode.PASSWORD_SIGN_IN_OFF) return oidcErrorMessage(code, status);
  if (status === 403) return code?.startsWith('OIDC_') ? oidcErrorMessage(code, status) : WRONG_PASSWORD;
  return FAILED;
}

function newNonce(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(32));
  return btoa(String.fromCharCode(...bytes)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

export function useStartOver(): StartOver {
  const source = useE2eeSource();
  const ready = useCanStartOver();
  const [view, setState] = useState<StartOverView>({ step: 'closed' });
  const viewRef = useRef(view);
  const attempt = useRef(0);
  const startUrl = useRef<string | null>(null);

  const show = useCallback((next: StartOverView) => {
    viewRef.current = next;
    setState(next);
  }, []);

  const send = useCallback(
    async (proof: ListProof, prove: Extract<StartOverView, { step: 'prove' }>) => {
      const number = attempt.current;
      show({ ...prove, busy: true, alert: null });
      const answer = await source.startOver(proof).catch(() => null);
      if (attempt.current !== number) return;
      // `stale`: a yes came meanwhile, there is nothing to start over
      if (answer?.type === 'done' || answer?.type === 'stale') show({ step: 'closed' });
      else show({ ...prove, busy: false, alert: alertFor(answer) });
    },
    [source, show],
  );

  const open = useCallback(async () => {
    const number = ++attempt.current;
    show({ step: 'checking' });
    const [settings, methods, question] = await Promise.all([
      ask<{ oidc: { startUrl: string } | null }>(() => instanceControllerGetPublicSettings({ throwOnError: false })),
      ask<{
        hasPassword: boolean;
        passwordSignIn: boolean;
        provider: { linked: boolean; buttonText: string } | null;
      }>(() => authMethodsControllerMethods({ throwOnError: false })),
      source.startOver(null).catch(() => null),
    ]);
    if (attempt.current !== number) return;
    if (settings.refusal || methods.refusal || question?.type !== 'needs_proof') {
      show({ step: 'failed' });
      return;
    }
    startUrl.current = settings.data.oidc?.startUrl ?? null;
    const { hasPassword, passwordSignIn, provider } = methods.data;
    const prove = {
      step: 'prove',
      warn: question.warn,
      password: hasPassword && passwordSignIn,
      providerButton: provider?.linked ? provider.buttonText : null,
      busy: false,
      alert: null,
    } as const;
    const proof = readListProof();
    if (proof) {
      // Sent now, so used up: the server takes it once
      clearListProof();
      await send({ oidcFlow: proof.flow, proofNonce: proof.nonce }, prove);
    } else {
      show(prove);
    }
  }, [source, show, send]);

  // Back from the provider: go on once this browser has read where it stands.
  const resume = ready && view.step === 'closed';
  useEffect(() => {
    if (!resume) return;
    const timer = setTimeout(() => {
      if (readListProof()) void open();
    }, 0);
    return () => clearTimeout(timer);
  }, [resume, open]);

  const prove = useCallback(
    (password: string) => {
      const current = viewRef.current;
      if (current.step !== 'prove' || !current.password || current.busy || password === '') return;
      void send({ password }, current);
    },
    [send],
  );

  const proveAtProvider = useCallback(async () => {
    const current = viewRef.current;
    const url = startUrl.current;
    const number = attempt.current;
    if (current.step !== 'prove' || current.busy || !url) return;
    show({ ...current, busy: true, alert: null });
    if (goToServer(url, SIGN_IN_METHODS_PATH)) return;
    const nonce = newNonce();
    const result = await ask<{ url: string; flow: string }>(() =>
      oidcControllerStartLinked({
        body: { purpose: 'confirm', confirmFor: 'e2eeList', codeChallenge: nonce },
        throwOnError: false,
      }),
    );
    if (attempt.current !== number) return;
    if (result.refusal) {
      const { status, code } = result.refusal;
      show({ ...current, busy: false, alert: oidcErrorMessage(code, status || undefined) });
      return;
    }
    rememberAttempt(result.data.flow, {
      purpose: 'confirm',
      returnTo: SIGN_IN_METHODS_PATH,
      codeNonce: nonce,
      proofFor: 'e2eeList',
    });
    leavePage(result.data.url);
  }, [show]);

  const close = useCallback(() => {
    attempt.current += 1;
    clearListProof();
    show({ step: 'closed' });
  }, [show]);

  return { view, open: () => void open(), prove, proveAtProvider: () => void proveAtProvider(), close };
}
