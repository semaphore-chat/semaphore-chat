import { Suspense } from "react";
import CssBaseline from "@mui/material/CssBaseline";
import { ThemeProvider } from "./contexts/ThemeContext";
import { useFixtureParam } from "./shell/fixtureAccess";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { AppErrorFallback, AppLoadingFallback } from "./components/AppErrorFallback";
import { RouteErrorBoundary } from "./components/RouteErrorBoundary";
import { AppRoutes } from "./routes";

function App() {
  // `?design=lounge` opens the shell's test fixtures for this tab (shell/fixtureAccess.ts).
  // Here, above the sign-in gate, so it survives the login redirect.
  useFixtureParam();

  return (
    <ThemeProvider>
      <CssBaseline />
      {/*
        App-level boundary: the outermost safety net for render crashes that
        escape every closer boundary (e.g. RouteErrorBoundary below). It sits
        inside ThemeProvider so the fallback is themed, and above the routes
        so it only catches what a route-level boundary didn't. QueryClient
        (main.tsx) and the auth/socket/notification providers mounted by
        AuthGate/Layout live below RouteErrorBoundary's panel-level seams, so
        ordinary page crashes never reach this far and never unmount them —
        this boundary firing means a full reload is the safest recovery.
      */}
      <ErrorBoundary fallback={(error) => <AppErrorFallback error={error} />}>
        <Suspense fallback={<AppLoadingFallback />}>
          <RouteErrorBoundary>
            <AppRoutes />
          </RouteErrorBoundary>
        </Suspense>
      </ErrorBoundary>
    </ThemeProvider>
  );
}

export default App;
