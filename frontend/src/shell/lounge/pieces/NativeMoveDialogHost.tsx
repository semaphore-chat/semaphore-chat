/** The new shell's dialog of the move to the native app (its banner and settings open it). Loaded when opened. */
import { lazy, Suspense, type JSX } from 'react';
import { useNativeMoveDialog } from '../../../data/nativeMove';

const NativeMoveDialog = lazy(() => import('./NativeMoveDialog'));

export function NativeMoveDialogHost(): JSX.Element | null {
  const dialog = useNativeMoveDialog();
  if (!dialog?.open) return null;
  return (
    <Suspense fallback={null}>
      <NativeMoveDialog {...dialog} />
    </Suspense>
  );
}
