/**
 * A DM's call inline at the top of its conversation (C4 V3d), as Discord shows it: `RoomCall`'s inline variant on
 * the DM's stage (`useCallStage`), with the room's own controls (no soundboard in a DM: `RoomControls` offers it for
 * a community channel only) and no server mute (no community). Members not in the call are absent tiles: "Calling…"
 * while the call rings them (`useDmCallRing`: 30 s from the call's start, a decline ends it for that member), then
 * "Not in the call".
 *
 * The header row carries the size buttons: make the call full size (or back to the split with the chat) and hide it.
 * Mounted only while you are in (or joining) this DM's call; the conversation keeps it mounted while hidden, so the
 * stage's focus survives, but then its controls do not stand in for the frame's call bar (`register`).
 */
import { useMemo, type JSX } from 'react';
import { Alert, IconButton, type ChatPaneCallSize } from '../../../../kit';
import { useCallStage, type Member } from '../../../../data/voiceStage';
import { dmPlaceKey } from '../../../../data/callPlace';
import { useDmCallRing } from '../../../../data/dmCallRing';
import { useDmGroup } from '../../../../hooks/useDmGroup';
import { useVoiceSettings } from '../../../../hooks/useVoiceSettings';
import { ScreenBoundary } from '../../frame/ScreenBoundary';
import { RoomCall } from './RoomCall';
import { RoomConnection } from './RoomConnection';
import { RoomControls } from './RoomControls';

export interface DmInlineCallProps {
  dmGroupId: string;
  /** The conversation's name (the stage's label). */
  name: string;
  size: ChatPaneCallSize;
  onSize(size: ChatPaneCallSize): void;
  /** A join for this call is still running: the controls say "Joining…". */
  joining: boolean;
}

/** The size buttons of the inline call's header row. */
export function DmCallSizeButtons({
  size,
  onSize,
}: {
  size: ChatPaneCallSize;
  onSize(size: ChatPaneCallSize): void;
}): JSX.Element {
  const full = size === 'full';
  return (
    <>
      <IconButton
        icon="Maximize"
        label={full ? 'Show the call with the chat' : 'Make the call full size'}
        variant="ghost"
        onClick={() => onSize(full ? 'split' : 'full')}
      />
      <IconButton icon="ChevronUp" label="Hide the call" variant="ghost" onClick={() => onSize('hidden')} />
    </>
  );
}

export function DmInlineCall({ dmGroupId, name, size, onSize, joining }: DmInlineCallProps): JSX.Element {
  const { data: group } = useDmGroup(dmGroupId);
  const ring = useDmCallRing(dmGroupId);
  const members = useMemo<Member[] | undefined>(
    () =>
      group?.members?.map((member) => ({
        id: member.user.id,
        name: member.user.displayName || member.user.username,
        avatarFileId: member.user.avatarUrl ?? null,
      })),
    [group?.members],
  );
  const extra = useMemo(
    () => ({ ...(members ? { members } : {}), ringing: ring.ringing, declined: ring.declined }),
    [members, ring],
  );
  const stage = useCallStage({ kind: 'dm', dmGroupId }, extra);
  const { callLayout, setCallLayout } = useVoiceSettings();
  return (
    // A crash in the call (its stage, its controls) is the call's own: the conversation around it stays, and the
    // fallback unmounts the controls, so the frame's call bar comes back.
    <ScreenBoundary
      resetKey={dmGroupId}
      fallback={
        <Alert severity="warning" announce={false}>
          The call couldn&apos;t be shown
        </Alert>
      }
    >
      <RoomCall
        key={dmGroupId}
        callKey={dmPlaceKey(dmGroupId)}
        variant="inline"
        layout={callLayout}
        onLayoutChange={setCallLayout}
        name={name}
        stage={stage}
        communityId={null}
        connection={<RoomConnection />}
        headerActions={<DmCallSizeButtons size={size} onSize={onSize} />}
        controls={<RoomControls joining={joining} register={size !== 'hidden'} />}
      />
    </ScreenBoundary>
  );
}
