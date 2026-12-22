/** The steps for moving to the native desktop app, or for removing this one once that is done. From the kit. */
import type { JSX } from 'react';
import { Button, Dialog, Stack, Text } from '../../../kit';
import { NATIVE_MOVED_TEXT } from '../../../data/nativeMove';
import type { NativePackage } from '../../../types/electron-api';
import { nativeMovePackage } from '../../../utils/nativeApps';

export interface NativeMoveDialogProps {
  package: NativePackage;
  moved: boolean;
  open: boolean;
  onClose(): void;
  onDownload(): void;
}

export default function NativeMoveDialog({
  package: pkg,
  moved,
  open,
  onClose,
  onDownload,
}: NativeMoveDialogProps): JSX.Element {
  const { install, remove } = nativeMovePackage(pkg);
  if (moved) {
    return (
      <Dialog
        open={open}
        onClose={onClose}
        title="Remove the old app"
        description={NATIVE_MOVED_TEXT}
        actions={<Button onClick={onClose}>Close</Button>}
      >
        <Stack gap="sm">
          <Text>Quit this app first.</Text>
          <Text>{remove}</Text>
        </Stack>
      </Dialog>
    );
  }
  const steps = [
    'Download the new app.',
    install,
    'It starts with your server address filled in. Continue, then choose Sign in with browser.',
    'Quit this app, so you are not notified twice.',
  ];
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Get the new app"
      description="Your sound settings carry over. Send or copy anything you haven't sent yet."
      size="md"
      actions={
        <>
          <Button variant="text" onClick={onClose}>
            Close
          </Button>
          <Button variant="primary" onClick={onDownload}>
            Download
          </Button>
        </>
      }
    >
      <Stack gap="sm">
        {steps.map((step, index) => (
          <Text key={step}>{`${index + 1}. ${step}`}</Text>
        ))}
      </Stack>
    </Dialog>
  );
}
