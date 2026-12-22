/**
 * The classic shell's look of the move to the native app, from the kit. Loaded on demand (the kit brings its own
 * fonts, which the old shell's first page load must not carry).
 */
import type { JSX } from 'react';
import { Alert, Button, Card, KitProvider, Stack, Text } from '../../kit';
import { NATIVE_MOVE_TEXT, NATIVE_MOVED_TEXT, type NativeMoveNotice } from '../../data/nativeMove';
import { useAppearance } from '../../hooks/useAppearance';
import NativeMoveDialog, { type NativeMoveDialogProps } from '../../shell/lounge/pieces/NativeMoveDialog';

export type NativeMoveClassicProps =
  | { kind: 'offer'; notice: NativeMoveNotice }
  | { kind: 'card'; moved: boolean; onOpen(): void }
  | { kind: 'dialog'; dialog: NativeMoveDialogProps };

function Content(props: NativeMoveClassicProps): JSX.Element {
  if (props.kind === 'dialog') return <NativeMoveDialog {...props.dialog} />;
  if (props.kind === 'offer') {
    const { text, actionLabel, onAction, onLater } = props.notice;
    return (
      <Alert
        severity="info"
        action={{ label: actionLabel, onClick: onAction }}
        secondaryAction={{ label: 'Later', onClick: onLater }}
        announce={false}
      >
        {text}
      </Alert>
    );
  }
  return (
    <Card>
      <Text variant="title" as="h2">
        New desktop app
      </Text>
      <Text tone="secondary">
        {props.moved ? NATIVE_MOVED_TEXT : NATIVE_MOVE_TEXT}
      </Text>
      <Stack direction="row" gap="sm" wrap>
        <Button variant="primary" onClick={props.onOpen}>
          {props.moved ? 'How to remove it' : 'Get the new app'}
        </Button>
      </Stack>
    </Card>
  );
}

export default function NativeMoveClassic(props: NativeMoveClassicProps): JSX.Element {
  const { baseColor, mode, intensity } = useAppearance();
  return (
    <KitProvider base={baseColor} mode={mode} intensity={intensity}>
      <Content {...props} />
    </KitProvider>
  );
}
