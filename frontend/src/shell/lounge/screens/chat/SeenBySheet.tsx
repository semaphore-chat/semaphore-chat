/** Everyone who has seen your latest message in a group DM (`data/chat/seenBy`), from a press on its line. */
import { useState, type JSX } from 'react';
import { Avatar, ListRow, Sheet, Stack, Text, personColour } from '../../../../kit';
import type { SeenBy, SeenReader } from '../../../../data/chat/seenBy';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';

function Reader({ reader }: { reader: SeenReader }): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(reader.avatarFileId);
  return (
    <ListRow
      primary={reader.name}
      leading={<Avatar decorative size="sm" name={reader.name} src={blobUrl ?? undefined} colour={personColour(reader.id)} />}
    />
  );
}

export function SeenBySheet({
  open,
  seen,
  opener,
  onClose,
}: {
  open: boolean;
  seen: SeenBy | null;
  /** Where focus returns. */
  opener: HTMLElement | null;
  onClose: () => void;
}): JSX.Element | null {
  // The last list shown stays for the sheet's way out, which hands focus back.
  const [last, setLast] = useState(seen);
  if (seen !== null && seen !== last) setLast(seen);
  const shown = seen ?? last;
  if (shown === null) return null;
  const rest = shown.total - shown.readers.length;
  return (
    <Sheet open={open} onClose={onClose} title={shown.title} opener={opener}>
      <Stack gap="xs">
        {shown.readers.map((reader) => (
          <Reader key={reader.id} reader={reader} />
        ))}
        {rest > 0 && (
          <Text variant="meta" tone="secondary">
            {`+${rest} more`}
          </Text>
        )}
      </Stack>
    </Sheet>
  );
}
