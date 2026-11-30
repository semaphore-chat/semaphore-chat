/**
 * "Delete community" (C4 U3a): the question, and the community's name typed to mean it, as Discord's "Delete Server".
 * Shown only with `DELETE_COMMUNITY`; the server checks it again. On success the community is gone for everyone and
 * the user lands home.
 */
import { useState, type JSX } from 'react';
import { Alert, Button, Dialog, Stack, TextField } from '../../../../kit';
import { useDeleteCommunity } from '../../../../data/communitySettings';
import { logger } from '../../../../utils/logger';

/** Pure: the typed name matches (trimmed, as names are saved; NFC, so a decomposed accent matches too). */
export const nameConfirmed = (typed: string, name: string): boolean =>
  typed.trim().normalize('NFC') === name.trim().normalize('NFC') && name.trim() !== '';

export interface DeleteCommunityDialogProps {
  communityId: string;
  name: string;
  open: boolean;
  onClose(): void;
  /** The community is gone: leave its screens. */
  onDeleted(): void;
}

export function DeleteCommunityDialog({ communityId, name, open, onClose, onDeleted }: DeleteCommunityDialogProps): JSX.Element {
  const { remove, removing } = useDeleteCommunity(communityId);
  const [typed, setTyped] = useState('');
  const [failed, setFailed] = useState(false);
  const close = () => {
    if (removing) return;
    setTyped('');
    setFailed(false);
    onClose();
  };
  const confirmed = nameConfirmed(typed, name);
  const run = async () => {
    if (!confirmed) return;
    setFailed(false);
    try {
      await remove();
      onDeleted();
    } catch (error) {
      logger.error('Failed to delete the community:', error);
      setFailed(true);
    }
  };
  return (
    <Dialog
      open={open}
      onClose={close}
      title={`Delete ${name}?`}
      description="This deletes its channels, messages and roles for everyone, and can't be undone."
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={removing}>
            Cancel
          </Button>
          <Button variant="danger" onClick={() => void run()} loading={removing} disabled={!confirmed}>
            Delete community
          </Button>
        </>
      }
    >
      <Stack gap="md">
        <TextField
          label="Type the community's name to confirm"
          value={typed}
          onChange={(value) => {
            setFailed(false);
            setTyped(value);
          }}
          helper={`Its name: ${name}`}
          autoComplete="off"
          spellCheck={false}
          disabled={removing}
          onKeyDown={(event) => {
            if (event.key === 'Enter') void run();
          }}
        />
        {failed && <Alert severity="danger">Couldn&apos;t delete the community. Try again.</Alert>}
      </Stack>
    </Dialog>
  );
}
