/**
 * Signing in with a code (`/#/link`, #1170): the device that isn't signed in types or scans the code a signed-in
 * one shows, then waits for it to approve. Everything that happens is data/codeSignIn's; `LinkCard` draws a step.
 */
import { useEffect, useRef, useState, type FormEvent, type JSX, type ReactNode } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import {
  Alert,
  Button,
  SingleColumn,
  Spinner,
  Stack,
  Text,
  TextField,
  VideoPreview,
  useAnnounce,
} from '../../../kit';
import { safeReturnTo, usePublicSettings, type LoginLocationState } from '../../../data/auth';
import { useCodeSignIn, type CameraStatus, type CodeSignIn, type CodeSignInView } from '../../../data/codeSignIn';
import * as words from '../../../data/deviceLinkWords';
import { safeLoginReturnTo } from '../../../utils/desktopLogin';
import { forgetOpenedLink, formatTypedCode } from '../../../utils/signInLink';
import { loadLoungeRoot } from '../../loungeRootChunk';

const CAMERA_FAILURES: Partial<Record<CameraStatus, string>> = {
  refused: words.SCAN_CAMERA_NEEDED,
  none: words.SCAN_CAMERA_NONE,
  busy: words.SCAN_CAMERA_IN_USE,
  failed: words.SCAN_CAMERA_FAILED,
};

/** One text node, so a long unbroken address wraps inside the column. */
const wrapping = (text: string): ReactNode => <span style={{ overflowWrap: 'anywhere' }}>{text}</span>;

function title(view: CodeSignInView): string {
  switch (view.step) {
    case 'signedIn':
      return words.ALREADY_SIGNED_IN;
    case 'scan':
      return words.SCAN_A_CODE;
    case 'confirm':
      return words.signInTo(view.server);
    case 'connecting':
      return words.connectingTo(view.server);
    case 'waiting':
      return words.CODE_APPROVE_TITLE;
    case 'signingIn':
    case 'done':
      return words.CODE_SIGNING_IN;
    default:
      return words.CODE_SWITCH;
  }
}

/** What a screen reader hears when the step changes. */
function spoken(view: CodeSignInView): string {
  if (view.step !== 'waiting') return title(view);
  return `${title(view)}. ${words.CODE_SAME_DIGITS} ${words.spokenDigits(view.digits)}`;
}

export interface LinkCardProps {
  link: CodeSignIn;
  brand?: string;
  /** "Use a password" and "Cancel" on a link. */
  onPassword(): void;
  onOpenApp(): void;
}

export function LinkCard({ link, brand, onPassword, onOpenApp }: LinkCardProps): JSX.Element {
  const { view } = link;
  const [typed, setTyped] = useState('');
  const field = useRef<HTMLInputElement | HTMLTextAreaElement>(null);
  const announce = useAnnounce();
  const announced = useRef(view.step);

  useEffect(() => {
    if (announced.current === view.step) return;
    announced.current = view.step;
    announce(spoken(view));
    // The code that didn't work is typed again from nothing.
    if (view.step === 'failed') setTyped('');
    if (view.step === 'enter') field.current?.focus();
  }, [view, announce]);

  const password = (
    <Button variant="text" size="lg" fullWidth onClick={onPassword}>
      {link.passwordSignIn ? words.USE_A_PASSWORD : words.BACK_TO_SIGN_IN}
    </Button>
  );
  const cancel = (
    <Button variant="soft" size="lg" fullWidth onClick={link.restart}>
      {words.CANCEL}
    </Button>
  );

  let lead: ReactNode;
  let body: ReactNode;
  let footer: ReactNode = <Stack gap="xs">{password}</Stack>;

  switch (view.step) {
    case 'checking':
    case 'signingIn':
    case 'done':
      body = (
        <Stack gap="md" align="start">
          <Spinner size="lg" label={title(view)} />
        </Stack>
      );
      footer = undefined;
      break;
    case 'signedIn':
      body = (
        <Button variant="primary" size="lg" fullWidth onClick={onOpenApp}>
          {words.OPEN_SEMAPHORE}
        </Button>
      );
      footer = undefined;
      break;
    case 'unavailable':
      body = (
        <Stack gap="md">
          <Alert severity={view.retry ? 'danger' : 'info'}>{wrapping(view.message)}</Alert>
          {view.retry && (
            <Button variant="primary" size="lg" fullWidth onClick={link.retry}>
              {words.CODE_TRY_AGAIN}
            </Button>
          )}
        </Stack>
      );
      break;
    case 'enter': {
      const submit = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        link.submit(typed);
      };
      lead = words.TYPE_PROMPT;
      body = (
        <form onSubmit={submit} noValidate>
          <Stack gap="md">
            {view.insecure && <Alert severity="warning">{words.CODE_PLAIN_HTTP}</Alert>}
            <TextField
              ref={field}
              label={words.CODE_FIELD}
              value={typed}
              onChange={(value) => setTyped(formatTypedCode(value))}
              error={view.alert ?? undefined}
              autoComplete="off"
              spellCheck={false}
              name="code"
            />
            <Button type="submit" variant="primary" size="lg" fullWidth>
              {words.CODE_CONTINUE}
            </Button>
            {view.canScan && (
              <Button variant="soft" size="lg" fullWidth onClick={link.scan}>
                {words.SCAN_A_CODE}
              </Button>
            )}
          </Stack>
        </form>
      );
      break;
    }
    case 'scan': {
      const failure = CAMERA_FAILURES[view.camera];
      lead = failure ? undefined : words.SCAN_PROMPT;
      body = (
        <Stack gap="md">
          {failure ? (
            <Alert severity="warning">{failure}</Alert>
          ) : (
            <VideoPreview
              label={words.SCAN_CAMERA}
              videoRef={link.videoRef}
              busy={view.camera === 'starting'}
              busyLabel={words.SCAN_CAMERA_STARTING}
            />
          )}
          {view.hint && !failure && <Alert severity="warning">{wrapping(view.hint)}</Alert>}
          <Button variant={failure ? 'primary' : 'soft'} size="lg" fullWidth onClick={link.restart}>
            {words.TYPE_THE_CODE}
          </Button>
        </Stack>
      );
      break;
    }
    case 'confirm':
      lead = words.CODE_OPENED;
      body = (
        <Stack gap="md">
          {view.insecure && <Alert severity="warning">{words.CODE_PLAIN_HTTP}</Alert>}
          <Text as="p">{words.CODE_WHOSE_ACCOUNT}</Text>
          {view.android && (
            <Button variant="primary" size="lg" fullWidth onClick={link.openInApp}>
              {words.CODE_OPEN_IN_APP}
            </Button>
          )}
          <Button variant={view.android ? 'soft' : 'primary'} size="lg" fullWidth onClick={link.signInHere}>
            {view.android ? words.CODE_SIGN_IN_IN_BROWSER : words.CODE_SIGN_IN_HERE}
          </Button>
          {view.iPhone && (
            <Text variant="meta" tone="secondary" as="p">
              {words.CODE_HOME_SCREEN}
            </Text>
          )}
        </Stack>
      );
      footer = (
        <Stack gap="xs">
          <Button variant="text" size="lg" fullWidth onClick={onPassword}>
            {words.CANCEL}
          </Button>
        </Stack>
      );
      break;
    case 'connecting':
      body = (
        <Stack gap="md">
          {view.alert ? (
            <Alert severity="warning">{wrapping(view.alert)}</Alert>
          ) : (
            <Spinner size="lg" label={words.connectingTo(view.server)} />
          )}
          {cancel}
        </Stack>
      );
      footer = undefined;
      break;
    case 'waiting':
      lead = words.CODE_SAME_DIGITS;
      body = (
        <Stack gap="md">
          {view.alert && <Alert severity="warning">{wrapping(view.alert)}</Alert>}
          <div style={{ textAlign: 'center' }}>
            <Text variant="title" as="p">
              {view.digits}
            </Text>
            <Text tone="secondary" as="p">
              {wrapping(view.server)}
            </Text>
            <Text variant="meta" tone="secondary" as="p">
              {words.timeLeft(view.secondsLeft)}
            </Text>
          </div>
          {cancel}
        </Stack>
      );
      footer = undefined;
      break;
    case 'failed':
      body = (
        <Stack gap="md">
          <Alert severity="danger">{wrapping(view.message)}</Alert>
          <Button variant="primary" size="lg" fullWidth onClick={link.restart}>
            {words.CODE_TRY_AGAIN}
          </Button>
        </Stack>
      );
      break;
  }

  return (
    <SingleColumn brand={brand} title={title(view)} lead={lead} footer={footer}>
      {body}
    </SingleColumn>
  );
}

export function LinkScreen(): JSX.Element {
  const link = useCodeSignIn();
  const settings = usePublicSettings();
  const navigate = useNavigate();
  const state = useLocation().state as LoginLocationState | null;
  const returnTo = safeLoginReturnTo(state?.returnTo) ?? safeReturnTo(state?.returnTo);
  const done = link.view.step === 'done';

  // Leaving the page drops a link it still holds. Looked at a moment later: StrictMode mounts twice.
  const here = useRef(false);
  useEffect(() => {
    here.current = true;
    return () => {
      here.current = false;
      queueMicrotask(() => {
        if (!here.current) forgetOpenedLink();
      });
    };
  }, []);

  useEffect(() => {
    if (!done) return;
    // The signed-in shell's chunk, as after a password sign-in.
    void loadLoungeRoot().catch(() => undefined);
    navigate(returnTo ?? '/', { replace: true });
  }, [done, navigate, returnTo]);

  return (
    <LinkCard
      link={link}
      brand={settings?.name || undefined}
      onPassword={() => {
        link.forget();
        // Not on to the provider by itself: the password form was asked for.
        navigate('/login?autoLaunch=0', { replace: true, state: returnTo ? { returnTo } : undefined });
      }}
      onOpenApp={() => navigate(returnTo ?? '/', { replace: true })}
    />
  );
}
