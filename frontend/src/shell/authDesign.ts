/**
 * Whether the auth screens show the Lounge's design: the same switch as the signed-in shell
 * (`useNewDesignEnabled`: `?design=`, this tab's preview, then the account setting), except in the
 * desktop app, which stays on the classic screens.
 */
import { useLocation } from 'react-router-dom';
import { isElectron } from '../utils/platform';
import { useNewDesignEnabled } from './useShellChoice';

export function useAuthDesignEnabled(): boolean {
  const enabled = useNewDesignEnabled(useLocation().search);
  return !isElectron() && enabled;
}
