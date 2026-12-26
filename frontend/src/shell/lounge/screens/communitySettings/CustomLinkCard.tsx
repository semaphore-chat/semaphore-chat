/**
 * The custom link, at the top of Invites: the community's readable invite link with how many joined through it, and
 * for someone who may edit it, "Set a custom link", "Change" and "Turn off".
 */
import { useLayoutEffect, useRef, useState, type JSX } from 'react';
import {
  Alert,
  Button,
  Card,
  Dialog,
  Icon,
  Skeleton,
  Stack,
  Text,
  TextField,
  useConfirmDestructive,
  useToasts,
} from '../../../../kit';
import { inviteUrl } from '../../../../data/communityInvites';
import {
  CUSTOM_LINK_TAKEN_TEXT,
  customLinkError,
  customLinkJoined,
  customLinkNote,
  isNameTaken,
  useCustomLink,
  useRemoveCustomLink,
  useSetCustomLink,
} from '../../../../data/customLink';
import { usePublicSettings } from '../../../../data/auth';
import { copyToClipboard } from '../../../../utils/clipboard';
import { logger } from '../../../../utils/logger';

const EXAMPLE_NAME = 'our-name';

/** A link has no spaces: it breaks anywhere. */
function Link({ name }: { name: string }): JSX.Element {
  return <span style={{ overflowWrap: 'anywhere' }}>{inviteUrl(name)}</span>;
}

/** Set a custom link, or change the one there is (`current`). A new `key` per opening starts it fresh. */
function NameDialog({
  communityId,
  current: currentNow,
  open,
  onClose,
}: {
  communityId: string;
  current: string | null;
  open: boolean;
  onClose(): void;
}): JSX.Element {
  // As it was when opened: the dialog keeps its words while it closes over the saved card.
  const [current] = useState(currentNow);
  const { save, saving } = useSetCustomLink(communityId);
  const toasts = useToasts();
  const input = useRef<HTMLInputElement | HTMLTextAreaElement>(null);
  const [value, setValue] = useState(current ?? '');
  // Lower-casing a letter typed in the middle rewrites the field: put the cursor back where it was.
  const caret = useRef<number | null>(null);
  useLayoutEffect(() => {
    if (caret.current !== null) input.current?.setSelectionRange(caret.current, caret.current);
    caret.current = null;
  }, [value]);
  const [pressed, setPressed] = useState(false);
  const [taken, setTaken] = useState(false);
  const [failed, setFailed] = useState(false);
  const name = value.trim();
  const unchanged = name === (current ?? '');
  // A field's own problem shows after the first press on "Save link", then as you type.
  const error = taken ? CUSTOM_LINK_TAKEN_TEXT : pressed ? (customLinkError(name) ?? undefined) : undefined;

  const change = (next: string) => {
    const lower = next.toLowerCase();
    caret.current = lower === next ? null : (input.current?.selectionStart ?? null);
    setValue(lower);
    setTaken(false);
    setFailed(false);
  };
  const submit = async () => {
    if (unchanged || saving) return;
    setPressed(true);
    setFailed(false);
    if (customLinkError(name) !== null) return;
    try {
      await save(name);
      toasts.show({ id: 'custom-link-saved', tone: 'positive', message: 'Custom link saved' });
      onClose();
    } catch (err) {
      if (isNameTaken(err)) {
        setTaken(true);
      } else {
        logger.error('Failed to save the custom link:', err);
        setFailed(true);
      }
    }
  };

  return (
    <Dialog
      open={open}
      onClose={() => {
        if (!saving) onClose();
      }}
      title={current === null ? 'Set a custom link' : 'Change the custom link'}
      initialFocus={input}
      actions={
        <>
          <Button variant="ghost" onClick={onClose} disabled={saving}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={saving} disabled={unchanged}>
            Save link
          </Button>
        </>
      }
    >
      <Stack gap="md">
        <TextField
          ref={input}
          label="Link name"
          value={value}
          onChange={change}
          placeholder={EXAMPLE_NAME}
          helper="3 to 32 characters: letters, numbers and hyphens."
          error={error}
          autoComplete="off"
          spellCheck={false}
          onKeyDown={(event) => {
            if (event.key === 'Enter') void submit();
          }}
        />
        <Text tone="secondary">
          <Link name={name || EXAMPLE_NAME} />
        </Text>
        {current !== null && (
          <Alert severity="warning" announce={false}>
            <span style={{ overflowWrap: 'anywhere' }}>{`“${current}” stops working at once, and another community can take it.`}</span>
          </Alert>
        )}
        {failed && <Alert severity="danger">Couldn&apos;t save the link. Try again.</Alert>}
      </Stack>
    </Dialog>
  );
}

export function CustomLinkCard({ communityId, canEdit }: { communityId: string; canEdit: boolean }): JSX.Element | null {
  const query = useCustomLink(communityId);
  const settings = usePublicSettings();
  const { remove } = useRemoveCustomLink(communityId);
  const toasts = useToasts();
  const [editing, setEditing] = useState(false);
  const [opening, setOpening] = useState(0);
  const edit = () => {
    setOpening((count) => count + 1);
    setEditing(true);
  };
  const name = query.data?.name ?? null;
  // The name being turned off: it stays in the question while the dialog closes over the now empty card.
  const [turningOff, setTurningOff] = useState('');
  const confirm = useConfirmDestructive({
    title: 'Turn off the custom link?',
    description: `“${turningOff}” stops working at once, and another community can take the name. People who joined with it stay.`,
    confirmLabel: 'Turn off link',
    run: async () => {
      await remove();
      toasts.show({ id: 'custom-link-off', tone: 'positive', message: 'Custom link turned off' });
    },
    errorMessage: () => "Couldn't turn off the link. Try again.",
  });

  const copy = async (linkName: string) => {
    try {
      await copyToClipboard(inviteUrl(linkName));
      toasts.show({ id: 'invite-copied', tone: 'positive', message: 'Invite link copied' });
    } catch (error) {
      logger.error('Failed to copy the custom link:', error);
      toasts.show({ id: 'invite-copied', tone: 'danger', message: "Couldn't copy the link. Select it and copy it instead." });
    }
  };

  if (query.isPending) {
    return (
      <div role="status" aria-label="Loading the custom link">
        <Skeleton shape="text" />
      </div>
    );
  }
  if (!query.data) {
    return (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the custom link.
      </Alert>
    );
  }
  // Off, there is nothing to copy: only someone who may set one has a use for the card.
  if (name === null && !canEdit) return null;

  return (
    <>
      <Card>
        <Text variant="name" as="h3">
          Custom link
        </Text>
        {name !== null && (
          <Stack gap="xs">
            <Text>
              <Link name={name} />
            </Text>
            <Text variant="meta" tone="secondary">
              {customLinkJoined(query.data.uses)}
            </Text>
          </Stack>
        )}
        <Text tone="secondary">{customLinkNote(query.data.allowsSignUp, settings)}</Text>
        <Stack gap="sm" direction="row" wrap>
          {name === null ? (
            <Button variant="soft" onClick={edit}>
              Set a custom link
            </Button>
          ) : (
            <>
              <Button variant="soft" startIcon={<Icon name="Copy" size="sm" />} onClick={() => void copy(name)}>
                Copy link
              </Button>
              {canEdit && (
                <>
                  <Button variant="ghost" onClick={edit}>
                    Change
                  </Button>
                  <Button variant="ghost" onClick={() => {
                      setTurningOff(name);
                      confirm.request();
                    }}>
                    Turn off
                  </Button>
                </>
              )}
            </>
          )}
        </Stack>
      </Card>
      {opening > 0 && (
        <NameDialog key={opening} communityId={communityId} current={name} open={editing && canEdit} onClose={() => setEditing(false)} />
      )}
      {canEdit && confirm.dialog}
    </>
  );
}
