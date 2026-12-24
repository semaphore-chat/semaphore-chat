/** The steps for moving to the native desktop app, or for removing this one once that is done. From the kit. */
import { Fragment, type JSX, type ReactNode } from 'react';
import { Button, Dialog, Stack, Text } from '../../../kit';
import { NATIVE_MOVED_TEXT } from '../../../data/nativeMove';
import type { NativePackage } from '../../../types/electron-api';
import { nativeMovePackage } from '../../../utils/nativeApps';

export interface NativeMoveDialogProps {
  package: NativePackage;
  moved: boolean;
  /** Windows: this app's uninstaller. */
  uninstaller?: string;
  open: boolean;
  onClose(): void;
  onDownload(): void;
}

/** A Windows path that wraps after its backslashes; copying it gives the path unchanged. */
function wrappable(path: string): ReactNode {
  return path.split('\\').map((part, index) => (
    // The parts of one fixed path never reorder.
    <Fragment key={index}>
      {index > 0 && (
        <>
          \
          <wbr />
        </>
      )}
      {part}
    </Fragment>
  ));
}

export default function NativeMoveDialog({
  package: pkg,
  moved,
  uninstaller,
  open,
  onClose,
  onDownload,
}: NativeMoveDialogProps): JSX.Element {
  const { install, remove, quit } = nativeMovePackage(pkg);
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
          {uninstaller ? (
            <>
              <Text>Run this file:</Text>
              <Text>{wrappable(uninstaller)}</Text>
              <Text>If it says this app is running, let it close it.</Text>
              <Text>Settings &gt; Apps lists both apps as Semaphore Chat, so use that file.</Text>
            </>
          ) : (
            <>
              <Text>Quit this app first.</Text>
              <Text>{remove}</Text>
            </>
          )}
        </Stack>
      </Dialog>
    );
  }
  const steps = [
    'Download the new app.',
    install,
    'It starts with your server address filled in. Continue, then choose Sign in with browser.',
    quit,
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
