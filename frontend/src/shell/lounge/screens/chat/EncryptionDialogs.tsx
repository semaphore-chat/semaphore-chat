/** The questions of an encrypted chat (#1576): a Dialog, on a phone a Sheet. */
import type { JSX } from 'react';
import { Alert, Button, Text, type ButtonVariant } from '../../../../kit';
import * as words from '../../../../data/chat/encryptionWords';
import * as deviceWords from '../../../../data/e2eeDeviceWords';
import { AdaptiveDialog } from '../../pieces/channelAdmin/AdaptiveDialog';

interface QuestionProps {
  open: boolean;
  onClose(): void;
}

function Question({
  open,
  onClose,
  title,
  confirm,
  look = 'primary',
  onConfirm,
  body,
  warning,
  note,
}: QuestionProps & {
  title: string;
  confirm: string;
  look?: ButtonVariant;
  onConfirm(): void;
  body: string;
  warning?: string;
  note?: string;
}): JSX.Element {
  return (
    <AdaptiveDialog
      open={open}
      onClose={onClose}
      title={title}
      actions={
        <>
          <Button variant="soft" onClick={onClose}>
            {words.CANCEL}
          </Button>
          <Button
            variant={look}
            onClick={() => {
              onClose();
              onConfirm();
            }}
          >
            {confirm}
          </Button>
        </>
      }
    >
      <Text as="p">{body}</Text>
      {warning !== undefined && (
        <Alert severity="info" announce={false}>
          {warning}
        </Alert>
      )}
      {note !== undefined && (
        <Text as="p" variant="meta" tone="secondary">
          {note}
        </Text>
      )}
    </AdaptiveDialog>
  );
}

export function TurnOnDialog({ name, onConfirm, ...props }: QuestionProps & { name: string; onConfirm(): void }) {
  return (
    <Question
      {...props}
      title={words.ASK_ON_TITLE}
      body={words.askOnBody(name)}
      warning={words.KEEP_A_COPY}
      note={words.askOnTold(name)}
      confirm={words.ASK_ON_BUTTON}
      onConfirm={onConfirm}
    />
  );
}

export function TurnOffDialog({ name, onConfirm, ...props }: QuestionProps & { name: string; onConfirm(): void }) {
  return (
    <Question
      {...props}
      title={words.ASK_OFF_TITLE}
      body={words.ASK_OFF_BODY}
      note={words.askOffTold(name)}
      confirm={words.TURN_OFF}
      look="danger"
      onConfirm={onConfirm}
    />
  );
}

export function CallDialog({ name, onConfirm, ...props }: QuestionProps & { name: string; onConfirm(): void }) {
  return <Question {...props} title={words.callTitle(name)} body={words.CALL_BODY} confirm={words.START_CALL} onConfirm={onConfirm} />;
}

/** Something to read, with one button. */
export function NoteDialog({ title, lines, open, onClose }: QuestionProps & { title: string; lines: readonly string[] }): JSX.Element {
  return (
    <AdaptiveDialog
      open={open}
      onClose={onClose}
      title={title}
      actions={
        <Button variant="primary" onClick={onClose}>
          {words.GOT_IT}
        </Button>
      }
    >
      {lines.map((line) => (
        <Text as="p" key={line}>
          {line}
        </Text>
      ))}
    </AdaptiveDialog>
  );
}

export function StartedOverDialog({ name, ...props }: QuestionProps & { name: string }): JSX.Element {
  return <NoteDialog {...props} title={words.startedOverTitle(name)} lines={[words.startedOverBody(name), words.STARTED_OVER_ASK]} />;
}

/** "It wasn't me": somebody else may be signed in, so their way in is closed before starting over. */
export function NotMeDialog({
  open,
  onClose,
  onDevices,
  onStartOver,
}: QuestionProps & { onDevices(): void; onStartOver(): void }) {
  const then = (next: () => void) => () => {
    onClose();
    next();
  };
  return (
    <AdaptiveDialog
      open={open}
      onClose={onClose}
      title={words.NOT_ME_TITLE}
      actions={
        <>
          <Button variant="soft" onClick={then(onStartOver)}>
            {deviceWords.START_OVER}
          </Button>
          <Button variant="primary" onClick={then(onDevices)}>
            {words.SEE_DEVICES}
          </Button>
        </>
      }
    >
      <Text as="p">{words.NOT_ME_BODY}</Text>
    </AdaptiveDialog>
  );
}

/** `name` null: the devices are my own. */
export function UseDevicesDialog({ name, onConfirm, ...props }: QuestionProps & { name: string | null; onConfirm(): void }) {
  return (
    <Question
      {...props}
      title={words.USE_SERVER_DEVICES}
      body={words.useDevicesWarning(name)}
      confirm={words.USE_THEM}
      onConfirm={onConfirm}
    />
  );
}
