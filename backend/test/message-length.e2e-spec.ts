import { ErrorCode, MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

/**
 * The server caps message text at MAX_MESSAGE_LENGTH Unicode code points and
 * publishes the same number in the public settings, so a client can enforce
 * the limit before it sends.
 */
describe('Message length (e2e)', () => {
  const names = ['owner', 'member'] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;
  let channelId: string;

  const spans = (text: string) => [
    {
      type: 'PLAINTEXT',
      text,
      userId: null,
      specialKind: null,
      communityId: null,
      aliasId: null,
    },
  ];
  const send = (text: string) =>
    f
      .http()
      .post('/api/messages')
      .set('Authorization', f.bearer('member'))
      .send({ channelId, spans: spans(text), attachments: [] });

  beforeAll(async () => {
    f = await authzFixture('msglen', names);
    const community = await f.community();
    channelId = community.generalChannel;
    await f.join(community.id, 'member');
  });

  afterAll(async () => {
    await f.app.close();
  });

  it('advertises the limit in the public settings', async () => {
    const res = await f.http().get('/api/instance/settings/public').expect(200);

    expect(res.body).toMatchObject({ maxMessageLength: MAX_MESSAGE_LENGTH });
  });

  it('accepts a message of exactly the maximum length', async () => {
    await send('a'.repeat(MAX_MESSAGE_LENGTH)).expect(201);
  });

  it('rejects a message one character over with the shared message and code', async () => {
    const res = await send('a'.repeat(MAX_MESSAGE_LENGTH + 1)).expect(400);

    expect(res.body).toMatchObject({
      statusCode: 400,
      message: `Message is too long (max ${MAX_MESSAGE_LENGTH} characters)`,
      errorCode: ErrorCode.MESSAGE_TOO_LONG,
    });
  });

  it('counts an emoji as one code point, not two', async () => {
    await send('😀'.repeat(MAX_MESSAGE_LENGTH)).expect(201);
    await send('😀'.repeat(MAX_MESSAGE_LENGTH + 1)).expect(400);
  });
});
