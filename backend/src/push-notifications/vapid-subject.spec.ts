import {
  DEFAULT_VAPID_SUBJECT,
  resolveVapidSubject,
  type VapidSubjectInput,
} from './vapid-subject';

describe('resolveVapidSubject', () => {
  const cases: Array<{
    name: string;
    input: VapidSubjectInput;
    subject: string;
    localContact: boolean;
  }> = [
    {
      name: 'uses VAPID_SUBJECT over everything',
      input: {
        envSubject: 'mailto:admin@example.com',
        storedSubject: 'mailto:stored@example.com',
        publicAppUrl: 'https://chat.example.com',
      },
      subject: 'mailto:admin@example.com',
      localContact: false,
    },
    {
      name: 'prefers a stored subject over the public address',
      input: {
        storedSubject: 'mailto:stored@example.com',
        publicAppUrl: 'https://chat.example.com',
      },
      subject: 'mailto:stored@example.com',
      localContact: false,
    },
    {
      name: 'ignores a stored localhost default',
      input: {
        storedSubject: DEFAULT_VAPID_SUBJECT,
        publicAppUrl: 'https://chat.example.com/',
      },
      subject: 'https://chat.example.com',
      localContact: false,
    },
    {
      name: 'ignores a stored blank subject',
      input: { storedSubject: '   ', publicAppUrl: 'https://chat.example.com' },
      subject: 'https://chat.example.com',
      localContact: false,
    },
    {
      name: 'uses the saved public address without PUBLIC_APP_URL',
      input: { savedPublicUrl: 'https://saved.example.com' },
      subject: 'https://saved.example.com',
      localContact: false,
    },
    {
      name: 'prefers PUBLIC_APP_URL over the saved address',
      input: {
        publicAppUrl: 'https://chat.example.com',
        savedPublicUrl: 'https://saved.example.com',
      },
      subject: 'https://chat.example.com',
      localContact: false,
    },
    {
      name: 'ignores a saved http address',
      input: { savedPublicUrl: 'http://saved.example.com' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'keeps only the origin, port included',
      input: { publicAppUrl: 'https://example.com:8443/chat/' },
      subject: 'https://example.com:8443',
      localContact: false,
    },
    {
      name: 'falls back to the default when the public address is http',
      input: { publicAppUrl: 'http://chat.example.com' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'rejects https://localhost:3000 as the public address',
      input: { publicAppUrl: 'https://localhost:3000' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'rejects https://localhost./ as the public address',
      input: { publicAppUrl: 'https://localhost./' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'rejects https://chat.localhost as the public address',
      input: { publicAppUrl: 'https://chat.localhost' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'rejects https://127.0.0.1:3000 as the public address',
      input: { publicAppUrl: 'https://127.0.0.1:3000' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'rejects https://127.1.2.3 as the public address',
      input: { publicAppUrl: 'https://127.1.2.3' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'rejects https://[::1] as the public address',
      input: { publicAppUrl: 'https://[::1]' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'rejects not a url as the public address',
      input: { publicAppUrl: 'not a url' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'rejects https://user:pass@chat.example.com/ as the public address',
      input: { publicAppUrl: 'https://user:pass@chat.example.com/' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'rejects https://chat.example.com/?x=1 as the public address',
      input: { publicAppUrl: 'https://chat.example.com/?x=1' },
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
    {
      name: 'flags the explicit contact mailto:me@localhost.',
      input: { envSubject: 'mailto:me@localhost.' },
      subject: 'mailto:me@localhost.',
      localContact: true,
    },
    {
      name: 'flags the explicit contact mailto:me@127.8.0.1',
      input: { envSubject: 'mailto:me@127.8.0.1' },
      subject: 'mailto:me@127.8.0.1',
      localContact: true,
    },
    {
      name: 'flags the explicit contact mailto:me@app.localhost',
      input: { envSubject: 'mailto:me@app.localhost' },
      subject: 'mailto:me@app.localhost',
      localContact: true,
    },
    {
      name: 'flags the explicit contact https://localhost:3000',
      input: { envSubject: 'https://localhost:3000' },
      subject: 'https://localhost:3000',
      localContact: true,
    },
    {
      name: 'flags the explicit contact https://127.0.0.2/x',
      input: { envSubject: 'https://127.0.0.2/x' },
      subject: 'https://127.0.0.2/x',
      localContact: true,
    },
    {
      name: 'does not flag a real https contact',
      input: { envSubject: 'https://example.com/contact' },
      subject: 'https://example.com/contact',
      localContact: false,
    },
    {
      name: 'falls back to the default when nothing is known',
      input: {},
      subject: DEFAULT_VAPID_SUBJECT,
      localContact: true,
    },
  ];

  it.each(cases)('$name', ({ input, subject, localContact }) => {
    expect(resolveVapidSubject(input)).toEqual({ subject, localContact });
  });
});
