/**
 * MessageEditForm Component
 *
 * Inline editing form for messages.
 * Allows editing message text and removing attachments.
 */

import { stripBidi } from "../../utils/bidi";
import React from "react";
import { Box, TextField, IconButton, Chip, Tooltip } from "@mui/material";
import CheckIcon from "@mui/icons-material/Check";
import CancelIcon from "@mui/icons-material/Cancel";
import CloseIcon from "@mui/icons-material/Close";
import type { FileMetadata } from "../../types/message.type";

export interface MessageEditFormProps {
  editText: string;
  editAttachments: FileMetadata[];
  onTextChange: (text: string) => void;
  onSave: () => void;
  onCancel: () => void;
  onRemoveAttachment: (attachmentId: string) => void;
  /** Why the last save failed (the server's words, e.g. a message over the length limit); shown under the field. */
  error?: string | null;
}

export const MessageEditForm: React.FC<MessageEditFormProps> = ({
  editText,
  editAttachments,
  onTextChange,
  onSave,
  onCancel,
  onRemoveAttachment,
  error = null,
}) => {
  const handleKeyDown = (e: React.KeyboardEvent) => {
    // An input method owns every key while composing (Safari reports the confirming Enter with isComposing
    // false and keyCode 229): run no rule and leave the event alone.
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      onSave();
    } else if (e.key === "Escape") {
      // Handled: the global Esc shortcut must not also fire.
      e.preventDefault();
      onCancel();
    }
  };

  return (
    <Box sx={{ mt: 0.5 }}>
      <Box sx={{ display: "flex", alignItems: "center", gap: 1 }}>
        <TextField
          size="small"
          value={editText}
          onChange={(e) => onTextChange(e.target.value)}
          fullWidth
          // eslint-disable-next-line jsx-a11y/no-autofocus -- inline editor the user just opened with Edit; typing must go straight into it
          autoFocus
          multiline
          maxRows={4}
          onKeyDown={handleKeyDown}
          error={error !== null}
          helperText={error ?? undefined}
          slotProps={{ formHelperText: error !== null ? { role: "alert" } : undefined }}
        />
        <Tooltip title="Save message" describeChild>
          <span>
            <IconButton
              size="small"
              onClick={onSave}
              disabled={!editText.trim() && editAttachments.length === 0}
              color="primary"
              aria-label="Save message"
            >
              <CheckIcon fontSize="small" />
            </IconButton>
          </span>
        </Tooltip>
        <Tooltip title="Cancel editing">
          <IconButton size="small" onClick={onCancel} aria-label="Cancel editing">
            <CancelIcon fontSize="small" />
          </IconButton>
        </Tooltip>
      </Box>
      {editAttachments.length > 0 && (
        <Box sx={{ display: "flex", flexWrap: "wrap", gap: 0.5, mt: 1 }}>
          {editAttachments.map((attachment) => (
            <Chip
              key={attachment.id}
              label={stripBidi(attachment.filename)}
              size="small"
              onDelete={() => onRemoveAttachment(attachment.id)}
              deleteIcon={<CloseIcon />}
            />
          ))}
        </Box>
      )}
    </Box>
  );
};
