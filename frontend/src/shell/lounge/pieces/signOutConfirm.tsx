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
import { onLastDevice, useE2eeSource, useE2eeView, type E2eeSnapshot } from '../../../data/e2eeDevices';
import * as words from '../../../data/e2eeDeviceWords';
import { useSignOut, type BeforeServerLogout } from '../../../data/session';
import { SIGN_OUT_DESCRIPTION, SIGN_OUT_LABEL, SIGN_OUT_TITLE } from './signOutText';
import { SignOutRequestContext } from './signOutRequest';

export interface SignOutQuestionHostProps {
  /**
   * What confirming runs: the sign-out (`SignOutConfirmHost`); a story passes one that never settles.
   * `leave` is what encrypted chats have to do on the way (#1576).
   */
  run: (leave?: BeforeServerLogout) => Promise<void>;
  children: ReactNode;
}

type Question = 'last' | 'stopped' | 'sending';

const WARNING: Record<Question, string> = {
  last: words.LAST_DEVICE_WARNING,
  stopped: words.MAY_HOLD_ONLY_KEYS,
  sending: words.OLDER_STILL_SENDING,
};

/** What this tab already knows has to be asked about. The server is asked too, on confirming. */
function knownQuestion(view: E2eeSnapshot): Question | null {
  if (onLastDevice(view)) return 'last';
  // Stopped: this browser may hold the only keys to the older messages
  if (view.phase === 'stopped' && (view.why === 'started_over' || view.why === 'forked')) return 'stopped';
  return view.phase === 'listed' && view.devices.some((device) => device.sendingHistory) ? 'sending' : null;
}

/**
 * The sign-out question, hosted once around `children`. When this browser's keys
 * may be needed, it asks what to do with them: on the last device, on a stopped
 * one, and while older messages are being sent.
 */
export function SignOutQuestionHost({ run, children }: SignOutQuestionHostProps): JSX.Element {
  const view = useE2eeView();
  const source = useE2eeSource();
  const [asked, setAsked] = useState<Question | null>(null);
  const [leaving, setLeaving] = useState<'keep' | 'delete' | null>(null);
  const { request, dialog } = useConfirmDestructive({
    title: SIGN_OUT_TITLE,
    description: SIGN_OUT_DESCRIPTION,
    confirmLabel: SIGN_OUT_LABEL,
    run: async () => {
      if (view.phase === 'off') return run();
      // The server's list first: this tab may not have heard that a device left
      const answer = await source.signOut('check').catch(() => null);
      if (answer?.type === 'last_device') return setAsked(view.phase === 'stopped' ? 'stopped' : 'last');
      if (answer?.type === 'sending_history') return setAsked('sending');
      // Leaves only if that still holds then; otherwise the keys stay
      await run(async () => {
        await source.signOut('ask');
      });
    },
  });
  const ask = () => {
    const known = knownQuestion(view);
    if (known) setAsked(known);
    else request();
  };
  const leave = (choice: 'keep' | 'delete') => {
    setLeaving(choice);
    const forget = async () => {
      const answer = await source.signOut('delete');
      if (answer?.type === 'keys_kept') return { notice: words.KEYS_NOT_DELETED };
    };
    void run(choice === 'delete' ? forget : undefined).finally(() => {
      setLeaving(null);
      setAsked(null);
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
      {asked && (
        <Dialog
          open
          onClose={() => leaving === null && setAsked(null)}
          title={SIGN_OUT_TITLE}
          actions={[
            <Button key="cancel" variant="ghost" disabled={leaving !== null} onClick={() => setAsked(null)}>
              Cancel
            </Button>,
            button('keep', words.SIGN_OUT_KEEP),
            button('delete', words.SIGN_OUT_DELETE),
          ]}
        >
          <Alert severity="warning" announce={false}>
            {WARNING[asked]}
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
