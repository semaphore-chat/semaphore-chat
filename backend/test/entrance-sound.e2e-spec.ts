import './helpers/throttled-env';
import { randomUUID } from 'crypto';
import * as request from 'supertest';
import { DatabaseService } from '@/database/database.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';

describe('Entrance sounds (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;

  const token: Record<'owner' | 'alice' | 'bob', string> = {
    owner: '',
    alice: '',
    bob: '',
  };
  const id: Record<'owner' | 'alice' | 'bob', string> = {
    owner: '',
    alice: '',
    bob: '',
  };
  let ipCounter = 1;
  const nextIp = () => `10.0.0.${ipCounter++}`;

  const http = () => request(app.getHttpServer());
  const bearer = (who: keyof typeof token) => `Bearer ${token[who]}`;

  const getEntrance = (who: keyof typeof token, communityId: string) =>
    http()
      .get(`/api/soundboard/community/${communityId}/entrance`)
      .set('Authorization', bearer(who))
      .set('X-Forwarded-For', nextIp());

  const putEntrance = (
    who: keyof typeof token,
    communityId: string,
    soundId: string | null,
    ip = nextIp(),
  ) =>
    http()
      .put(`/api/soundboard/community/${communityId}/entrance`)
      .set('Authorization', bearer(who))
      .set('X-Forwarded-For', ip)
      .send({ soundId });

  /** A fresh community with alice and bob as members. */
  async function community(): Promise<string> {
    const res = await http()
      .post('/api/community')
      .set('Authorization', bearer('owner'))
      .send({ name: `entrance-${randomUUID()}`, description: 'e2e' })
      .expect(201);
    const created = res.body as { id: string };
    const communityId = created.id;
    for (const who of ['alice', 'bob'] as const) {
      await http()
        .post('/api/membership')
        .set('Authorization', bearer('owner'))
        .send({ userId: id[who], communityId })
        .expect(201);
    }
    return communityId;
  }

  async function createSound(communityId: string, name: string) {
    const file = await db.file.create({
      data: {
        filename: `${name}.mp3`,
        mimeType: 'audio/mpeg',
        fileType: 'AUDIO',
        size: 10,
        checksum: `entrance-${name}-${randomUUID()}`,
        resourceType: 'SOUNDBOARD_SOUND',
        fileCommunityId: communityId,
        storageType: 'LOCAL',
        storagePath: `test/${name}.mp3`,
      },
    });
    return db.soundboardSound.create({
      data: { communityId, name: `${name}-${randomUUID()}`, fileId: file.id },
    });
  }

  beforeAll(async () => {
    app = await createE2eApp({ trustProxy: true });
    db = app.get(DatabaseService);
    await resetDatabase(app);
    await seedInstanceInvite(app);

    for (const who of ['owner', 'alice', 'bob'] as const) {
      const creds = { username: `ent-${who}`, password: 'Password123!' };
      id[who] = (await registerUser(app, creds)).id;
      token[who] = (
        await loginUser(app, creds.username, creds.password)
      ).accessToken;
    }
  });

  afterAll(async () => {
    process.env.NODE_ENV = 'test';
    await app.close();
  });

  it('starts empty and keeps each person’s choice apart', async () => {
    const communityId = await community();
    const first = await createSound(communityId, 'first');
    const second = await createSound(communityId, 'second');

    await getEntrance('alice', communityId).expect(200, {
      communityId,
      soundId: null,
      soundDeleted: false,
    });

    await putEntrance('alice', communityId, first.id).expect(200, {
      communityId,
      soundId: first.id,
      soundDeleted: false,
    });
    await putEntrance('bob', communityId, second.id).expect(200, {
      communityId,
      soundId: second.id,
      soundDeleted: false,
    });

    await getEntrance('alice', communityId).expect(200, {
      communityId,
      soundId: first.id,
      soundDeleted: false,
    });
    await getEntrance('bob', communityId).expect(200, {
      communityId,
      soundId: second.id,
      soundDeleted: false,
    });
  });

  it('removes the choice when the member leaves', async () => {
    const communityId = await community();
    const sound = await createSound(communityId, 'leave');
    await putEntrance('alice', communityId, sound.id).expect(200);
    await expect(
      db.entranceSound.findUnique({
        where: { userId_communityId: { userId: id.alice, communityId } },
      }),
    ).resolves.not.toBeNull();

    await http()
      .delete(`/api/membership/leave/${communityId}`)
      .set('Authorization', bearer('alice'))
      .expect(204);

    await expect(
      db.entranceSound.findUnique({
        where: { userId_communityId: { userId: id.alice, communityId } },
      }),
    ).resolves.toBeNull();
  });

  it('keeps the row with a null sound when the sound is deleted', async () => {
    const communityId = await community();
    const sound = await createSound(communityId, 'deleted');
    await putEntrance('bob', communityId, sound.id).expect(200);

    await http()
      .delete(`/api/soundboard/community/${communityId}/${sound.id}`)
      .set('Authorization', bearer('owner'))
      .expect(204);

    const row = await db.entranceSound.findUniqueOrThrow({
      where: { userId_communityId: { userId: id.bob, communityId } },
    });
    expect(row.soundId).toBeNull();
    await getEntrance('bob', communityId).expect(200, {
      communityId,
      soundId: null,
      soundDeleted: true,
    });
  });

  it('404s a server owner who is not a member of the community', async () => {
    const communityId = await community();
    const sound = await createSound(communityId, 'owner');
    await db.membership.delete({
      where: {
        userId_communityId: { userId: id.owner, communityId },
      },
    });

    await putEntrance('owner', communityId, sound.id).expect(404);
  });

  it('limits changes to 10 a minute', async () => {
    const communityId = await community();
    const sound = await createSound(communityId, 'throttle');
    const ip = nextIp();

    for (let i = 0; i < 10; i++) {
      await putEntrance('bob', communityId, sound.id, ip).expect(200);
    }
    await putEntrance('bob', communityId, sound.id, ip).expect(429);
  });
});
