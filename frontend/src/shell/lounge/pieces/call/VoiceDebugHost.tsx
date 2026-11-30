/**
 * Ctrl+Shift+D in a call (the classic debug panel's shortcut), and the sheet it opens.
 *
 * The sheet is lazily imported: its own chunk, fetched on the first open. Mounted by the call slot (`ShellCall`) for
 * a call anywhere in the Lounge, and by the frame on a stage whose own controls replace the call bar. Out of a call
 * the shortcut is not installed and the sheet closes.
 */
import { lazy, Suspense, useEffect, useState, type JSX } from 'react';
import { closeVoiceDebugSheet, toggleVoiceDebugSheet, useVoiceDebugSheetOpen } from '../../../../data/voiceDebugSheet';

/** The voice debug sheet, its own chunk, loaded on the first Ctrl+Shift+D (or "Open debug panel"). */
const RoomDebugSheet = lazy(() =>
  import('../../screens/room/RoomDebugSheet').then((module) => ({ default: module.RoomDebugSheet })),
);

export function VoiceDebugHost({ inCall }: { inCall: boolean }): JSX.Element | null {
  const open = useVoiceDebugSheetOpen();
  // Once opened, the sheet stays mounted: the kit closes it (exit transition, focus return) instead of vanishing.
  const [everOpened, setEverOpened] = useState(false);
  useEffect(() => {
    if (open) setEverOpened(true);
  }, [open]);
  useEffect(() => {
    if (!inCall) {
      closeVoiceDebugSheet();
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.ctrlKey || !event.shiftKey || event.key.toLowerCase() !== 'd') return;
      event.preventDefault();
      toggleVoiceDebugSheet();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      // The call ended (the host goes with it): the next call starts with the sheet closed.
      closeVoiceDebugSheet();
    };
  }, [inCall]);
  if (!inCall || (!open && !everOpened)) return null;
  return (
    <Suspense fallback={null}>
      <RoomDebugSheet />
    </Suspense>
  );
}
