import { Logger } from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { createOidcClient } from './oidc.module';

describe('createOidcClient', () => {
  const warn = jest.spyOn(Logger.prototype, 'warn').mockImplementation();
  beforeEach(() => warn.mockClear());
  afterAll(() => warn.mockRestore());

  const start = (value?: string) =>
    createOidcClient(new ConfigService({ OIDC_ALLOW_INSECURE_HTTP: value }));

  it('warns at start when plain http providers are allowed', () => {
    start('true');
    expect(warn).toHaveBeenCalledWith(
      expect.stringContaining('OIDC_ALLOW_INSECURE_HTTP is on'),
    );
  });

  it.each([undefined, 'false'])('says nothing for %s', (value) => {
    start(value);
    expect(warn).not.toHaveBeenCalled();
  });
});
