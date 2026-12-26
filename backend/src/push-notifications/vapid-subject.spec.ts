import {
  DEFAULT_VAPID_SUBJECT,
  resolveVapidSubject,
  type VapidSubjectInput,
  type VapidSubjectDecision,
} from './vapid-subject';

describe('resolveVapidSubject', () => {
  const cases: Array<{
    name: string;
    input: VapidSubjectInput;
    expected: VapidSubjectDecision;
  }> = [
    {
      name: 'uses VAPID_SUBJECT when set, over stored and public address',
      input: {
        envSubject: 'mailto:admin@example.com',
        storedSubject: 'mailto:stored@example.com',
        publicAppUrl: 'https://chat.example.com',
      },
      expected: {
        subject: 'mailto:admin@example.com',
        usesDefault: false,
        replaceStoredSubject: false,
      },
    },
    {
      name: 'prefers a stored non-default subject over the public address',
      input: {
        storedSubject: 'mailto:stored@example.com',
        publicAppUrl: 'https://chat.example.com',
      },
      expected: {
        subject: 'mailto:stored@example.com',
        usesDefault: false,
        replaceStoredSubject: false,
      },
    },
    {
      name: 'replaces a stored localhost subject with an https public address',
      input: {
        storedSubject: DEFAULT_VAPID_SUBJECT,
        publicAppUrl: 'https://chat.example.com/',
      },
      expected: {
        subject: 'https://chat.example.com',
        usesDefault: false,
        replaceStoredSubject: true,
      },
    },
    {
      name: 'replaces a stored empty subject with an https public address',
      input: {
        storedSubject: '   ',
        publicAppUrl: 'https://chat.example.com',
      },
      expected: {
        subject: 'https://chat.example.com',
        usesDefault: false,
        replaceStoredSubject: true,
      },
    },
    {
      name: 'replaces a stored localhost subject with VAPID_SUBJECT',
      input: {
        envSubject: 'mailto:admin@example.com',
        storedSubject: DEFAULT_VAPID_SUBJECT,
      },
      expected: {
        subject: 'mailto:admin@example.com',
        usesDefault: false,
        replaceStoredSubject: true,
      },
    },
    {
      name: 'keeps the path of an https public address',
      input: { publicAppUrl: 'https://example.com/chat/' },
      expected: {
        subject: 'https://example.com/chat',
        usesDefault: false,
        replaceStoredSubject: true,
      },
    },
    {
      name: 'falls back to the default when the public address is http',
      input: { publicAppUrl: 'http://chat.example.com' },
      expected: {
        subject: DEFAULT_VAPID_SUBJECT,
        usesDefault: true,
        replaceStoredSubject: false,
      },
    },
    {
      name: 'rejects localhost as the public address',
      input: { publicAppUrl: 'https://localhost:3000' },
      expected: {
        subject: DEFAULT_VAPID_SUBJECT,
        usesDefault: true,
        replaceStoredSubject: false,
      },
    },
    {
      name: 'rejects a *.localhost public address',
      input: { publicAppUrl: 'https://chat.localhost' },
      expected: {
        subject: DEFAULT_VAPID_SUBJECT,
        usesDefault: true,
        replaceStoredSubject: false,
      },
    },
    {
      name: 'rejects a loopback IP public address',
      input: { publicAppUrl: 'https://127.0.0.1:3000' },
      expected: {
        subject: DEFAULT_VAPID_SUBJECT,
        usesDefault: true,
        replaceStoredSubject: false,
      },
    },
    {
      name: 'rejects a malformed public address',
      input: { publicAppUrl: 'not a url' },
      expected: {
        subject: DEFAULT_VAPID_SUBJECT,
        usesDefault: true,
        replaceStoredSubject: false,
      },
    },
    {
      name: 'rejects a public address with credentials or query',
      input: { publicAppUrl: 'https://user:pass@chat.example.com/?x=1' },
      expected: {
        subject: DEFAULT_VAPID_SUBJECT,
        usesDefault: true,
        replaceStoredSubject: false,
      },
    },
    {
      name: 'falls back to the default when nothing is known',
      input: {},
      expected: {
        subject: DEFAULT_VAPID_SUBJECT,
        usesDefault: true,
        replaceStoredSubject: false,
      },
    },
  ];

  it.each(cases)('$name', ({ input, expected }) => {
    expect(resolveVapidSubject(input)).toEqual(expected);
  });
});
