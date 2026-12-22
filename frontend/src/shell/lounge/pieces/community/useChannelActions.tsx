import { useState, type JSX } from 'react';
import { ChannelActions, type ChannelActionsTarget } from './ChannelActions';

/** The one host of a channel list's row actions: `ask` opens them, `element` is rendered beside the list. */
export function useChannelActions(): { ask(target: ChannelActionsTarget): void; element: JSX.Element | null } {
  // Kept after closing, so the layer can finish closing; each asking is a fresh one.
  const [state, setState] = useState<{ target: ChannelActionsTarget; open: boolean; asked: number } | null>(null);
  const [ask] = useState(
    () => (target: ChannelActionsTarget) => setState((previous) => ({ target, open: true, asked: (previous?.asked ?? 0) + 1 })),
  );
  const element =
    state === null ? null : (
      <ChannelActions
        key={state.asked}
        target={state.target}
        open={state.open}
        onClose={() => setState((current) => current && { ...current, open: false })}
      />
    );
  return { ask, element };
}
