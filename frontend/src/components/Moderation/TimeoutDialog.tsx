/**
 * TimeoutDialog Component
 *
 * Dialog for timing out a user in a community.
 * User cannot send messages while timed out.
 */

import React, { useState } from "react";
import ResponsiveDialog from "../Common/ResponsiveDialog";
import {
  DialogContent,
  DialogActions,
  Button,
  TextField,
  FormControl,
  FormControlLabel,
  Radio,
  RadioGroup,
  Typography,
  Box,
  Alert,
  CircularProgress,
} from "@mui/material";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { moderationControllerTimeoutUserMutation } from "../../api-client/@tanstack/react-query.gen";
import { invalidateTimeoutQueries } from "../../utils/queryInvalidation";
import { TIMEOUT_DURATIONS, DEFAULT_TIMEOUT_SECONDS } from "../../utils/moderationDurations";

interface TimeoutDialogProps {
  open: boolean;
  onClose: () => void;
  communityId: string;
  userId: string;
  userName: string;
}

const TimeoutDialog: React.FC<TimeoutDialogProps> = ({
  open,
  onClose,
  communityId,
  userId,
  userName,
}) => {
  const [reason, setReason] = useState("");
  const [durationSeconds, setDurationSeconds] = useState(DEFAULT_TIMEOUT_SECONDS);
  const [error, setError] = useState<string | null>(null);

  const queryClient = useQueryClient();
  const { mutateAsync: timeoutUser, isPending: isLoading } = useMutation({
    ...moderationControllerTimeoutUserMutation(),
    onSuccess: () => {
      invalidateTimeoutQueries(queryClient);
    },
  });

  const handleSubmit = async () => {
    setError(null);
    try {
      await timeoutUser({
        path: { communityId, userId },
        body: {
          durationSeconds,
          reason: reason.trim() || undefined,
        },
      });

      handleClose();
    } catch (err: unknown) {
      const errorMessage = err && typeof err === "object" && "data" in err
        ? (err as { data?: { message?: string } }).data?.message || "Failed to timeout user"
        : "Failed to timeout user";
      setError(errorMessage);
    }
  };

  const handleClose = () => {
    setReason("");
    setDurationSeconds(DEFAULT_TIMEOUT_SECONDS);
    setError(null);
    onClose();
  };

  return (
    <ResponsiveDialog open={open} onClose={handleClose} maxWidth="sm" fullWidth title={`Timeout ${userName}`}>
      <DialogContent>
        <Box sx={{ display: "flex", flexDirection: "column", gap: 2, pt: 1 }}>
          {error && (
            <Alert severity="error" onClose={() => setError(null)}>
              {error}
            </Alert>
          )}

          <Typography variant="body2" color="text.secondary">
            This user will be unable to send messages in this community for the
            selected duration.
          </Typography>

          <TextField
            label="Reason (optional)"
            value={reason}
            onChange={(e) => setReason(e.target.value)}
            multiline
            rows={2}
            fullWidth
            placeholder="Reason for the timeout..."
          />

          <FormControl component="fieldset">
            <Typography variant="subtitle2" sx={{ mb: 1 }}>
              Duration
            </Typography>
            <RadioGroup
              value={durationSeconds}
              onChange={(e) => setDurationSeconds(Number(e.target.value))}
            >
              {TIMEOUT_DURATIONS.map((option) => (
                <FormControlLabel
                  key={option.value}
                  value={option.value}
                  control={<Radio />}
                  label={option.label}
                />
              ))}
            </RadioGroup>
          </FormControl>
        </Box>
      </DialogContent>
      <DialogActions>
        <Button onClick={handleClose} disabled={isLoading}>
          Cancel
        </Button>
        <Button
          onClick={handleSubmit}
          variant="contained"
          color="warning"
          disabled={isLoading}
          startIcon={isLoading ? <CircularProgress size={16} /> : undefined}
        >
          {isLoading ? "Timing out..." : "Timeout User"}
        </Button>
      </DialogActions>
    </ResponsiveDialog>
  );
};

export default TimeoutDialog;
