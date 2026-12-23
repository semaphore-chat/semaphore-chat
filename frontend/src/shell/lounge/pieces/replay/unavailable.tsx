/** What shows when a replay piece's chunk could not be loaded. Not in those chunks. */
import type { JSX } from 'react';
import { Alert, Button } from '../../../../kit';
import { AdaptiveDialog } from '../channelAdmin/AdaptiveDialog';

export function ClipsUnavailable({ onRetry }: { onRetry(): void }): JSX.Element {
  return (
    <Alert severity="danger" action={{ label: 'Try again', onClick: onRetry }}>
      Couldn&apos;t load clips.
    </Alert>
  );
}

export function CaptureUnavailable({
  open,
  onClose,
  onRetry,
}: {
  open: boolean;
  onClose(): void;
  onRetry(): void;
}): JSX.Element {
  return (
    <AdaptiveDialog
      open={open}
      onClose={onClose}
      title="Capture Replay"
      actions={
        <Button variant="ghost" onClick={onClose}>
          Close
        </Button>
      }
    >
      <Alert severity="danger" action={{ label: 'Try again', onClick: onRetry }}>
        Couldn&apos;t load replay capture.
      </Alert>
    </AdaptiveDialog>
  );
}
