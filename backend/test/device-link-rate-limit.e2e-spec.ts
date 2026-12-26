import './helpers/throttled-env';
import * as request from 'supertest';
import { createE2eApp, E2eApp, resetDatabase } from './helpers/e2e-app';

/** The per-address limits of signing in with a code, with real requests. */
describe('Sign-in with a code: rate limits (e2e)', () => {
  let app: E2eApp;

  beforeAll(async () => {
    app = await createE2eApp();
    await resetDatabase(app);
  });

  afterAll(async () => {
    process.env.NODE_ENV = 'test';
    await app.close();
  });

  it('refuses a claim after 4 in a second', async () => {
    const statuses: number[] = [];
    for (let i = 0; i <= 4; i++) {
      const res = await request(app.getHttpServer()).post(
        '/api/auth/device-link/claim',
      );
      statuses.push(res.status);
    }
    expect(statuses.indexOf(429)).toBe(4);
  });
});
