import React from "react";
import { Box, Typography, IconButton, Skeleton, Tooltip } from "@mui/material";
import { ArrowBack } from "@mui/icons-material";
import { DMVoiceControls } from "../DirectMessage/DMVoiceControls";
import { MemberListDrawerButton } from "../Message/MemberListDrawerButton";
import { VoiceSessionType } from "../../contexts/VoiceContext";

interface DMChatHeaderProps {
  dmGroupId: string;
  /** The conversation's name; undefined while it's loading (shows a skeleton). */
  dmGroupName?: string;
  /** The conversation failed to load (403/404/...): say so, and offer no calls. */
  unavailable?: boolean;
  showBackButton?: boolean;
  onBack?: () => void;
}

export const DMChatHeader: React.FC<DMChatHeaderProps> = ({
  dmGroupId,
  dmGroupName,
  unavailable = false,
  showBackButton = false,
  onBack,
}) => {
  return (
    <>
      <Box
        sx={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          px: 2,
          py: 1.5,
          borderBottom: 1,
          borderColor: "divider",
          backgroundColor: "background.paper",
          minHeight: 64,
        }}
      >
        {/* Left side: Back button + Name. minWidth 0 lets the noWrap name
            truncate: a long (e.g. unnamed group) name must not push the call
            and members buttons out of the header. */}
        <Box sx={{ display: "flex", alignItems: "center", gap: 1.5, flex: 1, minWidth: 0 }}>
          {showBackButton && onBack && (
            <Tooltip title="Go back">
              <IconButton onClick={onBack} size="small" edge="start" aria-label="Go back">
                <ArrowBack />
              </IconButton>
            </Tooltip>
          )}
          <Typography variant="h6" noWrap sx={{ fontWeight: 600 }}>
            {unavailable ? (
              "Conversation unavailable"
            ) : (
              dmGroupName ?? (
                <Skeleton
                  role="progressbar"
                  aria-label="Loading conversation"
                  aria-busy="true"
                  width={160}
                  sx={{ maxWidth: "100%" }}
                />
              )
            )}
          </Typography>
        </Box>

        {/* Right side: Voice controls (disabled until the name is known), and
            the members drawer in a narrow desktop window */}
        {!unavailable && (
          <Box sx={{ display: "flex", alignItems: "center", gap: 0.5, flexShrink: 0 }}>
            <DMVoiceControls dmGroupId={dmGroupId} dmGroupName={dmGroupName} />
            <MemberListDrawerButton contextType={VoiceSessionType.Dm} contextId={dmGroupId} />
          </Box>
        )}
      </Box>
    </>
  );
};
