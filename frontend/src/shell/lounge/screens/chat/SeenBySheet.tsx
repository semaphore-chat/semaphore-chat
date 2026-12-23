/** Everyone who has seen your latest message in a group DM (`data/chat/seenBy`), from a press on its line. */
import type { JSX } from 'react';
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
  if (seen === null) return null;
  const rest = seen.total - seen.readers.length;
  return (
    <Sheet open={open} onClose={onClose} title={seen.title} opener={opener}>
      <Stack gap="xs">
        {seen.readers.map((reader) => (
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
