import { useContext, useState, type JSX } from 'react';
import { UserProfileContext } from '../../../../contexts/UserProfileContext';
import { CloseOnRouteChange } from './CloseOnRouteChange';
import { PersonActions, type PersonActionsTarget } from './PersonActions';

/** The one host of a member list's row actions: `ask` opens them, `element` is rendered beside the list. */
export function usePersonActions(): { ask(target: PersonActionsTarget): void; element: JSX.Element | null } {
  const openProfile = useContext(UserProfileContext)?.openProfile;
  // Kept after closing, so the layer can finish closing; each asking is a fresh one.
  const [state, setState] = useState<{ target: PersonActionsTarget; open: boolean; asked: number } | null>(null);
  const [ask] = useState(
    () => (target: PersonActionsTarget) => setState((previous) => ({ target, open: true, asked: (previous?.asked ?? 0) + 1 })),
  );
  const close = () => setState((current) => current && { ...current, open: false });
  const element =
    state === null ? null : (
      <>
        <PersonActions key={state.asked} target={state.target} open={state.open} onOpenProfile={openProfile} onClose={close} />
        {state.open && <CloseOnRouteChange onChange={close} />}
      </>
    );
  return { ask, element };
}
