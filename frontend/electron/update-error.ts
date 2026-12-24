/**
 * Releases after this app's last one carry no `latest.yml` / `latest-linux.yml`, which electron-updater
 * reports as an error. For this app it means there is nothing newer. No Electron imports, for the tests.
 */
export function isNoUpdateError(error: unknown): boolean {
  return (error as { code?: unknown } | null | undefined)?.code === 'ERR_UPDATER_CHANNEL_FILE_NOT_FOUND';
}
