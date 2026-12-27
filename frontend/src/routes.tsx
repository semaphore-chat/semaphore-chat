import React from "react";
import { Routes, Route } from "react-router-dom";
import AppShell from "./shell/AppShell";
import { AuthGate } from "./components/AuthGate";
import { PublicRoute } from "./components/PublicRoute";
import { AuthRoute } from "./shell/AuthRoute";

// Every signed-in path under "/" is drawn by the shell from its own registry (shell/loungeRoutes), so its route
// here has no element.
export const AppRoutes: React.FC = () => (
  <Routes>
    {/* Public routes */}
    <Route path="/login" element={<PublicRoute><AuthRoute screen="login" /></PublicRoute>} />
    <Route path="/register" element={<PublicRoute><AuthRoute screen="register" /></PublicRoute>} />
    <Route path="/forgot-password" element={<PublicRoute><AuthRoute screen="forgotPassword" /></PublicRoute>} />
    <Route path="/reset-password" element={<PublicRoute><AuthRoute screen="resetPassword" /></PublicRoute>} />
    <Route path="/onboarding" element={<AuthRoute screen="onboarding" />} />
    {/* Back from the sign-in provider: works signed in or out. */}
    <Route path="/oidc" element={<AuthRoute screen="oidc" />} />
    {/* Signing in with a code another device shows. It says so itself when already signed in. */}
    <Route path="/link" element={<AuthRoute screen="link" />} />
    <Route path="/join/:inviteCode" element={<AuthRoute screen="joinInvite" />} />

    {/* Authenticated routes — AuthGate validates token + mounts providers */}
    <Route element={<AuthGate />}>
      {/* Sign in with browser for the desktop app: full-page, inside AuthGate (it needs a
          session and the providers), without the shell. */}
      <Route path="desktop-login" element={<AuthRoute screen="desktopLogin" />} />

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
        <Route path="admin/sign-in" element={null} />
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
    </Route>
  </Routes>
);

export default AppRoutes;
