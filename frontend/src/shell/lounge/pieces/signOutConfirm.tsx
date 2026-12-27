/**
 * Sign out, asked first: the kit's confirm host over the app's one sign-out (`data/session`).
 *
 * The frame owns the question once (`SignOutConfirmHost`, above the width switch), and the controls that
 * offer Sign out… (the user card's account menu at compact and wide, the phone's "All communities" sheet)
 * only ask it to open (`useSignOutRequest`, `./signOutRequest`). So the question, and a sign-out that is running, survive the
 * window crossing the phone width, which swaps those controls. Signing out goes to the login page, which
 * takes the question with it.
 */
import { useState, type JSX, type ReactNode } from 'react';
import { Alert, Button, Dialog, useConfirmDestructive } from '../../../kit';
import { onLastDevice, useE2eeSource, useE2eeView } from '../../../data/e2eeDevices';
import * as words from '../../../data/e2eeDeviceWords';
import { useSignOut } from '../../../data/session';
import { SIGN_OUT_DESCRIPTION, SIGN_OUT_LABEL, SIGN_OUT_TITLE } from './signOutText';
import { SignOutRequestContext } from './signOutRequest';

export interface SignOutQuestionHostProps {
  /**
   * What confirming runs: the sign-out (`SignOutConfirmHost`); a story passes one that never settles.
   * `leave` is what encrypted chats have to do on the way (#1576).
   */
  run: (leave?: () => Promise<unknown>) => Promise<void>;
  children: ReactNode;
}

/**
 * The sign-out question, hosted once around `children`. On the last device that
 * can read the encrypted chats it asks what to do with this browser's keys.
 */
export function SignOutQuestionHost({ run, children }: SignOutQuestionHostProps): JSX.Element {
  const view = useE2eeView();
  const source = useE2eeSource();
  const [last, setLast] = useState(false);
  const [leaving, setLeaving] = useState<'keep' | 'delete' | null>(null);
  const { request, dialog } = useConfirmDestructive({
    title: SIGN_OUT_TITLE,
    description: SIGN_OUT_DESCRIPTION,
    confirmLabel: SIGN_OUT_LABEL,
    // The engine decides: it removes this browser, unless that would take the last one.
    run: () => (view.phase === 'off' ? run() : run(() => source.signOut('ask'))),
  });
  const lastDevice = onLastDevice(view);
  const ask = () => (lastDevice ? setLast(true) : request());
  const leave = (choice: 'keep' | 'delete') => {
    setLeaving(choice);
    void run(choice === 'delete' ? () => source.signOut('delete') : undefined).finally(() => {
      setLeaving(null);
      setLast(false);
    });
  };
  const button = (choice: 'keep' | 'delete', label: string) => (
    <Button
      key={choice}
      variant={choice === 'delete' ? 'danger' : 'soft'}
      loading={leaving === choice}
      disabled={leaving !== null && leaving !== choice}
      onClick={() => leave(choice)}
    >
      {label}
    </Button>
  );
  return (
    <SignOutRequestContext value={ask}>
      {children}
      {dialog}
      {last && (
        <Dialog
          open
          onClose={() => leaving === null && setLast(false)}
          title={SIGN_OUT_TITLE}
          actions={[button('keep', words.SIGN_OUT_KEEP), button('delete', words.SIGN_OUT_DELETE)]}
        >
          <Alert severity="warning" announce={false}>
            {words.LAST_DEVICE_WARNING}
          </Alert>
        </Dialog>
      )}
    </SignOutRequestContext>
  );
}

/** The frame's host: the question over the app's sign-out. */
export function SignOutConfirmHost({ children }: { children: ReactNode }): JSX.Element {
  const { signOut } = useSignOut();
  return <SignOutQuestionHost run={signOut}>{children}</SignOutQuestionHost>;
}
