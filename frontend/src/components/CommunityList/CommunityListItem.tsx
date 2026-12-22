import React from "react";
import Box from "@mui/material/Box";
import Avatar from "@mui/material/Avatar";
import Tooltip from "@mui/material/Tooltip";
import Typography from "@mui/material/Typography";
import { Community } from "../../types/community.type";
import { Button, ListItemIcon, ListItemText, Menu, MenuItem } from "@mui/material";
import CheckIcon from "@mui/icons-material/Check";
import { useTheme, alpha } from "@mui/material/styles";
import { useNavigate } from "react-router-dom";
import { useNotification } from "../../contexts/NotificationContext";
import { MARK_ALL_READ_LABEL, useMarkCommunityRead } from "../../hooks/useMarkCommunityRead";
import { useAuthenticatedImage } from "../../hooks/useAuthenticatedImage";
import { stringToColor, getCommunityInitials } from "../../utils/communityHelpers";

interface CommunityContextMenuProps {
  communityId: string;
  name: string;
  open: boolean;
  /** Where it was asked for. */
  position: { top: number; left: number };
  onClose(): void;
}

/** The rail's right-click menu (the new shell has it in the community's header). */
const CommunityContextMenu: React.FC<CommunityContextMenuProps> = ({ communityId, name, open, position, onClose }) => {
  const { showNotification } = useNotification();
  const onFailure = React.useCallback((message: string) => showNotification(message, 'error'), [showNotification]);
  const { unread, markRead } = useMarkCommunityRead(communityId, onFailure);

  return (
    <Menu
      open={open}
      onClose={onClose}
      anchorReference="anchorPosition"
      anchorPosition={position}
      slotProps={{ list: { 'aria-label': `${name} menu` } }}
    >
      <MenuItem
        disabled={!unread}
        onClick={() => {
          onClose();
          markRead();
        }}
      >
        <ListItemIcon>
          <CheckIcon fontSize="small" />
        </ListItemIcon>
        <ListItemText>{MARK_ALL_READ_LABEL}</ListItemText>
      </MenuItem>
    </Menu>
  );
};

interface CommunityListItemProps {
  community: Community;
  isExpanded: boolean;
  selected?: boolean;
}

const CommunityListItem: React.FC<CommunityListItemProps> = ({
  community,
  isExpanded,
  selected = false,
}) => {
  const theme = useTheme();
  const navigate = useNavigate();
  const { blobUrl: avatarUrl } = useAuthenticatedImage(community.avatar);
  const { blobUrl: bannerUrl } = useAuthenticatedImage(community.banner);

  const navigateToCommunity = (communityId: string) => {
    // use react router to go to community/:communityId
    navigate(`/community/${communityId}`);
  };

  // Kept (closed) after the first time, so focus goes back where it was.
  const [menu, setMenu] = React.useState<{ open: boolean; top: number; left: number } | null>(null);
  const openMenu = (event: React.MouseEvent<HTMLElement>) => {
    event.preventDefault();
    // The keyboard's menu key may give no pointer position.
    const box = event.currentTarget.getBoundingClientRect();
    const pointer = event.clientX !== 0 || event.clientY !== 0;
    setMenu({ open: true, top: pointer ? event.clientY : box.bottom, left: pointer ? event.clientX : box.left });
  };

  const content = (
    <Button
      onClick={() => navigateToCommunity(community.id)}
      onContextMenu={openMenu}
      variant="text"
      sx={{ width: isExpanded ? "100%" : "90%", minWidth: 0, padding: 0 }}
    >
      <Box
        sx={{
          position: "relative",
          width: "100%",
          display: "flex",
          alignItems: "center",
          borderRadius: 2,
          overflow: "hidden",
          padding: isExpanded ? "4px" : "8px",
          transition: "background 0.2s, box-shadow 0.2s",
          background: selected ? alpha(theme.palette.primary.main, 0.12) : undefined,
          boxShadow: selected ? `0 0 0 2px ${theme.palette.primary.main}` : undefined,
        }}
      >
        <Avatar
          sx={{
            // Smaller in the 160px expanded rail, so the name gets the room.
            width: isExpanded ? 32 : 48,
            height: isExpanded ? 32 : 48,
            ...(!community.avatar && {
              bgcolor: stringToColor(community.id).bg,
              color: stringToColor(community.id).text,
            }),
            fontWeight: 700,
            fontSize: isExpanded ? 'scale.base' : 'scale.3xl',
            ml: isExpanded ? 0 : "auto",
            mr: isExpanded ? 1 : "auto",
            zIndex: 1,
            transition: "box-shadow 0.2s",
          }}
          src={avatarUrl || undefined}
          alt={community.name}
        >
          {getCommunityInitials(community.name)}
        </Avatar>
        {isExpanded && (
          <Box
            sx={{
              flex: 1,
              minWidth: 0,
              zIndex: 1,
              display: "flex",
              flexDirection: "column",
              alignItems: "start",
              textTransform: "none",
            }}
          >
            <Typography
              variant="subtitle1"
              noWrap
              sx={{
                fontSize: 'scale.base',
                fontWeight: 600,
                color: "text.primary",
                alignItems: "left",
                // The column aligns its children to the start, which sizes them
                // to their content: cap it so noWrap can truncate.
                maxWidth: "100%",
              }}
            >
              {community.name}
            </Typography>
            {/* No description line: no room for it in the 160px expanded rail. */}
          </Box>
        )}
        {bannerUrl && isExpanded && (
          <Box
            sx={{
              position: "absolute",
              inset: 0,
              zIndex: 0,
              background: `url(${bannerUrl})`,
              backgroundSize: "cover",
              backgroundRepeat: "no-repeat",
              filter: "blur(2px)",
            }}
          />
        )}
      </Box>
    </Button>
  );
  return (
    <>
      {isExpanded ? (
        content
      ) : (
        <Tooltip title={community.name} placement="right" arrow>
          {content}
        </Tooltip>
      )}
      {menu && (
        <CommunityContextMenu
          communityId={community.id}
          name={community.name}
          open={menu.open}
          position={menu}
          onClose={() => setMenu((current) => current && { ...current, open: false })}
        />
      )}
    </>
  );
};

export default CommunityListItem;
