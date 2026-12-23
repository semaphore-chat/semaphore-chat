import React, { useState, useEffect, useRef } from 'react';
import {
  Box,
  Card,
  CardContent,
  Typography,
  Button,
  Dialog,
  DialogTitle,
  DialogContent,
  DialogActions,
  TextField,
  Alert,
  CircularProgress,
  Divider,
  Switch,
  FormControlLabel,
  ToggleButton,
  ToggleButtonGroup,
  alpha,
} from '@mui/material';
import {
  Settings,
  CheckCircle,
  Error as ErrorIcon,
  Palette,
  PrivacyTip,
} from '@mui/icons-material';
import axios from 'axios';
import NotificationSettings from '../components/Settings/NotificationSettings';
import InstallAppSettings from '../components/Settings/InstallAppSettings';
import NativeAppSettings from '../components/Settings/NativeAppSettings';
import { useNativeAppPlatform } from '../hooks/useNativeAppPlatform';
import { useNativeMove } from '../data/nativeMove';
import VoiceSettings from '../components/Settings/VoiceSettings';
import SessionsSettings from '../components/Settings/SessionsSettings';
import SettingsCardSkeleton from '../components/Settings/SettingsCardSkeleton';
import { useTheme, type ThemeIntensity } from '../contexts/ThemeContext';
import { accentColors } from '../theme/constants';
import { isElectron, hasElectronFeature, getElectronAPI } from '../utils/platform';
import { getActiveServer, updateServer } from '../utils/serverStorage';
import { clearTokens } from '../utils/tokenService';
import { useIsFetching, useQueryClient } from '@tanstack/react-query';
import { useParams } from 'react-router-dom';
import { usePrivacySettings } from '../data/privacySettings';
import { clearShellSessionState } from '../shell/sessionState';
import { clearDesignPreview } from '../shell/designPreview';
import { normalizeUrlForComparison } from '../config/env';
import { FormPageShell, type FormPageSection } from '../components/Common/PageShell';
import { useScrollSpy } from '../hooks/useScrollSpy';
import { useResponsive } from '../hooks/useResponsive';

interface HealthResponse {
  status: string;
  instanceName: string;
  version: string;
  timestamp: string;
}

/** How many times the cards' late data may pull the page back to the section named in the URL. */
const MAX_SECTION_RESCROLLS = 3;

/** Presses that scroll the page: one of them means the reader has taken over. */
const SCROLL_KEYS: Record<string, true> = {
  ArrowUp: true,
  ArrowDown: true,
  PageUp: true,
  PageDown: true,
  Home: true,
  End: true,
  ' ': true,
  Spacebar: true,
};

/**
 * The queries the cards above the sections load. Each one turns a skeleton into content and moves the sections
 * below it down the page, so the scroll to `/settings/:section` has to be repeated once they finish.
 */
const SETTINGS_CARD_QUERIES: Record<string, true> = {
  notificationsControllerGetSettings: true,
  pushNotificationsControllerGetVapidPublicKey: true,
  pushNotificationsControllerGetStatus: true,
  appearanceSettingsControllerGetSettings: true,
  authControllerGetSessions: true,
};

const isSettingsCardQuery = (query: { queryKey: readonly unknown[] }): boolean => {
  const id = (query.queryKey[0] as { _id?: string } | undefined)?._id;
  return id !== undefined && SETTINGS_CARD_QUERIES[id] === true;
};

/**
 * Settings > Privacy: whether pictures from other sites load on their own (`usePrivacySettings`, shared with the new
 * shell). An older server does not know the setting: nothing to switch, so no Privacy card and no nav entry.
 */
export const PrivacySettings: React.FC = () => {
  const { supported, loadRemoteContent, loading: isPending, error: isError, saving, saveFailed, setLoadRemoteContent } =
    usePrivacySettings();

  if (isPending) return <SettingsCardSkeleton rows={1} label="Loading privacy settings" />;
  // An older server does not know the setting: nothing to switch, and its pictures stay on.
  if (!supported) return null;

  return (
    <Card sx={{ mb: 3 }}>
      <CardContent>
        <Typography variant="h6" gutterBottom sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
          <PrivacyTip /> Privacy
        </Typography>
        <Divider sx={{ mb: 3 }} />
        {isError || loadRemoteContent === undefined ? (
          <Alert severity="error">Failed to load privacy settings</Alert>
        ) : (
          <>
            <FormControlLabel
              control={
                <Switch
                  checked={loadRemoteContent}
                  disabled={saving}
                  onChange={(event) => setLoadRemoteContent(event.target.checked)}
                  slotProps={{ input: { 'aria-describedby': 'load-remote-content-description' } }}
                />
              }
              label="Load pictures and previews from other sites"
            />
            <Typography
              id="load-remote-content-description"
              variant="caption"
              color="text.secondary"
              component="p"
              sx={{ ml: 6 }}
            >
              Shows link pictures, site icons, GIFs and webhook avatars automatically. Turn this off to keep other
              sites from seeing your IP address: links then show their text only. GIFs you browse in the GIF picker
              always load. It applies to this app in the browser and the current desktop app; older desktop builds and
              other clients may still load pictures.
            </Typography>
            {saveFailed && (
              <Alert severity="error" sx={{ mt: 2 }}>
                Could not save the setting. Try again.
              </Alert>
            )}
          </>
        )}
      </CardContent>
    </Card>
  );
};

export const AppearanceSettings: React.FC = () => {
  const { settings, newDesign, setNewDesign, setAccentColor, setIntensity, toggleMode } = useTheme();
  const showNewDesign = !isElectron();

  const handleIntensityChange = (
    _event: React.MouseEvent<HTMLElement>,
    newIntensity: ThemeIntensity | null
  ) => {
    if (newIntensity) {
      setIntensity(newIntensity);
    }
  };

  return (
    <Card sx={{ mb: 3 }}>
      <CardContent>
        <Typography variant="h6" gutterBottom sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
          <Palette /> Appearance
        </Typography>
        <Divider sx={{ mb: 3 }} />

        {/* Dark/Light Mode Toggle */}
        <Box sx={{ mb: 3 }}>
          <Typography variant="subtitle2" gutterBottom>
            Theme Mode
          </Typography>
          <FormControlLabel
            control={
              <Switch
                checked={settings.mode === 'dark'}
                onChange={toggleMode}
              />
            }
            label={settings.mode === 'dark' ? 'Dark Mode' : 'Light Mode'}
          />
        </Box>

        {/* Accent Color Selection */}
        <Box sx={{ mb: 3 }}>
          <Typography variant="subtitle2" gutterBottom>
            Accent Color
          </Typography>
          <Box sx={{ display: 'flex', gap: 1.5, flexWrap: 'wrap' }}>
            {accentColors.map((color) => (
              <Box
                key={color.id}
                onClick={() => setAccentColor(color.id)}
                sx={{
                  width: 48,
                  height: 48,
                  borderRadius: 2,
                  backgroundColor: color.primary,
                  cursor: 'pointer',
                  border: settings.accentColor === color.id
                    ? '3px solid white'
                    : '3px solid transparent',
                  boxShadow: settings.accentColor === color.id
                    ? `0 0 0 2px ${color.primary}`
                    : 'none',
                  transition: 'all 0.2s ease',
                  '&:hover': {
                    transform: 'scale(1.1)',
                    boxShadow: `0 4px 12px ${alpha(color.primary, 0.4)}`,
                  },
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                }}
                title={color.name}
              >
                {settings.accentColor === color.id && (
                  <CheckCircle sx={{ color: 'white', fontSize: 'icon.2xl' }} />
                )}
              </Box>
            ))}
          </Box>
          <Typography variant="caption" color="text.secondary" sx={{ mt: 1, display: 'block' }}>
            {accentColors.find((c) => c.id === settings.accentColor)?.name}
          </Typography>
        </Box>

        {/* Theme Intensity */}
        <Box sx={{ mb: showNewDesign ? 3 : 0 }}>
          <Typography variant="subtitle2" gutterBottom>
            Theme Intensity
          </Typography>
          <ToggleButtonGroup
            value={settings.intensity}
            exclusive
            onChange={handleIntensityChange}
            size="small"
          >
            <ToggleButton value="minimal">
              Minimal
            </ToggleButton>
            <ToggleButton value="balanced">
              Balanced
            </ToggleButton>
            <ToggleButton value="vibrant">
              Vibrant
            </ToggleButton>
          </ToggleButtonGroup>
          <Typography variant="caption" color="text.secondary" sx={{ mt: 1, display: 'block' }}>
            {settings.intensity === 'minimal'
              ? 'Clean, neutral look with minimal accent color'
              : settings.intensity === 'balanced'
              ? 'Soft gradients and accent color highlights'
              : 'Bold, eye-catching accent colors throughout'}
          </Typography>
        </Box>

        {/* The way back to the old design (web only: the desktop app always shows it) */}
        {showNewDesign && (
          <Box>
            <Typography variant="subtitle2" gutterBottom>
              Design
            </Typography>
            <FormControlLabel
              control={
                <Switch
                  checked={newDesign}
                  onChange={(e) => {
                    // The switch says what this tab shows: a preview or "Use the old design" must not outrank it.
                    clearDesignPreview();
                    setNewDesign(e.target.checked);
                  }}
                />
              }
              label="New design"
            />
            <Typography variant="caption" color="text.secondary" sx={{ display: 'block' }}>
              The old design will be removed in the next release. Synced to your account.
            </Typography>
          </Box>
        )}
      </CardContent>
    </Card>
  );
};

const SettingsPage: React.FC = () => {
  const queryClient = useQueryClient();
  const [isElectronApp, setIsElectronApp] = useState(false);
  const { isDesktop } = useResponsive();
  // Same (shared) query as PrivacySettings, so the nav and the card agree.
  const { supported: showPrivacy } = usePrivacySettings();

  const nativeApp = useNativeAppPlatform();
  const nativeMove = useNativeMove();

  // Section nav for the desktop form shell; the Electron-only section only when present.
  const sections: FormPageSection[] = [
    { id: 'settings-notifications', label: 'Notifications' },
    { id: 'settings-voice', label: 'Voice & video' },
    { id: 'settings-appearance', label: 'Appearance' },
    ...(showPrivacy ? [{ id: 'settings-privacy', label: 'Privacy' }] : []),
    { id: 'settings-sessions', label: 'Sessions' },
    ...(nativeApp || nativeMove ? [{ id: 'settings-app', label: 'Get the app' }] : []),
    ...(isElectronApp ? [{ id: 'settings-desktop-app', label: 'Desktop app' }] : []),
  ];
  const [activeSection, scrollToSection] = useScrollSpy(sections.map((section) => section.id));
  // `/settings/:section` (the old shell's nav links, and the new shell's when the design is off): open on that section.
  const { section } = useParams<{ section?: string }>();
  const sectionId = section && sections.some((entry) => entry.id === `settings-${section}`) ? `settings-${section}` : undefined;
  useEffect(() => {
    if (sectionId) scrollToSection(sectionId);
  }, [sectionId, scrollToSection]);

  // The sections sit below the cards, whose skeletons are shorter than their loaded content. Re-run the scroll
  // to `/settings/:section` once those loads settle (a few times at most), and never after the reader has
  // scrolled, wheeled, touched, pressed or pressed a scroll key themselves.
  const pendingCardLoads = useIsFetching({ predicate: isSettingsCardQuery });
  const sectionRescrolls = useRef(0);
  const sawCardLoads = useRef(false);
  const readerTookOver = useRef(false);
  useEffect(() => {
    const takeOver = (event: Event) => {
      if (event.type === 'keydown' && SCROLL_KEYS[(event as KeyboardEvent).key] !== true) return;
      readerTookOver.current = true;
    };
    const passive = { passive: true } as const;
    window.addEventListener('wheel', takeOver, passive);
    window.addEventListener('touchmove', takeOver, passive);
    window.addEventListener('pointerdown', takeOver, passive);
    window.addEventListener('keydown', takeOver);
    return () => {
      window.removeEventListener('wheel', takeOver);
      window.removeEventListener('touchmove', takeOver);
      window.removeEventListener('pointerdown', takeOver);
      window.removeEventListener('keydown', takeOver);
    };
  }, []);
  useEffect(() => {
    if (!sectionId) return;
    // The direct check matters on mount, when this render's count can still predate the cards' fetches.
    if (pendingCardLoads > 0 || queryClient.isFetching({ predicate: isSettingsCardQuery }) > 0) {
      sawCardLoads.current = true;
      return;
    }
    if (!sawCardLoads.current || readerTookOver.current) return;
    if (sectionRescrolls.current >= MAX_SECTION_RESCROLLS) return;
    sectionRescrolls.current += 1;
    scrollToSection(sectionId);
  }, [sectionId, pendingCardLoads, queryClient, scrollToSection]);
  const [currentBackendUrl, setCurrentBackendUrl] = useState<string | null>(null);
  const [appVersion, setAppVersion] = useState<string | null>(null);
  const [backendVersion, setBackendVersion] = useState<string | null>(null);
  const [instanceName, setInstanceName] = useState<string | null>(null);
  const [activeServerId, setActiveServerId] = useState<string | null>(null);

  // Dialog state
  const [dialogOpen, setDialogOpen] = useState(false);
  const [newBackendUrl, setNewBackendUrl] = useState('');
  const [isValidating, setIsValidating] = useState(false);
  const [validationError, setValidationError] = useState<string | null>(null);
  const [validationSuccess, setValidationSuccess] = useState<string | null>(null);

  useEffect(() => {
    if (!isElectron()) return;

    setIsElectronApp(true);

    // Get current backend URL from serverStorage
    const activeServer = getActiveServer();
    if (activeServer) {
      setCurrentBackendUrl(activeServer.url);
      setActiveServerId(activeServer.id);

      // Fetch backend version and instance name from health endpoint
      axios.get<HealthResponse>(`${activeServer.url}/api/health`)
        .then(response => {
          setBackendVersion(response.data.version);
          setInstanceName(response.data.instanceName || null);
        })
        .catch(() => {
          // Ignore errors
        });
    }

    // Get app version from Electron API
    if (hasElectronFeature('getAppVersion')) {
      getElectronAPI()?.getAppVersion?.()
        .then(version => {
          setAppVersion(version);
        })
        .catch(() => {
          // Ignore errors
        });
    }
  }, []);

  const validateBackendUrl = async (url: string): Promise<boolean> => {
    // Strip trailing slashes
    const cleanUrl = url.replace(/\/+$/, '');

    // Validate URL format
    try {
      const urlObj = new URL(cleanUrl);
      if (!['http:', 'https:'].includes(urlObj.protocol)) {
        setValidationError('URL must start with http:// or https://');
        return false;
      }
    } catch {
      setValidationError('Please enter a valid URL (e.g., https://chat.example.com)');
      return false;
    }

    // Test connection to /api/health
    try {
      const response = await axios.get<HealthResponse>(`${cleanUrl}/api/health`, {
        timeout: 10000, // 10 second timeout
      });

      if (response.data && response.data.status === 'ok') {
        const instanceName = response.data.instanceName || 'Unknown Instance';
        setValidationSuccess(`Connected to: ${instanceName}`);
        return true;
      } else {
        setValidationError('Server responded but health check failed');
        return false;
      }
    } catch (error) {
      if (axios.isAxiosError(error)) {
        if (error.code === 'ECONNABORTED') {
          setValidationError('Connection timed out. Please check the URL and try again.');
        } else if (error.code === 'ERR_NETWORK' || error.message.includes('Network Error')) {
          setValidationError(`Cannot connect to ${cleanUrl}. Please check the URL.`);
        } else if (error.response) {
          setValidationError(`Server error: ${error.response.status} ${error.response.statusText}`);
        } else {
          setValidationError(`Failed to connect: ${error.message}`);
        }
      } else {
        setValidationError('An unexpected error occurred');
      }
      return false;
    }
  };

  const handleOpenDialog = () => {
    setNewBackendUrl(currentBackendUrl || '');
    setDialogOpen(true);
    setValidationError(null);
    setValidationSuccess(null);
  };

  const handleCloseDialog = () => {
    setDialogOpen(false);
    setNewBackendUrl('');
    setValidationError(null);
    setValidationSuccess(null);
  };

  const handleSaveBackendUrl = async () => {
    if (!newBackendUrl.trim()) {
      setValidationError('Please enter a backend URL');
      return;
    }

    setIsValidating(true);
    setValidationError(null);
    setValidationSuccess(null);

    const cleanUrl = newBackendUrl.trim().replace(/\/+$/, '');
    const isValid = await validateBackendUrl(cleanUrl);

    setIsValidating(false);

    if (isValid) {
      // A session (refresh token) belongs to the server it came from: sign
      // out before pointing the app at a different one, or the reloaded app
      // would send this server's refresh token to the new server.
      if (
        normalizeUrlForComparison(cleanUrl) !==
        normalizeUrlForComparison(currentBackendUrl ?? '')
      ) {
        clearTokens();
        // The new design's state of this server's session goes with it (I5).
        clearShellSessionState(queryClient);
        try {
          await getElectronAPI()?.deleteRefreshToken?.();
        } catch {
          // clearTokens already asked; nothing more to do
        }
      }

      // Update the active server in serverStorage
      if (activeServerId) {
        updateServer(activeServerId, { url: cleanUrl });
      }

      // Reload the app to apply the new configuration
      setTimeout(() => {
        window.location.reload();
      }, 1500);
    }
  };

  const body = (
    <>

      {/* Install App Section (web, only when installable) */}
      <InstallAppSettings />

      {/* Notification Settings Section */}
      <Box id="settings-notifications" sx={{ mb: 3, scrollMarginTop: 24 }}>
        <NotificationSettings />
      </Box>

      {/* Voice & Video Settings Section */}
      <Box id="settings-voice" sx={{ scrollMarginTop: 24 }}>
        <VoiceSettings />
      </Box>

      {/* Appearance Settings Section */}
      <Box id="settings-appearance" sx={{ scrollMarginTop: 24 }}>
        <AppearanceSettings />
      </Box>

      {/* Privacy Settings Section */}
      <Box id="settings-privacy" sx={{ scrollMarginTop: 24 }}>
        <PrivacySettings />
      </Box>

      {/* Sessions Settings Section */}
      <Box id="settings-sessions" sx={{ scrollMarginTop: 24 }}>
        <SessionsSettings />
      </Box>

      {/* The native app for this device, or the desktop app's move to it */}
      <NativeAppSettings />

      {/* Backend Configuration Section (Electron only) */}
      {isElectronApp && (
        <Box id="settings-desktop-app" sx={{ scrollMarginTop: 24 }}>
          <Card sx={{ mb: 3 }}>
            <CardContent>
              <Typography variant="h6" gutterBottom>
                Backend Configuration
              </Typography>
              <Divider sx={{ mb: 2 }} />

              <Typography variant="body2" color="text.secondary" paragraph>
                Current backend URL:
              </Typography>
              <Typography variant="body1" sx={{ fontFamily: 'monospace', mb: 2 }}>
                {currentBackendUrl || 'Not configured'}
              </Typography>

              <Button variant="contained" onClick={handleOpenDialog}>
                Change Backend URL
              </Button>

              <Alert severity="warning" sx={{ mt: 2 }}>
                Changing the backend URL will reload the application.
              </Alert>
            </CardContent>
          </Card>

          {/* App Information Section */}
          <Card>
            <CardContent>
              <Typography variant="h6" gutterBottom>
                App Information
              </Typography>
              <Divider sx={{ mb: 2 }} />

              <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
                {instanceName && (
                  <Box sx={{ display: 'flex', justifyContent: 'space-between' }}>
                    <Typography variant="body2" color="text.secondary">
                      Instance:
                    </Typography>
                    <Typography variant="body2">
                      {instanceName}
                    </Typography>
                  </Box>
                )}
                <Box sx={{ display: 'flex', justifyContent: 'space-between' }}>
                  <Typography variant="body2" color="text.secondary">
                    App Version:
                  </Typography>
                  <Typography variant="body2">
                    {appVersion || 'Unknown'}
                  </Typography>
                </Box>
                <Box sx={{ display: 'flex', justifyContent: 'space-between' }}>
                  <Typography variant="body2" color="text.secondary">
                    Backend Version:
                  </Typography>
                  <Typography variant="body2">
                    {backendVersion || 'Unknown'}
                  </Typography>
                </Box>
              </Box>
            </CardContent>
          </Card>
        </Box>
      )}

      {/* Change Backend URL Dialog */}
      <Dialog open={dialogOpen} onClose={handleCloseDialog} maxWidth="sm" fullWidth>
        <DialogTitle>Change Backend URL</DialogTitle>
        <DialogContent>
          <Typography variant="body2" color="text.secondary" paragraph>
            Enter the URL of your Semaphore Chat backend server. The app will reload after the change.
          </Typography>

          <TextField
            // eslint-disable-next-line jsx-a11y/no-autofocus -- first field of a dialog the user just opened (WAI-ARIA dialog pattern: move focus into it)
            autoFocus
            fullWidth
            label="Backend URL"
            placeholder="https://chat.example.com"
            value={newBackendUrl}
            onChange={(e) => setNewBackendUrl(e.target.value)}
            disabled={isValidating}
            sx={{ mt: 2 }}
            helperText="The URL should not include /api or trailing slashes"
          />

          {validationError && (
            <Alert severity="error" icon={<ErrorIcon />} sx={{ mt: 2 }}>
              {validationError}
            </Alert>
          )}

          {validationSuccess && (
            <Alert severity="success" icon={<CheckCircle />} sx={{ mt: 2 }}>
              {validationSuccess}
              <Typography variant="body2" sx={{ mt: 1 }}>
                Reloading app...
              </Typography>
            </Alert>
          )}
        </DialogContent>
        <DialogActions>
          <Button onClick={handleCloseDialog} disabled={isValidating}>
            Cancel
          </Button>
          <Button
            onClick={handleSaveBackendUrl}
            variant="contained"
            disabled={isValidating || !newBackendUrl.trim()}
            startIcon={isValidating && <CircularProgress size={20} />}
          >
            {isValidating ? 'Testing...' : 'Save & Reload'}
          </Button>
        </DialogActions>
      </Dialog>
    </>
  );

  if (isDesktop) {
    return (
      <FormPageShell
        title={
          <Box component="span" sx={{ display: 'inline-flex', alignItems: 'center', gap: 1 }}>
            <Settings /> Settings
          </Box>
        }
        sections={sections}
        activeSection={activeSection}
        onSelectSection={scrollToSection}
        navLabel="Settings sections"
        align="center"
      >
        {body}
      </FormPageShell>
    );
  }

  return (
    <Box sx={{ p: 4 }}>
      <Typography variant="h4" gutterBottom sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
        <Settings /> Settings
      </Typography>
      {body}
    </Box>
  );
};

export default SettingsPage;
