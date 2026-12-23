import React from 'react';
import ResponsiveDialog from '../Common/ResponsiveDialog';
import {
  DialogContent,
  DialogActions,
  Button,
  FormControl,
  InputLabel,
  Select,
  MenuItem,
  RadioGroup,
  Radio,
  FormControlLabel,
} from '@mui/material';
import { useShareClip } from '../../data/clips';
import type { Community } from '../../types/community.type';
import type { Channel } from '../../types/channel.type';
import type { DirectMessageGroup } from '../../types/direct-message.type';

interface ShareClipDialogProps {
  open: boolean;
  onClose: () => void;
  clipId: string | null;
}

const ShareClipDialog: React.FC<ShareClipDialogProps> = ({ open, onClose, clipId }) => {
  const {
    destination,
    setDestination,
    communityId,
    setCommunityId,
    channelId,
    setChannelId,
    dmGroupId,
    setDmGroupId,
    communities,
    textChannels,
    dms,
    share,
  } = useShareClip({ open, clipId, onClose });

  return (
    <ResponsiveDialog open={open} onClose={onClose} maxWidth="sm" fullWidth title="Share Clip">
      <DialogContent>
        <RadioGroup
          value={destination}
          onChange={(e) => setDestination(e.target.value as 'channel' | 'dm')}
          sx={{ mt: 1 }}
        >
          <FormControlLabel value="channel" control={<Radio />} label="Share to channel" />
          <FormControlLabel value="dm" control={<Radio />} label="Share to DM" />
        </RadioGroup>

        {destination === 'channel' && (
          <>
            <FormControl fullWidth sx={{ mt: 2 }}>
              <InputLabel>Select Community</InputLabel>
              <Select
                value={communityId}
                onChange={(e) => setCommunityId(e.target.value)}
                label="Select Community"
              >
                {communities.map((community: Community) => (
                  <MenuItem key={community.id} value={community.id}>
                    {community.name}
                  </MenuItem>
                ))}
              </Select>
            </FormControl>
            {communityId && (
              <FormControl fullWidth sx={{ mt: 2 }}>
                <InputLabel>Select Channel</InputLabel>
                <Select
                  value={channelId}
                  onChange={(e) => setChannelId(e.target.value)}
                  label="Select Channel"
                >
                  {textChannels.map((channel: Channel) => (
                    <MenuItem key={channel.id} value={channel.id}>
                      #{channel.name}
                    </MenuItem>
                  ))}
                </Select>
              </FormControl>
            )}
          </>
        )}

        {destination === 'dm' && (
          <FormControl fullWidth sx={{ mt: 2 }}>
            <InputLabel>Select DM</InputLabel>
            <Select
              value={dmGroupId}
              onChange={(e) => setDmGroupId(e.target.value)}
              label="Select DM"
            >
              {dms.map((dm: DirectMessageGroup) => (
                <MenuItem key={dm.id} value={dm.id}>
                  {dm.members.map((member) => member.user.username).join(', ')}
                </MenuItem>
              ))}
            </Select>
          </FormControl>
        )}
      </DialogContent>
      <DialogActions>
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="contained" onClick={share}>
          Share
        </Button>
      </DialogActions>
    </ResponsiveDialog>
  );
};

export default ShareClipDialog;
