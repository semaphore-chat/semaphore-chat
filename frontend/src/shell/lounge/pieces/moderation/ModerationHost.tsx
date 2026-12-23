/**
 * The moderation dialog, hosted once above the menus that ask for it (they close, or their row goes, while it is
 * open). The dialog's code loads when it is first asked for.
 */
import { lazy, Suspense, useState, type JSX, type ReactNode } from 'react';
import { ModerationRequestContext, type ModerationRequest } from './moderationRequest';

const ModerationDialog = lazy(() => import('./ModerationDialog'));

export function ModerationHost({ children }: { children: ReactNode }): JSX.Element {
  // Kept after closing, so the dialog can finish closing; each asking is a fresh one.
  const [state, setState] = useState<{ request: ModerationRequest; open: boolean; asked: number } | null>(null);
  const [ask] = useState(
    () => (request: ModerationRequest) => setState((previous) => ({ request, open: true, asked: (previous?.asked ?? 0) + 1 })),
  );
  return (
    <ModerationRequestContext value={ask}>
      {children}
      {state !== null && (
        <Suspense fallback={null}>
          <ModerationDialog
            key={state.asked}
            open={state.open}
            request={state.request}
            onClose={() => setState((current) => current && { ...current, open: false })}
          />
        </Suspense>
      )}
    </ModerationRequestContext>
  );
}
