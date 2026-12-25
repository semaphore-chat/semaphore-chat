import './helpers/throttled-env';
import * as request from 'supertest';
import { createE2eApp, E2eApp, resetDatabase } from './helpers/e2e-app';

/** The provider routes' own limits (#287), with real requests (T17). */
describe('OIDC rate limits (e2e)', () => {
  let app: E2eApp;

  beforeAll(async () => {
    app = await createE2eApp();
    await resetDatabase(app);
  });

  afterAll(async () => {
    process.env.NODE_ENV = 'test';
    await app.close();
  });

  it.each([
    ['post', 'start', 5],
    ['get', 'callback', 5],
    ['post', 'resolve', 5],
    ['post', 'create', 3],
    ['post', 'link-existing', 3],
  ] as const)(
    'refuses %s %s after %i in a second',
    async (method, route, limit) => {
      const statuses: number[] = [];
      for (let i = 0; i <= limit; i++) {
        const res = await request(app.getHttpServer())[method](
          `/api/auth/oidc/${route}`,
        );
        statuses.push(res.status);
      }

      expect(statuses.indexOf(429)).toBe(limit);
    },
  );
});
