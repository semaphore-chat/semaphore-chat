/** A press on a reaction, from wherever it was made: an encrypted chat that refuses it says why. */
import { useCallback } from 'react';
import { useToasts } from '../../../../kit';

export function useReactionPress(change: (emoji: string) => Promise<string | null>): (emoji: string) => void {
  const toasts = useToasts();
  return useCallback(
    (emoji: string) =>
      void change(emoji).then((refused) => {
        if (refused) toasts.show({ tone: 'danger', message: refused });
      }),
    [change, toasts],
  );
}
