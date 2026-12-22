import { Prisma } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';

type TxWork = (tx: Prisma.TransactionClient) => Promise<unknown>;

/** Forced interleavings with row locks, against real Postgres. */
export function lockHarness(database: () => DatabaseService) {
  /**
   * Hold a lock in a transaction of the test's own. `release(finish)` runs
   * `finish` inside that transaction, commits it, and resolves once done.
   */
  function hold(lock: TxWork) {
    let open!: (
      finish?: (tx: Prisma.TransactionClient) => Promise<unknown>,
    ) => void;
    const gate = new Promise<
      ((tx: Prisma.TransactionClient) => Promise<unknown>) | undefined
    >((resolve) => (open = resolve));
    let locked!: () => void;
    const ready = new Promise<void>((resolve) => (locked = resolve));
    const done = database().$transaction(
      async (tx) => {
        await lock(tx);
        locked();
        const finish = await gate;
        await finish?.(tx);
      },
      { timeout: 60_000, maxWait: 10_000 },
    );
    return {
      locked: Promise.race([ready, done]),
      release: (
        finish?: (tx: Prisma.TransactionClient) => Promise<unknown>,
      ) => {
        open(finish);
        return done;
      },
    };
  }

  /** Bounded poll: wait until at least `n` backends wait for a lock. */
  async function waitBlocked(n: number) {
    const deadline = Date.now() + 15_000;
    for (;;) {
      const [{ count }] = await database().$queryRaw<{ count: number }[]>`
        SELECT count(*)::int AS count FROM pg_stat_activity
        WHERE datname = current_database() AND wait_event_type = 'Lock'
          AND pid <> pg_backend_pid()`;
      if (count >= n) return;
      if (Date.now() > deadline) {
        throw new Error(`fewer than ${n} backends blocked on a lock`);
      }
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
  }

  return { hold, waitBlocked };
}
