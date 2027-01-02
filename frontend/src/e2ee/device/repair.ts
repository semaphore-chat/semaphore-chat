/**
 * Repair: once per connection, each of my other app devices gets the seals it
 * lacks of keys written while it was on my list, as the rules say. It needs no
 * tap, covers one page, the newest, and stores nothing.
 *
 * It comes after everything else. Its requests run beside the engine's loop,
 * which never waits for one; what an answer brought is worked on in a turn that
 * has nothing else to do.
 */
import type { EeKeyDto } from '../../api-client/types.gen';
import { logger } from '../../utils/logger';
import type { DeviceApi, Reply } from './api';
import { refusal } from './chatTasks';

/** The longest pause a 429 can ask for. */
const MAX_WAIT_MS = 3_600_000;

/** What the engine lends repair. */
export interface RepairHost {
  readonly api: DeviceApi;
  /** The most keys of one page, and of one read. */
  readonly page: number;
  readonly perRead: number;
  readonly pauses: readonly number[];
  /**
   * Which connection of which session this is, once my list has been read on it; null before that,
   * and while other work on older keys is left.
   */
  connection(): string | null;
  /** The other app devices that may be given keys now. */
  targets(): string[];
  /** The head of my list, or null while it is not here. */
  head(): string | null;
  /** `key` sealed to `target`, or null if this device can't open it or must not. */
  seal(key: EeKeyDto, target: string): Promise<string | null>;
  /** An answer is here. */
  wake(): void;
  /** Read my lists anew. */
  reread(): void;
}

interface Job {
  readonly target: string;
  /** The head of my list when the page was asked for. */
  readonly head: string;
  readonly seals: { keyRef: string; sealed: string }[];
  /** What the last answer brought to do; null while a request is under way. */
  next: (() => void | Promise<void>) | null;
}

export class Repair {
  private job: Job | null = null;
  private connection: string | null = null;
  /** The devices that are through on this connection. */
  private readonly done = new Set<string>();
  /** How often each one failed on this connection. */
  private readonly failures = new Map<string, number>();
  /** The pause after a failure. */
  private due = 0;
  /** Until when the server asked to be left alone. A new connection does not shorten it. */
  private wait = 0;
  private readonly host: RepairHost;

  constructor(host: RepairHost) {
    this.host = host;
  }

  /** The work under way is let go of; its device gets its turn later. */
  drop(): void {
    this.job = null;
  }

  clear(): void {
    this.drop();
    this.connection = null;
    this.done.clear();
    this.failures.clear();
    this.due = 0;
  }

  /** When a pause ends. */
  resumes(): number {
    return Math.max(this.due, this.wait);
  }

  /** One step, for a turn with nothing else to do. False if there was none to take. */
  async step(now: number): Promise<boolean> {
    const connection = this.host.connection();
    if (connection === null) {
      this.drop();
      return false;
    }
    if (connection !== this.connection) {
      this.clear();
      this.connection = connection;
    }
    if (this.job && !this.stillGood(this.job)) this.drop();
    if (this.job === null) {
      if (now < this.resumes()) return false;
      const left = this.host.targets().filter((device) => !this.done.has(device));
      // One that failed comes after those that have not
      const target = left.find((device) => !this.failures.has(device)) ?? left[0];
      const head = this.host.head();
      if (target === undefined || head === null) return false;
      this.job = { target, head, seals: [], next: null };
      this.list(this.job);
      return true;
    }
    const { next } = this.job;
    if (next === null) return false;
    const job = this.job;
    job.next = null;
    try {
      await next();
    } catch (error) {
      // Not tried again: it would throw the same way
      this.finish(job.target);
      throw error;
    }
    return true;
  }

  /** The device may still be given keys, on the list the page was asked for on. */
  private stillGood(job: Job): boolean {
    return this.host.head() === job.head && this.host.targets().includes(job.target);
  }

  /** Every request of repair goes out here. */
  private ask<T>(job: Job, request: () => Promise<Reply<T>>, then: (value: T) => void | Promise<void>): void {
    // None for work that was let go of, also while it was sealing
    if (this.job !== job) return;
    // News that came meanwhile is read first; the device gets its turn again after
    if (this.host.connection() !== this.connection || !this.stillGood(job)) {
      this.drop();
      return;
    }
    void request().then((reply) => {
      job.next = () => (reply.ok ? then(reply.value) : this.failed(job.target, reply));
      this.host.wake();
    });
  }

  private list(job: Job): void {
    const { api, page } = this.host;
    this.ask(job, () => api.missingKeys(job.target, undefined, page), (keys) => {
      const refs = keys.slice(0, page).map((key) => key.ref);
      if (refs.length === 0) this.finish(job.target);
      else this.read(job, refs);
    });
  }

  private read(job: Job, refs: readonly string[]): void {
    const { api, perRead } = this.host;
    const asked = refs.slice(0, perRead);
    this.ask(job, () => api.keys(asked), async (keys) => {
      for (const key of keys) {
        if (!asked.includes(key.ref)) continue;
        const sealed = await this.host.seal(key, job.target);
        // A tap waits for no more keys than this one
        if (this.job !== job) return;
        if (sealed !== null) job.seals.push({ keyRef: key.ref, sealed });
      }
      if (refs.length > asked.length) this.read(job, refs.slice(asked.length));
      else this.post(job);
    });
  }

  private post(job: Job): void {
    if (job.seals.length === 0) {
      this.finish(job.target);
      return;
    }
    this.ask(job, () => this.host.api.postSeals(job.target, job.seals), () => this.finish(job.target));
  }

  private finish(target: string): void {
    this.done.add(target);
    this.job = null;
  }

  private failed(target: string, reply: Reply<unknown> & { ok: false }): void {
    this.job = null;
    if (refusal(reply) !== 'retry') {
      logger.warn('[e2ee] a repair was refused', reply.code ?? reply.status);
      this.done.add(target);
      // The list may have moved
      this.host.reread();
      return;
    }
    if (reply.status === 429) this.wait = Date.now() + Math.min(reply.retryAfterMs ?? 0, MAX_WAIT_MS);
    const failures = (this.failures.get(target) ?? 0) + 1;
    this.failures.set(target, failures);
    if (failures > this.host.pauses.length) this.done.add(target);
    else this.due = Date.now() + this.host.pauses[failures - 1];
  }
}
