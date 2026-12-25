import * as bcrypt from 'bcrypt';
import { PrismaClient } from '@prisma/client';
import { SecretBox } from '@/oidc/secret-box';
import {
  Command,
  CommandError,
  Context,
  HELP,
  parseCommand,
  run,
} from './semaphore-admin';

const SECRET = 'jwt-secret';
const ISSUER = 'https://id.example.com';

const configured = {
  enabled: true,
  issuerUrl: ISSUER,
  issuer: ISSUER,
  clientId: 'chat',
  clientSecretEnc: new SecretBox(SECRET).seal('s3cret'),
  publicUrl: 'https://chat.example.com',
  revision: 4,
};

interface Options {
  oidc?: object | null;
  passwordSignIn?: boolean;
  user?: object | null;
  linkedOwners?: number;
  links?: { issuer: string; userId: string; subject: string }[];
  /** Links of the named account. */
  linked?: number;
}

function setup({
  oidc = configured,
  passwordSignIn = true,
  user = { id: 'u1', username: 'alice', banned: false },
  linkedOwners = 1,
  links = [],
  linked = 0,
}: Options = {}) {
  const db = {
    oidcSettings: {
      findUnique: jest.fn().mockResolvedValue(oidc),
      upsert: jest.fn(),
      updateMany: jest.fn().mockResolvedValue({ count: 1 }),
    },
    instanceSettings: {
      findFirst: jest.fn().mockResolvedValue({ passwordSignIn }),
      updateMany: jest.fn(),
    },
    user: {
      findUnique: jest.fn().mockResolvedValue(user),
      count: jest.fn().mockResolvedValue(linkedOwners),
      update: jest.fn().mockResolvedValue({}),
    },
    userIdentity: {
      findMany: jest.fn().mockResolvedValue(links),
      groupBy: jest.fn().mockResolvedValue([{ issuer: ISSUER }]),
      updateMany: jest.fn(),
      count: jest.fn().mockResolvedValue(linked),
      deleteMany: jest.fn(),
    },
    refreshToken: { deleteMany: jest.fn() },
    pushSubscription: { deleteMany: jest.fn() },
    $queryRaw: jest.fn(),
    $transaction: jest.fn(),
  };
  db.$transaction.mockImplementation((work: (tx: unknown) => unknown) =>
    work(db),
  );
  const lines: string[] = [];
  const sessions = { connect: jest.fn(), end: jest.fn() };
  const context: Context = {
    db: db as unknown as PrismaClient,
    sessions,
    env: { JWT_SECRET: SECRET },
    log: (line) => lines.push(line),
  };
  const call = (...argv: string[]) => run(parseCommand(argv)!, context);
  return { db, sessions, context, call, output: () => lines.join('\n') };
}

const usageError = (argv: string[]): CommandError => {
  try {
    parseCommand(argv);
  } catch (error) {
    return error as CommandError;
  }
  throw new Error('parsed');
};

describe('semaphore-admin', () => {
  describe('arguments', () => {
    it.each([['--help'], ['-h'], ['help'], ['reset-password', '--help']])(
      'shows the help for %s',
      (...argv) => expect(parseCommand(argv)).toBeNull(),
    );

    it('reads a command and its arguments', () => {
      expect(parseCommand(['reset-password', 'Alice'])).toEqual<Command>({
        name: 'reset-password',
        args: ['Alice'],
      });
    });

    it.each([[[]], [['nonsense']], [['toString']], [['status', 'x']]])(
      'refuses %j with exit status 2',
      (argv) => expect(usageError(argv).exitCode).toBe(2),
    );

    it('never takes a password, nor repeats it', () => {
      const error = usageError(['reset-password', 'alice', 'hunter2hunter2']);
      expect(error.exitCode).toBe(2);
      expect(error.message).not.toContain('hunter2');
    });

    it('describes every command', () => {
      expect(HELP).toContain('move-issuer <old> <new>');
      expect(HELP).toContain('reset-password <username>');
    });
  });

  describe('reset-password', () => {
    it('stores the bcrypt hash of the password it prints, and signs out', async () => {
      const { db, sessions, call, output } = setup();

      await call('reset-password', 'Alice');

      expect(db.user.findUnique).toHaveBeenCalledWith(
        expect.objectContaining({ where: { username: 'alice' } }),
      );
      const password = output().split('\n')[1];
      expect(password).toMatch(/^[A-Za-z0-9_-]{24}$/);
      const { hashedPassword } = db.user.update.mock.calls[0][0].data;
      expect(await bcrypt.compare(password, hashedPassword)).toBe(true);
      expect(bcrypt.getRounds(hashedPassword)).toBe(10);
      expect(db.refreshToken.deleteMany).toHaveBeenCalledWith({
        where: { userId: 'u1' },
      });
      expect(db.pushSubscription.deleteMany).toHaveBeenCalledWith({
        where: { userId: 'u1' },
      });
      expect(sessions.end).toHaveBeenCalledWith(
        'u1',
        'alice',
        'PASSWORD_CHANGED',
      );
      expect(db.userIdentity.deleteMany).not.toHaveBeenCalled();
      expect(output()).not.toContain('unlink');
      expect(output()).toContain('signed out everywhere');
    });

    it('says when there is no such user', async () => {
      const { db, call } = setup({ user: null });
      await expect(call('reset-password', 'bob')).rejects.toThrow(
        'There is no user named bob.',
      );
      expect(db.user.update).not.toHaveBeenCalled();
    });

    it('changes nothing when Redis cannot be reached', async () => {
      const { db, sessions, call, output } = setup();
      sessions.connect.mockRejectedValue(new Error('ECONNREFUSED'));

      await expect(call('reset-password', 'alice')).rejects.toThrow(
        'Nothing was changed',
      );
      expect(db.user.update).not.toHaveBeenCalled();
      expect(output()).toBe('');
    });

    it('still shows the password when ending sessions fails', async () => {
      const { sessions, call, output } = setup();
      sessions.end.mockRejectedValue(new Error('gone'));

      await expect(call('reset-password', 'alice')).rejects.toThrow(
        'The password was changed',
      );
      expect(output()).toContain('New password for alice');
    });

    it('warns when the password cannot be used yet', async () => {
      const { call, output } = setup({
        passwordSignIn: false,
        user: { id: 'u1', username: 'alice', banned: true },
      });
      await call('reset-password', 'alice');
      expect(output()).toContain('enable-password-login');
      expect(output()).toContain('banned');
    });
  });

  it('reset-password says when a link remains', async () => {
    const { call, output } = setup({ linked: 1 });
    await call('reset-password', 'alice');
    expect(output()).toContain('semaphore-admin unlink alice');
  });

  describe('unlink', () => {
    it('removes the link and signs the account out', async () => {
      const { db, sessions, call, output } = setup({ linked: 1 });

      await call('unlink', 'Alice');

      for (const table of [
        db.userIdentity,
        db.refreshToken,
        db.pushSubscription,
      ]) {
        expect(table.deleteMany).toHaveBeenCalledWith({
          where: { userId: 'u1' },
        });
      }
      expect(db.user.update).not.toHaveBeenCalled();
      expect(sessions.end).toHaveBeenCalledWith(
        'u1',
        'alice',
        'SESSION_REVOKED',
      );
      expect(output()).toContain('no longer linked');
    });

    it('changes nothing when Redis cannot be reached', async () => {
      const { db, sessions, call } = setup({ linked: 1 });
      sessions.connect.mockRejectedValue(new Error('ECONNREFUSED'));
      await expect(call('unlink', 'alice')).rejects.toThrow(
        'Nothing was changed',
      );
      expect(db.userIdentity.deleteMany).not.toHaveBeenCalled();
    });

    it('wants one username', () => {
      expect(usageError(['unlink']).exitCode).toBe(2);
      expect(HELP).toContain('unlink <username>');
    });
  });

  describe('switches', () => {
    it('turns password sign-in on over the revision it read', async () => {
      const { db, call } = setup({ passwordSignIn: false });
      await call('enable-password-login');
      expect(db.oidcSettings.updateMany).toHaveBeenCalledWith({
        where: { id: 1, revision: 4 },
        data: { revision: 5 },
      });
      expect(db.instanceSettings.updateMany).toHaveBeenCalledWith({
        data: { passwordSignIn: true },
      });
    });

    it('changes nothing if the settings moved meanwhile', async () => {
      const { db, call } = setup({ passwordSignIn: false });
      db.oidcSettings.updateMany.mockResolvedValue({ count: 0 });
      await expect(call('enable-password-login')).rejects.toThrow(
        'run it again',
      );
      expect(db.instanceSettings.updateMany).not.toHaveBeenCalled();
    });

    it.each([
      ['enable-password-login', true, true],
      ['disable-password-login', false, true],
      ['enable-oidc-login', true, true],
      ['disable-oidc-login', true, false],
    ])('%s: nothing to change', async (name, passwordSignIn, enabled) => {
      const { db, call, output } = setup({
        passwordSignIn,
        oidc: { ...configured, enabled },
      });
      await call(name);
      expect(output()).toContain('Nothing to change');
      expect(db.$transaction).not.toHaveBeenCalled();
    });

    it.each([
      ['the provider is off', { oidc: { ...configured, enabled: false } }],
      ['there is no provider', { oidc: null }],
      ['no owner is linked', { linkedOwners: 0 }],
      [
        'the secret is unreadable',
        {
          oidc: {
            ...configured,
            clientSecretEnc: new SecretBox('other').seal('x'),
          },
        },
      ],
    ])('keeps passwords on while %s', async (_, options) => {
      const { db, call } = setup(options);
      await expect(call('disable-password-login')).rejects.toThrow(
        CommandError,
      );
      expect(db.$transaction).not.toHaveBeenCalled();
    });

    it('turns passwords off with a working provider and a linked owner', async () => {
      const { db, call } = setup();
      await call('disable-password-login');
      expect(db.instanceSettings.updateMany).toHaveBeenCalledWith({
        data: { passwordSignIn: false },
      });
    });

    it('keeps the provider on while passwords are off', async () => {
      const { db, call } = setup({ passwordSignIn: false });
      await expect(call('disable-oidc-login')).rejects.toThrow(
        'enable-password-login',
      );
      expect(db.$transaction).not.toHaveBeenCalled();
    });

    it('does not turn on a provider that is not set up', async () => {
      const { call } = setup({ oidc: null });
      await expect(call('enable-oidc-login')).rejects.toThrow(
        'not fully set up',
      );
    });

    it.each([
      ['enable-oidc-login', false],
      ['disable-oidc-login', true],
    ])('%s', async (name, enabled) => {
      const { db, call } = setup({ oidc: { ...configured, enabled } });
      await call(name);
      expect(db.oidcSettings.updateMany).toHaveBeenCalledWith({
        where: { id: 1, revision: 4 },
        data: { revision: 5, enabled: !enabled },
      });
    });
  });

  describe('a link removed while disabling passwords', () => {
    it('keeps password sign-in on until an owner signed in with the settings', async () => {
      const { db, call } = setup();
      db.user.count.mockResolvedValueOnce(1).mockResolvedValue(0);
      await expect(call('disable-password-login')).rejects.toThrow(
        'Sign in once with your provider first, then turn passwords off.',
      );
      expect(db.instanceSettings.updateMany).not.toHaveBeenCalled();
    });

    it('keeps password sign-in on', async () => {
      const { db, call } = setup();
      // Linked and signed in when first looked, gone once the settings row is held
      db.user.count
        .mockResolvedValueOnce(1)
        .mockResolvedValueOnce(1)
        .mockResolvedValue(0);
      await expect(call('disable-password-login')).rejects.toThrow(
        'no owner is linked',
      );
      expect(db.instanceSettings.updateMany).not.toHaveBeenCalled();
    });
  });

  describe('move-issuer', () => {
    const NEW = 'https://login.example.com';
    const link = { issuer: ISSUER, userId: 'u1', subject: 's1' };

    it('moves the links and the settings', async () => {
      const { db, call, output } = setup({ links: [link] });
      await call('move-issuer', ISSUER, NEW);
      expect(db.userIdentity.updateMany).toHaveBeenCalledWith({
        where: { issuer: ISSUER },
        data: { issuer: NEW },
      });
      expect(db.oidcSettings.updateMany).toHaveBeenCalledWith({
        where: { id: 1 },
        data: { issuer: NEW, issuerUrl: NEW, revision: { increment: 1 } },
      });
      expect(output()).toContain('Moved 1 account link(s)');
    });

    it('lists the issuers in use when the old one is unknown', async () => {
      const { call } = setup();
      await expect(
        call('move-issuer', 'https://typo.example.com', NEW),
      ).rejects.toThrow(`In use: ${ISSUER}`);
    });

    it('has nothing to do when already moved', async () => {
      const { db, call, output } = setup();
      await call('move-issuer', 'https://old.example.com', ISSUER);
      expect(output()).toContain('Nothing to change');
      expect(db.$transaction).not.toHaveBeenCalled();
    });

    it('refuses links that would collide', async () => {
      const { db, call } = setup({
        links: [link, { issuer: NEW, userId: 'u1', subject: 'other' }],
      });
      await expect(call('move-issuer', ISSUER, NEW)).rejects.toThrow(
        'Nothing was changed',
      );
      expect(db.$transaction).not.toHaveBeenCalled();
    });

    it('wants a web address', async () => {
      const { call } = setup();
      await expect(call('move-issuer', ISSUER, 'nope')).rejects.toThrow(
        'http(s)',
      );
    });
  });

  it('status shows no secret', async () => {
    const { call, output } = setup();
    await call('status');
    expect(output()).toContain('Password sign-in:      on');
    expect(output()).toContain(ISSUER);
    expect(output()).not.toContain('s3cret');
    expect(output()).not.toContain(configured.clientSecretEnc);
  });
});
