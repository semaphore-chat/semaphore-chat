/**
 * Mirrors the shell's routes in `src/routes.tsx`, so screen stories render the real `AppShell` at the same
 * paths the app uses, just under `AuthenticatedShell` instead of `AuthGate` (see that file for why). The shell
 * draws every screen itself (shell/loungeRoutes), so these routes have no element. Keep in sync with
 * `routes.tsx`.
 */
import React from 'react';
import { Routes, Route } from 'react-router-dom';
import AppShell from '../../shell/AppShell';

/** The authenticated route tree, for use inside a `<MemoryRouter>` in stories. */
export const StoryRoutes: React.FC = () => (
  <Routes>
    <Route path="/" element={<AppShell />}>
      <Route index element={null} />
      <Route path="direct-messages" element={null} />
      <Route path="direct-messages/:dmGroupId" element={null} />
      <Route path="notifications" element={null} />
      <Route path="friends" element={null} />
      <Route path="settings" element={null} />
      <Route path="settings/:section" element={null} />
      <Route path="admin" element={null} />
      <Route path="admin/users" element={null} />
      <Route path="admin/communities" element={null} />
      <Route path="admin/invites" element={null} />
      <Route path="admin/roles" element={null} />
      <Route path="admin/storage" element={null} />
      <Route path="admin/settings" element={null} />
      <Route path="profile" element={null} />
      <Route path="profile/edit" element={null} />
      <Route path="profile/:userId" element={null} />
      <Route path="community/create" element={null} />
      <Route path="community/:communityId" element={null} />
      <Route path="community/:communityId/edit" element={null} />
      <Route path="community/:communityId/settings" element={null} />
      <Route path="community/:communityId/settings/:section" element={null} />
      <Route path="community/:communityId/channel/:channelId" element={null} />
      <Route path="community/:communityId/channel/:channelId/search" element={null} />
      <Route path="*" element={null} />
    </Route>
  </Routes>
);
