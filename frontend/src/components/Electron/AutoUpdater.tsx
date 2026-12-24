/**
 * Holds the app's one subscription to the Electron updater (data/appUpdate.ts). Renders nothing:
 * the update shows in the banner row of the shell and of the sign-in screens. Outside Electron it
 * does nothing.
 */
import { useEffect } from 'react';
import { useElectronAPI } from '../../contexts/ElectronContext';
import { connectAppUpdates } from '../../data/appUpdate';

export const AutoUpdater = () => {
  const electronAPI = useElectronAPI();

  useEffect(() => {
    if (!electronAPI) return;
    return connectAppUpdates(electronAPI);
  }, [electronAPI]);

  return null;
};

export default AutoUpdater;
