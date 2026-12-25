/**
 * Commands for whoever runs the server, to get back in when sign-in is broken.
 * They work on the database (and Redis) directly, so the backend need not be
 * able to sign anyone in.
 *
 *   semaphore-admin <command>        (in the production image)
 *   node dist/src/scripts/semaphore-admin.js <command>
 *
 * `--help` lists the commands. A password is never taken as an argument.
 */
import { randomBytes } from 'crypto';
import { Logger } from '@nestjs/common';
import type { FactoryProvider } from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import {
  InstanceRole,
  OidcSettings,
  Prisma,
  PrismaClient,
} from '@prisma/client';
import { PrismaPg } from '@prisma/adapter-pg';
import { createAdapter } from '@socket.io/redis-adapter';
import { ServerEvents } from '@semaphore-chat/shared';
import Redis from 'ioredis';
import type { RoomServiceClient } from 'livekit-server-sdk';
import { createClient } from 'redis';
import { Server } from 'socket.io';
import {
  AuthAttemptLimiter,
  loginFailureGroup,
} from '@/auth/auth-attempt-limiter.service';
import { TokenBlacklistService } from '@/auth/token-blacklist.service';
import { lockOidcSettings } from '@/auth/session-lock.util';
import {
  hashPassword,
  removeProviderLinks,
  replacePassword,
} from '@/common/utils/password.utils';
import { RoomName } from '@/common/utils/room-name.util';
import { LivekitAccessService } from '@/livekit/livekit-access.service';
import { LivekitService } from '@/livekit/livekit.service';
import { RoomServiceProvider } from '@/livekit/providers/room-service.provider';
import { withTimeout } from '@/livekit/livekit-request-timeout.util';
import { publicBaseUrl } from '@/oidc/public-url.util';
import {
  linkedOwnersWhere,
  PROVE_PROVIDER_FIRST,
  providerSetupHash,
} from '@/oidc/provider-proof';
import { SecretBox } from '@/oidc/secret-box';

export const HELP = `Usage: semaphore-admin <command>

Run these on the server when signing in is broken. Settings take effect at
once; the server does not need a restart.

  status                       Show how people can sign in now.
  enable-password-login        Let people sign in with a password again.
  disable-password-login       Turn password sign-in off. Needs the provider
                               on and an owner linked to it.
  enable-oidc-login            Turn sign-in with your provider on again.
  disable-oidc-login           Turn sign-in with your provider off.
  reset-password <username>    Give an account a new random password, print it
                               once and sign the account out everywhere.
  unlink <username>            Remove an account's link to the provider and
                               sign the account out everywhere.
  move-issuer <old> <new>      Your provider has a new issuer address: keep
                               the accounts linked to it. Write both exactly
                               as the provider does, including any final "/".
  --help                       Show this text.

Exit status: 0 done, or nothing needed changing; 1 it could not be done;
2 the command was not understood.`;

/** The number of arguments each command takes. */
const COMMANDS = {
  status: 0,
  'enable-password-login': 0,
  'disable-password-login': 0,
  'enable-oidc-login': 0,
  'disable-oidc-login': 0,
  'reset-password': 1,
  unlink: 1,
  'move-issuer': 2,
} as const;

export type CommandName = keyof typeof COMMANDS;

export interface Command {
  name: CommandName;
  args: string[];
}

/** A mistake to tell the person about, in one line and without a stack. */
export class CommandError extends Error {
  constructor(
    message: string,
    readonly exitCode: 1 | 2 = 1,
  ) {
    super(message);
  }
}

/** The command asked for, or null for the help text. */
export function parseCommand(argv: string[]): Command | null {
  if (
    argv.some((arg) => arg === '--help' || arg === '-h') ||
    argv[0] === 'help'
  )
    return null;
  const [name, ...args] = argv;
  if (!name) throw new CommandError(HELP, 2);
  if (!Object.hasOwn(COMMANDS, name)) {
    throw new CommandError(
      `Unknown command: ${name}\nRun semaphore-admin --help for the list.`,
      2,
    );
  }
  const expected = COMMANDS[name as CommandName];
  if (args.length !== expected) {
    // The arguments are not repeated: one may be a password
    throw new CommandError(
      name === 'reset-password'
        ? 'Usage: semaphore-admin reset-password <username>\nIt makes the password itself: none can be given.'
        : name === 'unlink'
          ? 'Usage: semaphore-admin unlink <username>'
          : name === 'move-issuer'
            ? 'Usage: semaphore-admin move-issuer <old> <new>'
            : `${name} takes no arguments.`,
      2,
    );
  }
  return { name: name as CommandName, args };
}

/** What ending an account's sessions needs from Redis and LiveKit. */
export interface Sessions {
  /** Throws if sessions can't be ended now. */
  connect(): Promise<void>;
  /** End what is still open for an account whose sessions were deleted. */
  end(
    userId: string,
    username: string,
    reason: 'PASSWORD_CHANGED' | 'SESSION_REVOKED',
  ): Promise<void>;
}

export interface Context {
  db: PrismaClient;
  sessions: Sessions;
  env: Record<string, string | undefined>;
  log: (line: string) => void;
}

const DEFAULT_OIDC: Pick<
  OidcSettings,
  | 'enabled'
  | 'issuerUrl'
  | 'issuer'
  | 'clientId'
  | 'clientSecretEnc'
  | 'scopes'
  | 'publicUrl'
  | 'revision'
> = {
  enabled: false,
  issuerUrl: '',
  issuer: null,
  clientId: '',
  clientSecretEnc: null,
  scopes: 'openid email profile',
  publicUrl: null,
  revision: 0,
};

async function readSettings(db: PrismaClient) {
  const oidc =
    (await db.oidcSettings.findUnique({ where: { id: 1 } })) ?? DEFAULT_OIDC;
  const instance = await db.instanceSettings.findFirst();
  return { oidc, passwordSignIn: instance?.passwordSignIn ?? true };
}

/** Why nobody could sign in through the provider even with it on. */
function providerProblem(
  oidc: typeof DEFAULT_OIDC,
  env: Context['env'],
): string | null {
  if (!oidc.issuerUrl || !oidc.clientId || !oidc.clientSecretEnc) {
    return 'the provider is not fully set up (issuer, client id and client secret).';
  }
  if (!oidc.issuer) {
    return 'the provider has not been checked since its address changed: save it in the web app.';
  }
  if (new SecretBox(env.JWT_SECRET ?? '').open(oidc.clientSecretEnc) === null) {
    return 'the stored client secret cannot be read with this JWT_SECRET: enter it again in the web app.';
  }
  if (!publicBaseUrl(env.PUBLIC_APP_URL, oidc.publicUrl)) {
    return "the server's public address is not set (PUBLIC_APP_URL).";
  }
  return null;
}

/** Owners who can sign in through the provider. */
function linkedOwners(
  db: Prisma.TransactionClient,
  issuer: string,
): Promise<number> {
  return db.user.count({ where: linkedOwnersWhere(issuer) });
}

/**
 * Save a change to how people sign in, unless the settings moved since they
 * were read. The new revision also stops sign-ins that are half way.
 */
async function saveSettings(
  db: PrismaClient,
  revision: number,
  change: { enabled?: boolean; passwordSignIn?: boolean },
  /** Checked once the settings row is locked. */
  guard?: (tx: Prisma.TransactionClient) => Promise<void>,
): Promise<void> {
  await db.oidcSettings.upsert({
    where: { id: 1 },
    create: { id: 1 },
    update: {},
  });
  await db.$transaction(async (tx) => {
    const { count } = await tx.oidcSettings.updateMany({
      where: { id: 1, revision },
      data: {
        revision: revision + 1,
        ...(change.enabled !== undefined && { enabled: change.enabled }),
      },
    });
    if (count === 0) {
      throw new CommandError(
        'The settings changed while this ran. Nothing was changed; run it again.',
      );
    }
    await guard?.(tx);
    if (change.passwordSignIn !== undefined) {
      await tx.instanceSettings.updateMany({
        data: { passwordSignIn: change.passwordSignIn },
      });
    }
  });
}

async function status({ db, env, log }: Context): Promise<void> {
  const { oidc, passwordSignIn } = await readSettings(db);
  log(`Password sign-in:      ${passwordSignIn ? 'on' : 'off'}`);
  log(`Provider sign-in:      ${oidc.enabled ? 'on' : 'off'}`);
  log(`Issuer:                ${oidc.issuer || oidc.issuerUrl || 'not set'}`);
  const problem = oidc.issuerUrl ? providerProblem(oidc, env) : null;
  if (problem) log(`Provider problem:      ${problem}`);
  if (oidc.issuer) {
    log(`Owners linked to it:   ${await linkedOwners(db, oidc.issuer)}`);
  }
  log(
    `Accounts with no password: ${await db.user.count({ where: { hashedPassword: null } })}`,
  );
}

async function setPasswordLogin(
  { db, env, log }: Context,
  on: boolean,
): Promise<void> {
  const { oidc, passwordSignIn } = await readSettings(db);
  if (passwordSignIn === on) {
    log(`Password sign-in is already ${on ? 'on' : 'off'}. Nothing to change.`);
    return;
  }
  const requireLinkedOwner = async (tx: Prisma.TransactionClient) => {
    if ((await linkedOwners(tx, oidc.issuer!)) === 0) {
      throw new CommandError(
        'Password sign-in stays on: no owner is linked to the provider yet.',
      );
    }
    const setupHash = providerSetupHash(
      oidc,
      publicBaseUrl(env.PUBLIC_APP_URL, oidc.publicUrl),
    );
    const proven = await tx.user.count({
      where: {
        ...linkedOwnersWhere(oidc.issuer!),
        identities: {
          some: { issuer: oidc.issuer!, provenWith: setupHash },
        },
      },
    });
    if (proven === 0) {
      throw new CommandError(
        `Password sign-in stays on. ${PROVE_PROVIDER_FIRST}`,
      );
    }
  };
  if (!on) {
    const problem = !oidc.enabled
      ? 'provider sign-in is off.'
      : providerProblem(oidc, env);
    if (problem) {
      throw new CommandError(
        `Password sign-in stays on, or nobody could sign in: ${problem}`,
      );
    }
    await requireLinkedOwner(db);
  }
  await saveSettings(
    db,
    oidc.revision,
    { passwordSignIn: on },
    // Again under the lock: an unlink may have come in between
    on ? undefined : requireLinkedOwner,
  );
  log(`Password sign-in is now ${on ? 'on' : 'off'}.`);
}

async function setOidcLogin(
  { db, env, log }: Context,
  on: boolean,
): Promise<void> {
  const { oidc, passwordSignIn } = await readSettings(db);
  if (oidc.enabled === on) {
    log(`Provider sign-in is already ${on ? 'on' : 'off'}. Nothing to change.`);
    return;
  }
  if (on) {
    const problem = providerProblem(oidc, env);
    if (problem) {
      throw new CommandError(`Provider sign-in stays off: ${problem}`);
    }
  } else if (!passwordSignIn) {
    throw new CommandError(
      'Password sign-in is off, so nobody could sign in. Run semaphore-admin enable-password-login first.',
    );
  }
  await saveSettings(db, oidc.revision, { enabled: on });
  log(`Provider sign-in is now ${on ? 'on' : 'off'}.`);
}

/** 24 characters, 144 random bits. */
export const generatePassword = () => randomBytes(18).toString('base64url');

/** The account a command names, with Redis ready to end its sessions. */
async function accountToSignOut({ db, sessions }: Context, username: string) {
  // As sign-in looks it up
  const user = await db.user.findUnique({
    where: { username: username.toLocaleLowerCase() },
    select: { id: true, username: true, banned: true },
  });
  if (!user) throw new CommandError(`There is no user named ${username}.`);

  // Before anything changes: a change that leaves the old sessions open would
  // not be enough
  try {
    await sessions.connect();
  } catch (error) {
    throw new CommandError(
      `Cannot reach Redis, so open sessions could not be ended. Nothing was changed. (${reason(error)})`,
    );
  }
  return user;
}

async function resetPassword(
  context: Context,
  username: string,
): Promise<void> {
  const { db, sessions, log } = context;
  const user = await accountToSignOut(context, username);
  const password = generatePassword();
  const hashed = await hashPassword(password);
  await db.$transaction((tx) => replacePassword(tx, user.id, hashed));
  // Printed as soon as it works, so a failure below can't lose it
  log(`New password for ${user.username} (shown only now):`);
  log(password);

  try {
    await sessions.end(user.id, user.username, 'PASSWORD_CHANGED');
  } catch (error) {
    throw new CommandError(
      `The password was changed, but not every open session could be ended: ${reason(error)}\nRun the command again once that works.`,
    );
  }
  log('The account was signed out everywhere.');
  if ((await db.userIdentity.count({ where: { userId: user.id } })) > 0) {
    log(
      `Note: this account can still sign in through the provider. If that link is not the person's, run semaphore-admin unlink ${user.username}.`,
    );
  }
  if (user.banned) {
    log('Note: this account is banned and still cannot sign in.');
  }
  if (!(await readSettings(db)).passwordSignIn) {
    log(
      'Note: password sign-in is off. Run semaphore-admin enable-password-login to use this password.',
    );
  }
}

async function unlink(context: Context, username: string): Promise<void> {
  const { db, sessions, log } = context;
  const user = await accountToSignOut(context, username);
  const links = await db.userIdentity.count({ where: { userId: user.id } });
  await db.$transaction((tx) => removeProviderLinks(tx, user.id));
  log(
    links > 0
      ? `${user.username} is no longer linked to the provider.`
      : `${user.username} had no link to the provider.`,
  );

  try {
    await sessions.end(user.id, user.username, 'SESSION_REVOKED');
  } catch (error) {
    throw new CommandError(
      `The link was removed, but not every open session could be ended: ${reason(error)}\nRun the command again once that works.`,
    );
  }
  log('The account was signed out everywhere.');
  if (!(await readSettings(db)).passwordSignIn) {
    log(
      'Note: password sign-in is off, so this account can not sign in with a password. Run semaphore-admin enable-password-login if it needs to.',
    );
  }
}

async function moveIssuer(
  { db, log }: Context,
  from: string,
  to: string,
): Promise<void> {
  if (!URL.canParse(to) || !/^https?:$/.test(new URL(to).protocol)) {
    throw new CommandError('The new issuer must be an http(s) address.', 2);
  }
  if (from === to) {
    log('The two addresses are the same. Nothing to change.');
    return;
  }
  const { oidc } = await readSettings(db);
  const links = await db.userIdentity.findMany({
    where: { issuer: { in: [from, to] } },
    select: { issuer: true, userId: true, subject: true },
  });
  const moving = links.filter((link) => link.issuer === from);
  const settingsMove = oidc.issuer === from || oidc.issuerUrl === from;

  if (moving.length === 0 && !settingsMove) {
    if (oidc.issuer === to) {
      log(
        'No account or setting still uses the old issuer. Nothing to change.',
      );
      return;
    }
    const known = await db.userIdentity.groupBy({ by: ['issuer'] });
    const issuers = new Set(known.map((row) => row.issuer));
    if (oidc.issuer) issuers.add(oidc.issuer);
    throw new CommandError(
      `Nothing uses the issuer ${from}.\nIn use: ${[...issuers].join(', ') || 'none'}`,
    );
  }

  const taken = links.filter((link) => link.issuer === to);
  const clashes = moving.filter((link) =>
    taken.some(
      (other) => other.userId === link.userId || other.subject === link.subject,
    ),
  );
  if (clashes.length > 0) {
    throw new CommandError(
      `${clashes.length} account link(s) already exist at the new issuer for the same person or account. Nothing was changed.`,
    );
  }

  await db.$transaction(async (tx) => {
    await lockOidcSettings(tx);
    await tx.userIdentity.updateMany({
      where: { issuer: from },
      data: { issuer: to },
    });
    if (settingsMove) {
      await tx.oidcSettings.updateMany({
        where: { id: 1 },
        data: { issuer: to, issuerUrl: to, revision: { increment: 1 } },
      });
    }
  });
  log(`Moved ${moving.length} account link(s) to ${to}.`);
  if (settingsMove) log('The provider settings now use the new address.');
}

export async function run(command: Command, context: Context): Promise<void> {
  const [first, second] = command.args;
  switch (command.name) {
    case 'status':
      return status(context);
    case 'enable-password-login':
      return setPasswordLogin(context, true);
    case 'disable-password-login':
      return setPasswordLogin(context, false);
    case 'enable-oidc-login':
      return setOidcLogin(context, true);
    case 'disable-oidc-login':
      return setOidcLogin(context, false);
    case 'reset-password':
      return resetPassword(context, first);
    case 'unlink':
      return unlink(context, first);
    case 'move-issuer':
      return moveIssuer(context, first, second);
  }
}

/** One line of an error, without a stack. */
function reason(error: unknown): string {
  if (!(error instanceof Error)) return String(error);
  const lines = error.message.trim().split('\n');
  return (
    lines[lines.length - 1] || (error as NodeJS.ErrnoException).code || 'error'
  );
}

/**
 * Redis and LiveKit, ending sessions the way the app's password reset does:
 * access tokens revoked, sockets closed on every instance, voice calls left.
 */
function createSessions(env: Context['env']): Sessions & { close(): void } {
  const host = env.REDIS_HOST || 'localhost';
  const port = parseInt(env.REDIS_PORT || '6379', 10);
  const password = env.REDIS_PASSWORD || undefined;
  let redis: Redis | undefined;

  return {
    async connect() {
      redis = new Redis({
        host,
        port,
        password,
        db: parseInt(env.REDIS_DB || '0', 10),
        lazyConnect: true,
        connectTimeout: 5000,
        maxRetriesPerRequest: 0,
        retryStrategy: () => null,
      });
      let failure: Error | undefined;
      redis.on('error', (error) => (failure = error));
      try {
        await redis.connect();
        await redis.ping();
      } catch (error) {
        throw failure ?? error;
      }
    },

    async end(userId, username, reason) {
      const client = redis!;
      await new TokenBlacklistService(client).revokeAllUserTokens(userId);
      if (reason === 'PASSWORD_CHANGED') {
        await new AuthAttemptLimiter(client, new ConfigService()).clearGroup(
          loginFailureGroup(username),
        );
      }

      const pub = createClient({
        socket: {
          host,
          port,
          connectTimeout: 5000,
          reconnectStrategy: false,
        },
        password,
      });
      const sub = pub.duplicate();
      pub.on('error', () => {});
      sub.on('error', () => {});
      await Promise.all([pub.connect(), sub.connect()]);
      // Not listening anywhere: it only publishes to the running instances
      const io = new Server({ adapter: createAdapter(pub, sub) });
      const room = RoomName.user(userId);
      io.to(room).emit(ServerEvents.SESSION_TERMINATED, { reason });
      io.in(room).disconnectSockets(true);
      // close() sends what is queued first
      await pub.close();
      await sub.close();

      const config = new ConfigService();
      const rooms = await (
        RoomServiceProvider as FactoryProvider<RoomServiceClient | null>
      ).useFactory(config);
      if (!rooms) return;
      // Only Redis is used by the cutoff
      await new LivekitAccessService(
        config,
        undefined!,
        client,
        undefined!,
      ).revokeTokensIssuedBefore(userId);
      // LivekitService reads an unreachable server as "in no room"
      await withTimeout(rooms.listRooms(), 'listRooms');
      const livekit = new LivekitService(config, rooms);
      for (const { roomName } of await livekit.listParticipantRooms(userId)) {
        await livekit.removeParticipant(roomName, userId);
      }
    },

    close() {
      redis?.disconnect();
    },
  };
}

async function main(): Promise<void> {
  const command = parseCommand(process.argv.slice(2));
  if (!command) {
    console.log(HELP);
    return;
  }
  const env = process.env;
  if (!env.DATABASE_URL) {
    throw new CommandError(
      'DATABASE_URL is not set. Run this inside the backend container.',
    );
  }
  Logger.overrideLogger(['fatal', 'error', 'warn']);

  const db = new PrismaClient({
    adapter: new PrismaPg({
      connectionString: env.DATABASE_URL,
      connectionTimeoutMillis: 5000,
    }),
  });
  const sessions = createSessions(env);
  try {
    try {
      await db.$queryRaw`SELECT 1`;
    } catch (error) {
      throw new CommandError(`Cannot reach the database. (${reason(error)})`);
    }
    await run(command, {
      db,
      sessions,
      env,
      log: (line) => console.log(line),
    });
  } finally {
    sessions.close();
    await db.$disconnect();
  }
}

if (require.main === module) {
  main().catch((error) => {
    if (error instanceof CommandError) {
      console.error(error.message);
      process.exitCode = error.exitCode;
    } else {
      console.error(`Failed: ${reason(error)}`);
      process.exitCode = 1;
    }
  });
}
