/** Settings > Clips: your replay clip library. */
import type { JSX } from 'react';
import { Stack } from '../../../../kit';
import { useCurrentUser } from '../../../../hooks/useCurrentUser';
import { ClipLibrary } from '../../pieces/replay/ClipLibrary';
import { SectionHeading, SectionSkeleton } from './parts';

export function ClipsSection(): JSX.Element {
  const { user } = useCurrentUser();
  if (!user) return <SectionSkeleton title="Clips" label="Loading clips" />;
  return (
    <Stack gap="lg">
      <SectionHeading title="Clips" />
      <ClipLibrary userId={user.id} own />
    </Stack>
  );
}
