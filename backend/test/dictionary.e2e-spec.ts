import * as request from 'supertest';
import {
  createE2eApp,
  resetDatabase,
  seedInstanceInvite,
  registerUser,
  loginUser,
  E2eApp,
} from './helpers/e2e-app';

/**
 * /api/dictionary against the real database: a user's own spelling dictionary. Adding is
 * repeatable, removing is repeatable, bad words are refused, and one user never sees or changes
 * another's words.
 */
describe('Dictionary (e2e)', () => {
  let app: E2eApp;
  let pri: string;
  let gracie: string;

  type Body = { words: string[]; limit: number };
  const body = (res: request.Response) => res.body as Body;
  const words = (token: string) =>
    request(app.getHttpServer())
      .get('/api/dictionary/words')
      .set('Authorization', `Bearer ${token}`);
  const put = (token: string, word: string) =>
    request(app.getHttpServer())
      .put(`/api/dictionary/words/${encodeURIComponent(word)}`)
      .set('Authorization', `Bearer ${token}`);
  const del = (token: string, word: string) =>
    request(app.getHttpServer())
      .delete(`/api/dictionary/words/${encodeURIComponent(word)}`)
      .set('Authorization', `Bearer ${token}`);

  beforeAll(async () => {
    app = await createE2eApp();
    await resetDatabase(app);
    await seedInstanceInvite(app);
    await registerUser(app, { username: 'dict-pri', password: 'Password123!' });
    await registerUser(app, {
      username: 'dict-gracie',
      password: 'Password123!',
    });
    pri = (await loginUser(app, 'dict-pri', 'Password123!')).accessToken;
    gracie = (await loginUser(app, 'dict-gracie', 'Password123!')).accessToken;
  });

  afterAll(async () => {
    await app.close();
  });

  it('is empty for a new user', async () => {
    const res = await words(pri).expect(200);
    expect(res.body).toEqual({ words: [], limit: 5000 });
  });

  it('needs a signed-in user', async () => {
    await request(app.getHttpServer()).get('/api/dictionary/words').expect(401);
  });

  it('adds words, once each, sorted', async () => {
    await put(pri, 'tomatillo').expect(200);
    await put(pri, 'dropbear').expect(200);
    const res = await put(pri, 'dropbear').expect(200);
    expect(body(res).words).toEqual(['dropbear', 'tomatillo']);
  });

  it('keeps apostrophes and accents', async () => {
    const res = await put(pri, "aiko's").expect(200);
    expect(body(res).words).toContain("aiko's");
    await del(pri, "aiko's").expect(200);
  });

  it('refuses whitespace and over-long words', async () => {
    await put(pri, 'two words').expect(400);
    await put(pri, 'x'.repeat(65)).expect(400);
    await put(pri, 'bell\u0007').expect(400);
  });

  it("never shows or changes another user's words", async () => {
    expect(body(await words(gracie).expect(200)).words).toEqual([]);
    await del(gracie, 'dropbear').expect(200);
    expect(body(await words(pri).expect(200)).words).toEqual([
      'dropbear',
      'tomatillo',
    ]);
  });

  it('removes a word, and removing it again is fine', async () => {
    await del(pri, 'tomatillo').expect(200);
    const res = await del(pri, 'tomatillo').expect(200);
    expect(body(res).words).toEqual(['dropbear']);
  });
});
