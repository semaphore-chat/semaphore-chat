import { useEffect, useId, useLayoutEffect, useRef, type JSX, type KeyboardEvent } from 'react';
import type { CancelReason, Phase } from '../behaviour/confirmDestructive';
import { confirmsPhrase, trimPhrase } from '../behaviour/confirmPhrase';
import { Button } from '../controls/Button';
import { Alert } from '../display/Alert';
import { TextField } from '../fields/TextField';
import { Stack } from '../layout/Stack';
import { Text } from '../typography/Text';
import { Dialog } from './Dialog';

/** A typed confirmation, for a loss too large for one tap (delete a community). */
export interface ConfirmPhrase {
  /** What to type: the thing's name. */
  phrase: string;
  /** What is typed. The caller holds it and clears it when the dialog closes. */
  typed: string;
  onTyped: (typed: string) => void;
  /** Names the field. */
  label: string;
}

export interface ConfirmDialogProps {
  /** `idle` is closed. */
  phase: Phase;
  /** The failure shown in the body while `phase` is `failed`. */
  error: string | null;
  /** Names what is lost: "Delete #general?". */
  title: string;
  /** What goes with it. */
  description: string;
  /** The confirm button, which stays the same on retry. */
  confirmLabel: string;
  onConfirm: () => void;
  /** Cancel, Escape or a press on the dimmed page. */
  onCancel: (reason: CancelReason) => void;
  /**
   * Whether the dialog is on the page. `false`: it went away without an
   * answer (the layer it was opened from closed and took it along, or it left
   * the page). `true`: it is on the page again (that layer reopened).
   */
  onPresence: (present: boolean) => void;
  /** The confirm button works only once the phrase is typed (see `ConfirmPhrase`). */
  phrase?: ConfirmPhrase;
}

/**
 * The dialog a destructive confirmation shows. Use `useConfirmDestructive`,
 * which owns the phase; this is its view, so a story or a test can draw each
 * phase without running anything.
 */
export function ConfirmDialog({
  phase,
  error,
  title,
  description,
  confirmLabel,
  onConfirm,
  onCancel,
  onPresence,
  phrase,
}: ConfirmDialogProps): JSX.Element {
  const working = phase === 'working';
  const confirmed = phrase === undefined || confirmsPhrase(phrase.typed, phrase.phrase);
  const lineId = useId();
  const field = useRef<HTMLInputElement | HTMLTextAreaElement>(null);
  const confirmButton = useRef<HTMLButtonElement>(null);
  const confirmTyped = () => {
    if (working || !confirmed) return;
    // The field locks while the action works: focus moves to the button, not to the page.
    confirmButton.current?.focus();
    onConfirm();
  };
  const onFieldKey = (event: KeyboardEvent) => {
    // The Enter that accepts an IME candidate is not a confirm (Safari: keyCode 229, after composition ended).
    if (event.key !== 'Enter' || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    confirmTyped();
  };
  // A failure that finds the name changed leaves the button disabled: focus goes where the next step is.
  const retype = phase === 'failed' && !confirmed;
  useEffect(() => {
    if (retype) field.current?.focus();
  }, [retype]);
  const alert = phase === 'failed' && error !== null ? <Alert severity="danger">{error}</Alert> : undefined;
  const presence = useRef(onPresence);
  useLayoutEffect(() => {
    presence.current = onPresence;
  });
  // Rendered inside a layer that closes and reopens (a Sheet, a Popover), the dialog can leave the page and come back.
  useEffect(() => {
    presence.current(true);
    return () => presence.current(false);
  }, []);
  return (
    <Dialog
      open={phase !== 'idle'}
      // A layer closed by its parent has gone already: the hook decides what that means for the run.
      onClose={(reason) => (reason === 'parentClosed' ? onPresence(false) : onCancel(reason))}
      title={title}
      description={description}
      initialFocus={phrase === undefined ? undefined : field}
      actions={
        <>
          {/* Unavailable while working, but focusable: focus may sit on it (Safari does not focus a clicked button). */}
          <Button variant="ghost" aria-disabled={working} onClick={() => onCancel('button')}>
            Cancel
          </Button>
          <Button
            ref={confirmButton}
            variant="danger"
            loading={working}
            disabled={!confirmed && !working}
            onClick={phrase === undefined ? onConfirm : confirmTyped}
          >
            {confirmLabel}
          </Button>
        </>
      }
    >
      {phrase === undefined ? (
        alert
      ) : (
        <Stack gap="md">
          {alert}
          <div id={lineId}>
            <Text as="p" preserveSpaces>{`Type \u201c${trimPhrase(phrase.phrase)}\u201d to confirm.`}</Text>
          </div>
          <TextField
            ref={field}
            label={phrase.label}
            value={phrase.typed}
            onChange={phrase.onTyped}
            describedBy={lineId}
            autoComplete="off"
            spellCheck={false}
            disabled={working}
            onKeyDown={onFieldKey}
          />
        </Stack>
      )}
    </Dialog>
  );
}
