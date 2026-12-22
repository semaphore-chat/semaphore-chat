/** Another person's public clips, under their profile. Its own chunk, with the library. */
import type { JSX } from 'react';
import { Stack, Text } from '../../../../kit';
import { ClipLibrary } from './ClipLibrary';

export default function PublicClips({ userId, headingAs }: { userId: string; headingAs: 'h3' | 'h4' }): JSX.Element {
  return (
    <Stack gap="sm">
      <Text variant="section" as={headingAs}>
        Public clips
      </Text>
      <ClipLibrary userId={userId} own={false} />
    </Stack>
  );
}
