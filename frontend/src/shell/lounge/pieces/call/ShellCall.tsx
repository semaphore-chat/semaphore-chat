/**
 * The call-bar slot of the Lounge frame (design §3.5-3.6, §5): in a call, the call surface (when there is
 * video to offer or your own share) above the call bar; out of a call, the voice notice; otherwise nothing.
 * The kit's `CallStack` arranges them: the surface is bounded and scrolls, collapses to one line while the
 * on-screen keyboard is up, and the bar under it always keeps its whole row.
 *
 * Everything comes from the data layer: `useCallBarModel`,
 * `useVoiceNotice` and `useCallVideo` (the watch state and
 * watch functions). Nothing here changes the call by itself: no effect, timer or subscription of its own beyond
 * reading the room's events while mounted and preloading the room's chunk while the slot shows a call.
 */
import { lazy, Suspense, useEffect, type JSX } from 'react';
import { CallStack, Stack, useWidthRange } from '../../../../kit';
import { useCallBarModel } from '../../../../data/callBar';
import { useVoiceNotice } from '../../../../data/voiceNotice';
import { useCallVideo } from '../../../../data/callVideo';
import { useTouchFirst } from '../../../../data/touchFirst';
import { CallBar } from './CallBar';
import { ReplayNotice } from './ReplayNotice';
import { VoiceDebugHost } from './VoiceDebugHost';
import { VoiceNoticeBar } from './VoiceNoticeBar';
import { CallSurfaceSummary } from './CallSurfaceSummary';

/** Its own chunk: loaded only while the call has video to offer (or you share). */
const CallSurface = lazy(() => import('../../call/surface/CallSurface'));

/**
 * The voice room's chunk (`screens/room/VoiceRoom`, the same module the channel screen and the stage fixture load
 * lazily). Preloaded once while the slot shows a call, so Open call view's stage is ready by the time it is asked for.
 */
let voiceRoomPreloaded = false;
function preloadVoiceRoom(): void {
  if (voiceRoomPreloaded) return;
  voiceRoomPreloaded = true;
  void import('../../screens/room/VoiceRoom').catch(() => {
    // The stage's own lazy load shows the failure; a later in-call mount tries again.
    voiceRoomPreloaded = false;
  });
}

export function ShellCall(): JSX.Element | null {
  const range = useWidthRange();
  const touch = useTouchFirst(range);
  const model = useCallBarModel(touch);
  const notice = useVoiceNotice();
  const video = useCallVideo();
  const inCall = model !== null;
  useEffect(() => {
    if (inCall) preloadVoiceRoom();
  }, [inCall]);

  if (model) {
    const showSurface =
      model.phase !== 'connecting' && video !== null && (video.tiles.length > 0 || model.sharingScreen);
    // Always the same tree in a call, so the bar (and a hold running on its mic) is never remounted when the
    // surface comes or goes.
    return (
      <>
        <CallStack
          bar={
            // The notice is null when there is nothing to say; the bar keeps its place either way.
            <Stack gap="sm">
              <ReplayNotice />
              <CallBar model={model} />
            </Stack>
          }
          surface={
            showSurface ? (
              <Suspense fallback={null}>
                <CallSurface
                  tiles={video.tiles}
                  sharingScreen={model.sharingScreen}
                  onWatch={video.watch}
                  onStopWatching={video.stopWatching}
                  onStopSharing={model.actions.stopSharing}
                  onOpenCallView={model.actions.openCallView}
                />
              </Suspense>
            ) : undefined
          }
          summary={showSurface ? <CallSurfaceSummary tiles={video.tiles} sharingScreen={model.sharingScreen} onStopSharing={model.actions.stopSharing} /> : undefined}
        />
        <VoiceDebugHost inCall />
      </>
    );
  }
  if (notice && !notice.joining) return <VoiceNoticeBar notice={notice} />;
  return null;
}
