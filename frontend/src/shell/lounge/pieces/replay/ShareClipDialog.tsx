/** A clip to a channel of one of your communities, or to a DM (the old `ShareClipDialog`, on `useShareClip`). */
import type { JSX } from 'react';
import { Button, RadioGroup, SelectField, Stack } from '../../../../kit';
import { useShareClip } from '../../../../data/clips';
import { CLIPS_NOT_ENCRYPTED } from '../../../../data/chat/dmSend';
import { useEncryptedChats } from '../../../../data/chat/useEncryptedChats';
import { AdaptiveDialog } from '../channelAdmin/AdaptiveDialog';

export interface ShareClipDialogProps {
  open: boolean;
  clipId: string | null;
  onClose(): void;
}

export function ShareClipDialog({ open, clipId, onClose }: ShareClipDialogProps): JSX.Element {
  const share = useShareClip({ open, clipId, onClose });
  const encrypted = useEncryptedChats();
  return (
    <AdaptiveDialog
      open={open}
      onClose={onClose}
      title="Share Clip"
      actions={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" loading={share.isSharing} onClick={() => void share.share()}>
            Share
          </Button>
        </>
      }
    >
      <Stack gap="md">
        <RadioGroup
          label="Share to"
          labelHidden
          value={share.destination}
          onChange={(value) => share.setDestination(value as 'channel' | 'dm')}
          options={[
            { value: 'channel', label: 'Share to channel' },
            { value: 'dm', label: 'Share to DM' },
          ]}
        />
        {share.destination === 'channel' && (
          <>
            <SelectField
              label="Select Community"
              value={share.communityId}
              onChange={share.setCommunityId}
              placeholder="Choose a community"
              options={share.communities.map((c) => ({ value: c.id, label: c.name }))}
            />
            {share.communityId !== '' && (
              <SelectField
                label="Select Channel"
                value={share.channelId}
                onChange={share.setChannelId}
                placeholder="Choose a channel"
                options={share.textChannels.map((c) => ({ value: c.id, label: `#${c.name}` }))}
              />
            )}
          </>
        )}
        {share.destination === 'dm' && (
          <SelectField
            label="Select DM"
            value={share.dmGroupId}
            onChange={share.setDmGroupId}
            placeholder="Choose a conversation"
            options={share.dms.map((dm) => ({
              value: dm.id,
              label: dm.members.map((m) => m.user.username).join(', '),
              disabled: encrypted(dm.id),
            }))}
            helper={share.dms.some((dm) => encrypted(dm.id)) ? CLIPS_NOT_ENCRYPTED : undefined}
          />
        )}
      </Stack>
    </AdaptiveDialog>
  );
}
