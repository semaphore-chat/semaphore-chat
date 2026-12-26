/** A clip's new name. Left empty, it takes the default for the time it was captured. */
import { useState, type JSX } from 'react';
import { CLIP_NAME_MAX_LENGTH } from '@semaphore-chat/shared';
import { Button, TextField } from '../../../../kit';
import { clipTitle, defaultClipName, type Clip } from '../../../../data/clips';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { AdaptiveDialog } from '../channelAdmin/AdaptiveDialog';

export interface RenameClipDialogProps {
  open: boolean;
  clip: Clip;
  rename(clipId: string, name: string): Promise<void>;
  onClose(): void;
}

export function RenameClipDialog({ open, clip, rename, onClose }: RenameClipDialogProps): JSX.Element {
  const [name, setName] = useState(clipTitle(clip));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | undefined>(undefined);
  const fallback = defaultClipName(new Date(clip.capturedAt));
  const save = async () => {
    setSaving(true);
    setError(undefined);
    try {
      await rename(clip.id, name.trim() || fallback);
      onClose();
    } catch (err) {
      logger.error('Failed to rename clip:', err);
      setError(getErrorMessage(err, "Couldn't rename the clip. Try again."));
    } finally {
      setSaving(false);
    }
  };
  return (
    <AdaptiveDialog
      open={open}
      onClose={onClose}
      title="Rename Clip"
      actions={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" loading={saving} onClick={() => void save()}>
            Save
          </Button>
        </>
      }
    >
      <TextField
        label="Clip name"
        value={name}
        onChange={setName}
        placeholder={fallback}
        error={error}
        maxLength={CLIP_NAME_MAX_LENGTH}
        onKeyDown={(event) => {
          if (event.key === 'Enter' && !saving) void save();
        }}
      />
    </AdaptiveDialog>
  );
}
