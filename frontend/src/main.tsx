import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import { QueryClientProvider } from "@tanstack/react-query";

import App from "./App.tsx";
import { HashRouter } from "react-router-dom";
import { configureApiClient } from "./api-client-config";
import { settleOwedServerSignOut } from "./utils/serverSignOut";
import { queryClient } from "./queryClient";
import { pathLinkToHash } from "./utils/pathLinkToHash";
import { loadLoungeRoot } from "./shell/loungeRootChunk";
import { installFirstPopState } from "./utils/firstPopState";
import { installSignInLinkCapture } from "./utils/signInLink";

// Configure the generated API client (auth interceptors, base URL)
configureApiClient();

// A web sign-out whose logout call never reached the server: retry it now
// (until then no refresh restores that session; see serverSignOut.ts)
void settleOwedServerSignOut();

// Capture the PWA install prompt as early as possible — the browser can
// fire beforeinstallprompt before React mounts (side-effect import)
import "./utils/installPrompt";

// Register the service worker.
// registerType is "prompt": instead of silently reloading, we surface an
// "Update available" banner and apply the update on user consent.
Promise.all([
  import("virtual:pwa-register"),
  import("./utils/swUpdate"),
])
  .then(([{ registerSW }, { startServiceWorker }]) => startServiceWorker(registerSW))
  .catch((error) => {
    console.error("Failed to register service worker:", error);
  });

// Old password-reset emails link to /reset-password?token=...; HashRouter
// would ignore that path, so move it into the hash before rendering.
const hashUrl = pathLinkToHash(window.location);
if (hashUrl) {
  history.replaceState(null, "", hashUrl);
}

// A sign-in code's secret leaves the address bar before anything else runs, and before the router listens.
installSignInLinkCapture();

// The shell's chunk: fetch it now rather than after sign-in. A failure is retried, and shown, by AppShell.
loadLoungeRoot().catch(() => undefined);

// Before the router adds its own popstate listener: the system Back must hear each one first.
installFirstPopState();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <HashRouter>
        <App />
      </HashRouter>
    </QueryClientProvider>
  </StrictMode>
);
