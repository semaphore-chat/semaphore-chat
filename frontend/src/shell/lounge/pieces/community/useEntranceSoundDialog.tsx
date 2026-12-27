import { useCallback, useState, type JSX } from 'react';
import { EntranceSoundDialog } from './EntranceSoundDialog';

/** One host of the "Entrance sound" dialog: `open` asks for it, `element` is rendered beside the asker. */
export function useEntranceSoundDialog(communityId: string | null): { open(): void; element: JSX.Element | null } {
  // Which community was asked for; kept after closing, so the dialog can finish closing.
  const [asked, setAsked] = useState<{ communityId: string; open: boolean } | null>(null);
  const open = useCallback(() => {
    if (communityId !== null) setAsked({ communityId, open: true });
  }, [communityId]);
  const element =
    asked === null || asked.communityId !== communityId ? null : (
      <EntranceSoundDialog
        communityId={asked.communityId}
        open={asked.open}
        onClose={() => setAsked((now) => now && { ...now, open: false })}
      />
    );
  return { open, element };
}
