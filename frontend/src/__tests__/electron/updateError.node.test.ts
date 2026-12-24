// @vitest-environment node
import { describe, it, expect } from 'vitest';
import { isNoUpdateError } from '../../../electron/update-error';

/** As builder-util-runtime's `newError` makes them. */
const updaterError = (code: string) => Object.assign(new Error('Cannot find latest.yml'), { code });

describe('isNoUpdateError', () => {
  it('takes a release without the channel file as no update', () => {
    expect(isNoUpdateError(updaterError('ERR_UPDATER_CHANNEL_FILE_NOT_FOUND'))).toBe(true);
  });

  it.each([
    updaterError('ERR_UPDATER_LATEST_VERSION_NOT_FOUND'),
    updaterError('ERR_UPDATER_INVALID_RELEASE_FEED'),
    new Error('net::ERR_INTERNET_DISCONNECTED'),
    undefined,
    null,
  ])('keeps every other error (%o)', (error) => {
    expect(isNoUpdateError(error)).toBe(false);
  });
});
