/**
 * Settings > Sessions > "Sign in on your phone" (#1170): the row and its dialog. The steps are
 * `data/deviceLink`, the words `data/deviceLinkWords`.
 */
import { useEffect, useRef, useState, type FormEvent, type JSX, type ReactNode } from 'react';
import {
  Alert,
  Button,
  Dialog,
  ListRow,
  PasswordField,
  QrCode,
  Skeleton,
  Stack,
  Text,
  useAnnounce,
  useToasts,
} from '../../../../kit';
import { usePublicSettings } from '../../../../data/auth';
import type { ShowCode, ShowCodeView } from '../../../../data/deviceLink';
import * as words from '../../../../data/deviceLinkWords';
import { copyToClipboard } from '../../../../utils/clipboard';
import { logger } from '../../../../utils/logger';

/** The row above the devices; not there when the server doesn't offer the codes. */
export function ShowCodeRow({ code }: { code: ShowCode }): JSX.Element | null {
  if (usePublicSettings()?.deviceLinkSignIn !== true) return null;
  return (
    <ListRow
      wrap
      primary={words.SHOW_CODE_TITLE}
      secondary={words.SHOW_CODE_ROW_HINT}
      trailing={
        <Button variant="soft" onClick={code.open}>
          {words.SHOW_CODE}
        </Button>
      }
    />
  );
}

/** Centred lines; a long address or name has no spaces to wrap at. */
function Centred({ children }: { children: ReactNode }): JSX.Element {
  return <div style={{ textAlign: 'center', overflowWrap: 'anywhere' }}>{children}</div>;
}

function titleOf(view: ShowCodeView): string {
  switch (view.step) {
    case 'waiting':
      return words.SHOW_CODE_SCAN;
    case 'scanned':
      return words.confirmTitle(view.kind);
    case 'done':
      return words.signedInTitle(view.kind);
    case 'expired':
      return words.SHOW_CODE_EXPIRED;
    case 'couldNotTell':
      return words.unknownTitle(view.kind);
    case 'localAddress':
      return words.SHOW_CODE_LOCAL;
    default:
      return words.SHOW_CODE_TITLE;
  }
}

/** What a step that appears in an open dialog says aloud. */
function announcementOf(view: ShowCodeView, title: string): string | null {
  switch (view.step) {
    case 'scanned': {
      const asks = `${title} ${words.wantsIn(view.deviceName)}`;
      return view.digits ? `${asks} ${words.sameDigits(view.kind)} ${words.spokenDigits(view.digits)}` : asks;
    }
    case 'noWayToProve':
      return view.passwordsOff ? words.SHOW_CODE_NO_PROOF_PASSWORDS_OFF : words.SHOW_CODE_NO_PROOF;
    case 'done':
    case 'expired':
    case 'couldNotTell':
      return title;
    default:
      return null;
  }
}

export function ShowCodeDialog({ code, onSeeDevices }: { code: ShowCode; onSeeDevices: () => void }): JSX.Element {
  const { view } = code;
  const toasts = useToasts();
  const announce = useAnnounce();
  const [password, setPassword] = useState('');
  const refuse = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLDivElement>(null);
  const { step } = view;
  const title = titleOf(view);
  const busy = view.step === 'prove' && view.busy;
  const announcement = announcementOf(view, title);

  // The code can arrive long after the dialog opened: say what it asks now.
  useEffect(() => {
    if (announcement !== null) announce(announcement);
  }, [announcement, announce]);

  // A stray Enter must refuse, never approve, wherever focus was when the phone scanned.
  useEffect(() => {
    if (step === 'scanned') refuse.current?.focus();
    if (step === 'closed' || step === 'waiting') setPassword('');
  }, [step]);

  // Also after a wrong password: the field was disabled while it was checked, which drops focus.
  useEffect(() => {
    if (step === 'prove' && !busy) field.current?.querySelector('input')?.focus();
  }, [step, busy]);

  const copy = async (letters: string) => {
    try {
      await copyToClipboard(letters);
      toasts.show({ id: 'show-code', tone: 'positive', message: 'Copied the code' });
    } catch (error) {
      logger.error('Copying the sign-in code failed:', error instanceof Error ? error.name : 'unknown');
      toasts.show({ id: 'show-code', tone: 'danger', message: "Couldn't copy the code. Type it instead." });
    }
  };

  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    code.prove(password);
  };

  const cancel = (
    <Button key="cancel" variant="ghost" onClick={code.close}>
      Cancel
    </Button>
  );
  const closeButton = (label: string) => (
    <Button key="close" variant="primary" onClick={code.close}>
      {label}
    </Button>
  );
  const again = (label: string) => (
    <Button key="again" variant="primary" onClick={code.open}>
      {label}
    </Button>
  );

  let body: ReactNode;
  let actions: ReactNode;
  switch (view.step) {
    case 'closed':
    case 'checking':
      body = (
        <div role="status" aria-label="Checking">
          <Skeleton shape="text" lines={2} />
        </div>
      );
      actions = cancel;
      break;
    case 'checkFailed':
      body = <Alert severity="danger">{words.SHOW_CODE_UNREACHABLE}</Alert>;
      actions = [cancel, again(words.SHOW_CODE)];
      break;
    case 'off':
      body = <Text as="p">{view.justNow ? words.SHOW_CODE_JUST_OFF : words.SHOW_CODE_OFF}</Text>;
      actions = closeButton('Close');
      break;
    case 'noWayToProve':
      body = <Text as="p">{view.passwordsOff ? words.SHOW_CODE_NO_PROOF_PASSWORDS_OFF : words.SHOW_CODE_NO_PROOF}</Text>;
      actions = closeButton('Close');
      break;
    case 'localAddress':
      body = <Text as="p">{words.addressIsLocal(view.host)}</Text>;
      actions = closeButton('Close');
      break;
    case 'prove':
      body = (
        <form onSubmit={submit}>
          <Stack gap="md">
            {view.alert !== null && <Alert severity="danger">{view.alert}</Alert>}
            <Text as="p">{view.password ? words.SHOW_CODE_PROVE : words.SHOW_CODE_PROVE_AT_PROVIDER}</Text>
            {view.password && (
              <div ref={field}>
                <PasswordField
                  label="Password"
                  value={password}
                  onChange={setPassword}
                  autoComplete="current-password"
                  name="password"
                  disabled={view.busy}
                />
              </div>
            )}
            {view.providerButton !== null && (
              <Button variant="soft" fullWidth disabled={view.busy} onClick={code.proveAtProvider}>
                {view.providerButton}
              </Button>
            )}
          </Stack>
        </form>
      );
      actions = [
        cancel,
        view.password && (
          <Button key="show" variant="primary" loading={view.busy} disabled={password === ''} onClick={() => submit()}>
            {words.SHOW_CODE}
          </Button>
        ),
      ];
      break;
    case 'waiting':
      body = (
        <Stack gap="md">
          {view.alert !== null && <Alert severity="warning">{view.alert}</Alert>}
          <Text as="p">{words.SHOW_CODE_SCAN_BODY}</Text>
          <div style={{ display: 'flex', justifyContent: 'center' }}>
            <QrCode text={view.qrText} label={words.codeLabel(view.letters)} />
          </div>
          <Centred>
            <Text as="p" tone="secondary">
              {words.SHOW_CODE_TYPE_INSTEAD}
            </Text>
            <Text as="p" variant="bodyStrong">
              {view.server}
            </Text>
            <Text as="p" variant="title">
              {view.letters}
            </Text>
            <Text as="p" variant="meta" tone="secondary">
              {words.SHOW_CODE_LIFE}
            </Text>
          </Centred>
        </Stack>
      );
      actions = [
        cancel,
        <Button key="copy" variant="soft" onClick={() => void copy(view.letters)}>
          {words.COPY_CODE}
        </Button>,
      ];
      break;
    case 'scanned':
      body = (
        <Stack gap="md">
          {view.alert !== null && <Alert severity="warning">{view.alert}</Alert>}
          <div style={{ overflowWrap: 'anywhere' }}>
            <Text as="p">{words.wantsIn(view.deviceName)}</Text>
          </div>
          {view.digits !== '' && (
            <Centred>
              <Text as="p" variant="title">
                {view.digits}
              </Text>
              <Text as="p" tone="secondary">
                {words.sameDigits(view.kind)}
              </Text>
            </Centred>
          )}
          <Alert severity="warning">{words.approveWarning(view.kind)}</Alert>
        </Stack>
      );
      actions = [
        <Button key="refuse" ref={refuse} variant="ghost" onClick={code.close}>
          {words.SHOW_CODE_REFUSE}
        </Button>,
        view.digits !== '' && (
          <Button
            key="approve"
            variant="primary"
            loading={view.approving}
            aria-disabled={!view.ready}
            onClick={code.approve}
          >
            {words.approveWords(view.kind)}
          </Button>
        ),
      ];
      break;
    case 'done':
      body = (
        <div style={{ overflowWrap: 'anywhere' }}>
          <Text as="p">{words.nowListed(view.deviceName)}</Text>
        </div>
      );
      actions = closeButton('Done');
      break;
    case 'expired':
      body = <Text as="p">{words.SHOW_CODE_EXPIRED_BODY}</Text>;
      actions = [cancel, again(words.SHOW_NEW_CODE)];
      break;
    case 'couldNotTell':
      body = <Text as="p">{words.SHOW_CODE_UNKNOWN_BODY}</Text>;
      actions = (
        <Button
          variant="primary"
          onClick={() => {
            code.close();
            onSeeDevices();
          }}
        >
          {words.SEE_DEVICES}
        </Button>
      );
      break;
  }

  return (
    <Dialog
      open={view.step !== 'closed'}
      onClose={(reason) => {
        // A stray press beside the box must not drop a code a phone is reading.
        if (reason === 'scrim' && (step === 'waiting' || step === 'scanned')) return;
        code.close();
      }}
      title={title}
      actions={actions}
    >
      {body}
    </Dialog>
  );
}
