/**
 * The create and edit channel dialogs, for a place that opens them (the Channels section, the channel list): each open
 * mounts a fresh dialog (a new `key`), so a draft never outlives its editor, and the closing one keeps its content
 * through its exit.
 */
import { useCallback, useState, type JSX } from 'react';
import type { Channel } from '../../../../types/channel.type';
import type { NewChannelType } from '../../../../data/channelAdmin';
import { CreateChannelDialog } from './CreateChannelDialog';
import { EditChannelDialog } from './EditChannelDialog';

export interface ChannelDialogs {
  openCreate(type?: NewChannelType): void;
  openEdit(channel: Channel): void;
  /** Render once, anywhere under the place. */
  dialogs: JSX.Element;
}

export function useChannelDialogs(communityId: string, { webhooks }: { webhooks: boolean }): ChannelDialogs {
  const [create, setCreate] = useState<{ type: NewChannelType; open: boolean; seq: number }>({ type: 'TEXT', open: false, seq: 0 });
  const [edit, setEdit] = useState<{ channel: Channel; open: boolean; seq: number } | null>(null);
  const openCreate = useCallback((type: NewChannelType = 'TEXT') => setCreate((was) => ({ type, open: true, seq: was.seq + 1 })), []);
  const openEdit = useCallback((channel: Channel) => setEdit((was) => ({ channel, open: true, seq: (was?.seq ?? 0) + 1 })), []);
  const dialogs = (
    <>
      <CreateChannelDialog
        key={`create-${create.seq}`}
        communityId={communityId}
        open={create.open}
        initialType={create.type}
        onClose={() => setCreate((was) => ({ ...was, open: false }))}
      />
      {edit !== null && (
        <EditChannelDialog
          key={`edit-${edit.seq}`}
          channel={edit.channel}
          open={edit.open}
          webhooks={webhooks}
          onClose={() => setEdit((was) => (was === null ? null : { ...was, open: false }))}
        />
      )}
    </>
  );
  return { openCreate, openEdit, dialogs };
}
