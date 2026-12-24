import { useState, type JSX } from 'react';
import { CommunityIconActions, type CommunityIconTarget } from './CommunityIconActions';

/** The dock's one host: `ask` opens a community's actions, `element` is rendered beside the dock. */
export function useCommunityIconActions(current: { kind: 'community'; id: string } | { kind: 'inbox' } | null): {
  ask(target: CommunityIconTarget): void;
  element: JSX.Element | null;
} {
  // Kept after closing, so the layer can finish closing and the leave question survives it.
  const [state, setState] = useState<{ target: CommunityIconTarget; open: boolean; asked: number } | null>(null);
  const [ask] = useState(
    () => (target: CommunityIconTarget) => setState((previous) => ({ target, open: true, asked: (previous?.asked ?? 0) + 1 })),
  );
  const element =
    state === null ? null : (
      <CommunityIconActions
        key={state.asked}
        target={state.target}
        open={state.open}
        onClose={() => setState((now) => now && { ...now, open: false })}
        elsewhere={!(current?.kind === 'community' && current.id === state.target.communityId)}
      />
    );
  return { ask, element };
}
