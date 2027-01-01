/** "Start over?" for a browser whose person has no other device anymore (#1576). */
import { useEffect, useRef, useState, type FormEvent, type JSX, type ReactNode } from 'react';
import { Alert, Button, Dialog, PasswordField, Skeleton, Stack } from '../../../../kit';
import * as words from '../../../../data/e2eeDeviceWords';
import { useE2eeView } from '../../../../data/e2eeDevices';
import { SHOW_CODE_NO_PROOF } from '../../../../data/deviceLinkWords';
import type { StartOver } from '../../../../data/startOver';

export function StartOverDialog({ startOver }: { startOver: StartOver }): JSX.Element | null {
  const { view } = startOver;
  const hasRecoveryKey = useE2eeView().devices.some((device) => device.role === 'recovery');
  const [password, setPassword] = useState('');
  const field = useRef<HTMLDivElement>(null);
  const busy = view.step === 'prove' && view.busy;
  const { step } = view;

  useEffect(() => {
    if (step === 'closed') setPassword('');
  }, [step]);

  // Also after a wrong password: the field was disabled while it was checked, which drops focus.
  useEffect(() => {
    if (step === 'prove' && !busy) field.current?.querySelector('input')?.focus();
  }, [step, busy]);

  if (view.step === 'closed') return null;

  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    startOver.prove(password);
  };

  let body: ReactNode;
  if (view.step === 'checking') {
    body = (
      <div role="status" aria-label="Checking">
        <Skeleton shape="text" lines={2} />
      </div>
    );
  } else if (view.step === 'failed') {
    body = <Alert severity="danger">{words.FAILED}</Alert>;
  } else {
    body = (
      <form onSubmit={submit}>
        <Stack gap="md">
          {hasRecoveryKey && (
            <Alert severity="info" announce={false}>
              {words.USE_RECOVERY_KEY_IN_APPS}
            </Alert>
          )}
          {view.warn && (
            <Alert severity="warning" announce={false}>
              {hasRecoveryKey ? words.RECOVERY_LOST_TOO : words.CANT_BE_BROUGHT_BACK}
            </Alert>
          )}
          {view.alert !== null && <Alert severity="danger">{view.alert}</Alert>}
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
            <Button variant="soft" fullWidth disabled={view.busy} onClick={startOver.proveAtProvider}>
              {view.providerButton}
            </Button>
          )}
          {!view.password && view.providerButton === null && <Alert severity="danger">{SHOW_CODE_NO_PROOF}</Alert>}
        </Stack>
      </form>
    );
  }

  return (
    <Dialog
      open
      // Once sent it can't be taken back
      onClose={() => !busy && startOver.close()}
      title={words.START_OVER_TITLE}
      actions={[
        <Button key="cancel" variant="ghost" disabled={busy} onClick={startOver.close}>
          Cancel
        </Button>,
        view.step === 'prove' && view.password && (
          <Button key="go" variant="danger" loading={view.busy} disabled={password === ''} onClick={() => submit()}>
            {words.START_OVER}
          </Button>
        ),
      ]}
    >
      {body}
    </Dialog>
  );
}
