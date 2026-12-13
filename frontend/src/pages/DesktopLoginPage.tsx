import React from "react";
import {
  Alert,
  Box,
  Button,
  CircularProgress,
  Paper,
  Stack,
  TextField,
  Typography,
} from "@mui/material";
import { DesktopWindowsOutlined } from "@mui/icons-material";
import { useDesktopLogin, type DesktopLoginPhase } from "../data/desktopLogin";
import { desktopLoginWords } from "../utils/desktopLogin";

export type { DesktopLoginPhase };

export interface DesktopLoginPageProps {
  /** Sends the browser to the app's loopback listener. A seam for tests and stories. */
  redirect?: (url: string) => void;
  /** Start in another state (stories). */
  initialPhase?: DesktopLoginPhase;
  /** Start with the password filled in (stories). */
  initialPassword?: string;
}

function Card({ children }: { children: React.ReactNode }) {
  return (
    <Box
      component="main"
      sx={{
        minHeight: "var(--full-dvh)",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        padding: 2,
        boxSizing: "border-box",
      }}
    >
      <Paper
        elevation={3}
        sx={{ width: "100%", maxWidth: 440, padding: { xs: 3, sm: 4 }, borderRadius: 2 }}
      >
        <Stack spacing={2} alignItems="stretch">
          <DesktopWindowsOutlined
            sx={{ fontSize: "icon.4xl", color: "primary.main", alignSelf: "center" }}
            aria-hidden="true"
          />
          {children}
        </Stack>
      </Paper>
    </Box>
  );
}

/**
 * The browser half of "Sign in with browser" for the native apps (#442,
 * #1170). The app opens `/#/desktop-login?challenge=…&state=…&port=…` (desktop)
 * or `…&return=android` (Android); AuthGate
 * signs the user in first if needed (with the browser's password manager).
 * Here they confirm signing the app in as themselves; the page then mints a
 * single-use code bound to the app's PKCE challenge and sends the browser to
 * the app with it: the desktop app's loopback listener, or the Android app's
 * package.
 *
 * Nothing happens without the confirm click: a link someone else sent can't
 * sign anything in on its own, and the code only ever goes to 127.0.0.1 or to
 * the Android app. The
 * account password is asked for again: a session alone can't approve a device.
 *
 * The states and the hand-over are headless (`data/desktopLogin`); this page
 * is only the classic look.
 */
const DesktopLoginPage: React.FC<DesktopLoginPageProps> = ({
  redirect,
  initialPhase = "confirm",
  initialPassword = "",
}) => {
  const {
    params,
    phase,
    password,
    setPassword,
    user,
    userLoading,
    pending,
    error,
    wrongPassword,
    canApprove,
    approve,
    cancel,
    notMe,
    logoutLoading,
    canReturnToApp,
    returnToApp,
  } = useDesktopLogin({ redirect, initialPhase, initialPassword });

  if (!params) {
    return (
      <Card>
        <Typography variant="h5" component="h1" textAlign="center">
          This sign-in link doesn&apos;t work
        </Typography>
        <Typography variant="body2" color="text.secondary" textAlign="center">
          It&apos;s incomplete or damaged. In the Semaphore Chat app, choose
          &ldquo;Sign in with browser&rdquo; again.
        </Typography>
      </Card>
    );
  }

  const words = desktopLoginWords(params.app);

  if (phase === "handing-over" && params.app === "android") {
    return (
      <Card>
        <Typography variant="h5" component="h1" textAlign="center">
          Return to the app
        </Typography>
        <Typography variant="body2" color="text.secondary" textAlign="center">
          Semaphore Chat is finishing signing you in. If the app didn&apos;t open, tap Return to
          the app.
        </Typography>
        {canReturnToApp && (
          <Button variant="contained" size="large" onClick={returnToApp}>
            Return to the app
          </Button>
        )}
      </Card>
    );
  }

  if (phase === "handing-over") {
    return (
      <Card>
        <Typography variant="h5" component="h1" textAlign="center">
          Return to the desktop app
        </Typography>
        <Typography variant="body2" color="text.secondary" textAlign="center">
          Semaphore Chat is finishing signing you in. If nothing happens, make sure the app
          is still open and try &ldquo;Sign in with browser&rdquo; again.
        </Typography>
      </Card>
    );
  }

  if (phase === "cancelled") {
    return (
      <Card>
        <Typography variant="h5" component="h1" textAlign="center">
          Sign-in cancelled
        </Typography>
        <Typography variant="body2" color="text.secondary" textAlign="center">
          {params.app === "android"
            ? "The Android app wasn't signed in. You can go back to the app."
            : "The desktop app wasn't signed in. You can close this tab."}
        </Typography>
      </Card>
    );
  }

  const who = user ? user.displayName || user.username : null;

  return (
    <Card>
      <Typography variant="h5" component="h1" textAlign="center">
        Sign in to the {words.app}?
      </Typography>
      {userLoading ? (
        <Box sx={{ display: "flex", justifyContent: "center" }}>
          <CircularProgress size={24} aria-label="Loading your account" />
        </Box>
      ) : (
        <Typography variant="body1" textAlign="center" sx={{ overflowWrap: "anywhere" }}>
          The Semaphore Chat app on this {words.device} will be signed in as{" "}
          <strong>{who}</strong>
          {user && user.displayName && user.displayName !== user.username && (
            <> (@{user.username})</>
          )}
          .
        </Typography>
      )}
      <Alert severity="warning" variant="outlined" role="note">
        Only continue if you just chose &ldquo;Sign in with browser&rdquo; in the {words.app}{" "}
        yourself. Never continue from a link someone sent you.
      </Alert>
      <Box
        component="form"
        onSubmit={(event: React.FormEvent) => {
          event.preventDefault();
          void approve();
        }}
      >
        {/* For password managers: which account the password belongs to */}
        <input
          type="text"
          name="username"
          autoComplete="username"
          value={user?.username ?? ""}
          readOnly
          hidden
        />
        <TextField
          label="Your password"
          type="password"
          name="password"
          autoComplete="current-password"
          fullWidth
          value={password}
          onChange={(event) => setPassword(event.target.value)}
          disabled={pending}
        />
        {/* Two inputs and no submit button: Enter wouldn't submit without it */}
        <button type="submit" hidden />
      </Box>
      {error ? (
        <Alert severity="error" role="alert">
          {wrongPassword
            ? "That password isn't right. Try again."
            : `Couldn't approve the sign-in. Try again, or start over from the ${words.app}.`}
        </Alert>
      ) : null}
      <Button
        variant="contained"
        size="large"
        onClick={() => void approve()}
        disabled={!canApprove}
      >
        {pending ? (
          <CircularProgress size={24} color="inherit" aria-label="Signing in" />
        ) : (
          `Sign in to the ${words.app}`
        )}
      </Button>
      <Button variant="text" onClick={cancel} disabled={pending}>
        Cancel
      </Button>
      <Typography variant="body2" color="text.secondary" textAlign="center">
        Not {who ?? "you"}?{" "}
        <Button
          variant="text"
          size="small"
          onClick={notMe}
          disabled={logoutLoading || pending}
          sx={{ verticalAlign: "baseline", minWidth: 0, padding: "0 4px" }}
        >
          Sign out and use another account
        </Button>
      </Typography>
    </Card>
  );
};

export default DesktopLoginPage;
