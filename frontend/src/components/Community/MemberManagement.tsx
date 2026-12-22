import React, { useMemo, useState } from "react";
import {
  Box,
  Card,
  CardContent,
  Typography,
  Button,
  Alert,
  CircularProgress,
  Chip,
  Divider,
  IconButton,
  Tooltip,
  TextField,
} from "@mui/material";
import { useTheme } from "@mui/material/styles";
import { Delete as DeleteIcon, PersonAdd as PersonAddIcon, Settings as SettingsIcon } from "@mui/icons-material";
import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import {
  membershipControllerCreateMutation,
  membershipControllerRemoveMutation,
} from "../../api-client/@tanstack/react-query.gen";
import { useAllCommunityMembers } from "../../hooks/useAllCommunityMembers";
import { useUserPermissions } from "../../features/roles/useUserPermissions";
import { userControllerSearchUsersOptions } from "../../api-client/@tanstack/react-query.gen";
import { useDebounce } from "../../hooks/useDebounce";
import UserAvatar from "../Common/UserAvatar";
import RoleAssignmentDialog from "./RoleAssignmentDialog";
import ConfirmDialog from "../Common/ConfirmDialog";
import { invalidateMemberQueries } from "../../utils/queryInvalidation";
import { getErrorMessage } from "../../utils/format";
import { logger } from "../../utils/logger";

/** From this card width (the wide community settings column) each row shows when the member joined. */
const MEMBERS_JOINED_MIN_PX = 800;

const formatJoined = (iso: string) =>
  new Date(iso).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });

/** 44px row actions on phones; wider screens keep the button's own size. */
const PHONE_TOUCH_TARGET = { minWidth: { xs: 44, sm: 0 }, minHeight: { xs: 44, sm: 0 } };

interface MemberManagementProps {
  communityId: string;
}

const MemberManagement: React.FC<MemberManagementProps> = ({ communityId }) => {
  const theme = useTheme();
  const [userSearch, setUserSearch] = useState("");
  const searchText = userSearch.trim();
  const debouncedSearch = useDebounce(searchText, 300);
  const [addFailure, setAddFailure] = useState<string | null>(null);
  const [confirmRemoveOpen, setConfirmRemoveOpen] = useState(false);
  const [userToRemove, setUserToRemove] = useState<{id: string, name: string} | null>(null);
  const [roleAssignmentOpen, setRoleAssignmentOpen] = useState(false);
  const [userForRoleAssignment, setUserForRoleAssignment] = useState<{id: string, name: string} | null>(null);

  const queryClient = useQueryClient();

  const {
    data: members,
    isLoading: loadingMembers,
    error: membersError,
  } = useAllCommunityMembers(communityId);

  const { mutateAsync: createMembership, isPending: addingMember } = useMutation({
    ...membershipControllerCreateMutation(),
    onSuccess: () => invalidateMemberQueries(queryClient),
  });
  const { mutateAsync: removeMembership, isPending: removingMember } = useMutation({
    ...membershipControllerRemoveMutation(),
    onSuccess: () => invalidateMemberQueries(queryClient),
  });

  const { hasPermissions: canCreateMembers } = useUserPermissions({
    resourceType: "COMMUNITY",
    resourceId: communityId,
    actions: ["CREATE_MEMBER"],
  });

  const { hasPermissions: canDeleteMembers } = useUserPermissions({
    resourceType: "COMMUNITY",
    resourceId: communityId,
    actions: ["DELETE_MEMBER"],
  });

  const { hasPermissions: canManageRoles } = useUserPermissions({
    resourceType: "COMMUNITY",
    resourceId: communityId,
    actions: ["UPDATE_MEMBER"],
  });

  // Not GET /user: that needs the instance's READ_USER, which a community admin lacks.
  const {
    data: foundUsers,
    isLoading: loadingUsers,
    error: usersError,
  } = useQuery({
    ...userControllerSearchUsersOptions({
      query: { q: debouncedSearch, communityId, limit: 25 },
    }),
    enabled: !!canCreateMembers,
  });
  const searching = searchText !== debouncedSearch || loadingUsers;

  const memberUserIds = useMemo(() => new Set(members?.map(member => member.userId || null) || []), [members]);

  const handleAddMember = async (userId: string) => {
    setAddFailure(null);
    try {
      await createMembership({
        body: { userId, communityId },
      });
    } catch (error) {
      logger.error("Failed to add member:", error);
      setAddFailure(getErrorMessage(error, "Couldn't add them. Try again."));
    }
  };

  const handleRemoveMember = (userId: string, username: string) => {
    setUserToRemove({ id: userId, name: username });
    setConfirmRemoveOpen(true);
  };

  const confirmRemoveMember = async () => {
    if (!userToRemove) return;

    try {
      await removeMembership({ path: { userId: userToRemove.id, communityId } });
    } catch (error) {
      logger.error("Failed to remove member:", error);
    } finally {
      setConfirmRemoveOpen(false);
      setUserToRemove(null);
    }
  };

  const cancelRemoveMember = () => {
    setConfirmRemoveOpen(false);
    setUserToRemove(null);
  };

  const handleManageRoles = (userId: string, username: string) => {
    setUserForRoleAssignment({ id: userId, name: username });
    setRoleAssignmentOpen(true);
  };

  const handleCloseRoleAssignment = () => {
    setRoleAssignmentOpen(false);
    setUserForRoleAssignment(null);
  };

  if (loadingMembers) {
    return (
      <Box display="flex" justifyContent="center" p={2}>
        <CircularProgress />
      </Box>
    );
  }

  if (membersError) {
    return (
      <Alert severity="error">
        Failed to load members. Please try again.
      </Alert>
    );
  }

  return (
    <Box display="flex" flexDirection="column" gap={3}>
      {/* Current Members Section (a size container: wide tables show "Joined") */}
      <Card sx={{ containerType: "inline-size", containerName: "members" }}>
        <CardContent>
          <Typography variant="h6" gutterBottom>
            Current Members ({members?.length || 0})
          </Typography>
          <Divider sx={{ mb: 2 }} />
          
          {members && members.length > 0 ? (
            <Box display="flex" flexDirection="column" gap={1}>
              {members.map((member) => (
                <Box
                  key={member.id}
                  display="flex"
                  justifyContent="space-between"
                  alignItems="center"
                  gap={1}
                  p={{ xs: 1.5, sm: 2 }}
                  sx={{
                    border: 1,
                    borderColor: "divider",
                    borderRadius: 1,
                    "&:hover": {
                      bgcolor: theme.palette.semantic.overlay.light,
                    },
                  }}
                >
                  <Box display="flex" alignItems="center" gap={2} flex={1} minWidth={0}>
                    <UserAvatar userId={member.userId} size="medium" />
                    {/* The role chip wraps under a name it doesn't fit beside. */}
                    <Box display="flex" flexWrap="wrap" alignItems="center" columnGap={2} rowGap={0.5} minWidth={0}>
                      <Box minWidth={0} maxWidth="100%">
                        <Typography variant="body1" fontWeight="medium" noWrap title={member.user?.username}>
                          {member.user?.username}
                        </Typography>
                        {member.user?.displayName && (
                          <Typography
                            variant="body2"
                            color="text.secondary"
                            noWrap
                            title={member.user.displayName}
                            sx={{ mt: -0.5 }}
                          >
                            {member.user.displayName}
                          </Typography>
                        )}
                      </Box>
                      <Chip
                        label="Member"
                        size="small"
                        variant="outlined"
                        color="primary"
                      />
                    </Box>
                  </Box>
                  <Box display="flex" alignItems="center" gap={1} flexShrink={0}>
                    {member.joinedAt && (
                      <Typography
                        variant="body2"
                        color="text.secondary"
                        data-testid="member-joined"
                        sx={{
                          display: "none",
                          mr: 2,
                          whiteSpace: "nowrap",
                          [`@container members (min-width: ${MEMBERS_JOINED_MIN_PX}px)`]: { display: "block" },
                        }}
                      >
                        Joined {formatJoined(member.joinedAt)}
                      </Typography>
                    )}
                    {canManageRoles && (
                      <Tooltip title="Manage roles">
                        <IconButton
                          color="primary"
                          onClick={() => handleManageRoles(member.userId, member.user?.username || 'Unknown User')}
                          sx={{ ml: { xs: 0, sm: 1 }, ...PHONE_TOUCH_TARGET }}
                          aria-label="Manage roles"
                        >
                          <SettingsIcon />
                        </IconButton>
                      </Tooltip>
                    )}
                    {canDeleteMembers && (
                      <Tooltip title="Remove member" describeChild>
                        <Box component="span" sx={{ display: "inline-flex", ml: { xs: 0, sm: 1 } }}>
                          <IconButton
                            color="error"
                            onClick={() => handleRemoveMember(member.userId, member.user?.username || 'Unknown User')}
                            disabled={removingMember}
                            aria-label="Remove member"
                            sx={PHONE_TOUCH_TARGET}
                          >
                            <DeleteIcon />
                          </IconButton>
                        </Box>
                      </Tooltip>
                    )}
                  </Box>
                </Box>
              ))}
            </Box>
          ) : (
            <Box 
              display="flex" 
              justifyContent="center" 
              alignItems="center" 
              py={4}
            >
              <Typography variant="body2" color="text.secondary">
                No members yet
              </Typography>
            </Box>
          )}
        </CardContent>
      </Card>

      {/* Add Members Section */}
      {canCreateMembers && (
        <Card>
          <CardContent>
            <Typography variant="h6" gutterBottom>
              Add New Members
            </Typography>
            <Divider sx={{ mb: 2 }} />

            <TextField
              type="search"
              label="Search users"
              placeholder="Name or username"
              value={userSearch}
              onChange={(event) => {
                setUserSearch(event.target.value);
                setAddFailure(null);
              }}
              size="small"
              fullWidth
              sx={{ mb: 2 }}
            />
            {addFailure !== null && (
              <Alert severity="error" sx={{ mb: 2 }}>
                {addFailure}
              </Alert>
            )}
            {searching ? (
              <Box display="flex" justifyContent="center" p={2}>
                <CircularProgress />
              </Box>
            ) : usersError ? (
              <Alert severity="error">
                Failed to load users. Please try again.
              </Alert>
            ) : (
              <>
                <Box display="flex" flexDirection="column" gap={1}>
                  {foundUsers?.map((user) => {
                    const isAlreadyMember = memberUserIds.has(user.id);
                    
                    return (
                      <Box
                        key={user.id}
                        display="flex"
                        justifyContent="space-between"
                        alignItems="center"
                        flexWrap="wrap"
                        gap={1}
                        p={{ xs: 1.5, sm: 2 }}
                        sx={{
                          border: 1,
                          borderColor: "divider",
                          borderRadius: 1,
                          opacity: isAlreadyMember ? 0.5 : 1,
                          "&:hover": !isAlreadyMember ? {
                            bgcolor: theme.palette.semantic.overlay.light,
                          } : {},
                        }}
                      >
                        {/* The button wraps under a name it doesn't fit beside. */}
                        <Box display="flex" alignItems="center" gap={2} flex="1 1 auto" minWidth={0}>
                          <UserAvatar userId={user.id} size="medium" />
                          <Box minWidth={0}>
                            <Typography 
                              variant="body1" 
                              fontWeight="medium"
                              color={isAlreadyMember ? "text.secondary" : "text.primary"}
                              noWrap
                              title={user.username}
                            >
                              {user.username}
                            </Typography>
                            {user.displayName && (
                              <Typography 
                                variant="body2" 
                                color="text.secondary"
                                noWrap
                                title={user.displayName}
                                sx={{ mt: -0.5 }}
                              >
                                {user.displayName}
                              </Typography>
                            )}
                          </Box>
                        </Box>
                        {isAlreadyMember ? (
                          <Button
                            variant="outlined"
                            size="small"
                            disabled
                            sx={{
                              ml: "auto",
                              color: 'text.secondary',
                              borderColor: 'text.disabled'
                            }}
                          >
                            Already Member
                          </Button>
                        ) : (
                          <Button
                            variant="outlined"
                            size="small"
                            startIcon={<PersonAddIcon />}
                            onClick={() => handleAddMember(user.id)}
                            disabled={addingMember}
                            sx={{ ml: "auto" }}
                          >
                            {addingMember ? <CircularProgress size={16} /> : "Add"}
                          </Button>
                        )}
                      </Box>
                    );
                  })}
                </Box>
                
                {foundUsers && foundUsers.length === 0 && (
                  <Box 
                    display="flex" 
                    justifyContent="center" 
                    alignItems="center" 
                    py={4}
                  >
                    <Typography variant="body2" color="text.secondary">
                      {searchText === ""
                        ? "Search by name or username to find people to add."
                        : "No users found. People already in this community aren’t listed."}
                    </Typography>
                  </Box>
                )}
              </>
            )}
          </CardContent>
        </Card>
      )}

      {/* Confirmation Dialog */}
      <ConfirmDialog
        open={confirmRemoveOpen}
        title="Remove Member"
        description={<>Are you sure you want to remove <strong>{userToRemove?.name}</strong> from this community? This action cannot be undone.</>}
        confirmLabel="Remove Member"
        confirmColor="error"
        isLoading={removingMember}
        onConfirm={confirmRemoveMember}
        onCancel={cancelRemoveMember}
      />

      {/* Role Assignment Dialog */}
      {userForRoleAssignment && (
        <RoleAssignmentDialog
          open={roleAssignmentOpen}
          onClose={handleCloseRoleAssignment}
          communityId={communityId}
          userId={userForRoleAssignment.id}
          userName={userForRoleAssignment.name}
        />
      )}
    </Box>
  );
};

export default MemberManagement;
