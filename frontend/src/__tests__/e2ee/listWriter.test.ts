// @vitest-environment node
/**
 * The list writers against the shared list vectors: the same devices and steps
 * give the same bytes, and the shared reader takes them.
 */
import { describe, expect, it } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import type { VectorsFile } from '../../../../shared/fixtures/e2ee/vectorBuilder';
import vectorsRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors.json?raw';
import * as crypto from '../../e2ee/crypto';

const vectors = JSON.parse(vectorsRaw) as VectorsFile;

const bytes = (hex: string) => e2ee.hexToBytes(hex)!;

/** The recipes these writers cover: no new seal key, no extension. */
const written = vectors.lists.filter(
  (one) =>
    one.in !== undefined &&
    one.bytes !== undefined &&
    one.in.steps.every((step) => step.op !== 'new_seal' && !step.extension),
);

describe('list writers', () => {
  it('has vectors to hold them to', () => {
    expect(written.length).toBeGreaterThanOrEqual(3);
    expect(written.some((one) => one.in!.steps.some((step) => step.op === 'remove'))).toBe(true);
  });

  it.each(written.map((one) => [one.name, one] as const))('%s', async (_name, one) => {
    const recipe = one.in!;
    const user = bytes(recipe.user) as e2ee.UserId;
    const devices = await Promise.all(
      recipe.devices.map((device) => crypto.signingKeyFromSeed(bytes(device.seed))),
    );
    const active = new Map<number, { seal: e2ee.SealKey; role: 1 | 2 }>();
    let list: e2ee.DeviceList | null = null;
    let all = new Uint8Array(0);
    for (const step of recipe.steps) {
      let entry: Uint8Array;
      if (step.op === 'first') {
        const seal = bytes(step.seal!) as e2ee.SealKey;
        entry = await crypto.writeFirstEntry(devices[step.device!], user, recipe.generation, seal);
        active.set(step.device!, { seal, role: 1 });
      } else {
        const subject = devices[step.subject!];
        const current =
          step.op === 'add'
            ? { seal: bytes(step.seal!) as e2ee.SealKey, role: step.role as 1 | 2 }
            : active.get(step.subject!)!;
        const base = {
          user,
          generation: recipe.generation,
          number: list!.head.number + 1,
          previous: list!.head.hash,
          subject: { sign: subject.public, ...current },
        };
        entry = await crypto.writeEntry(
          devices[step.signer!],
          step.op === 'add'
            ? {
                ...base,
                kind: 'add',
                consent: await crypto.signConsent(
                  subject,
                  user,
                  list!.identity,
                  current.role,
                  current.seal,
                ),
              }
            : { ...base, kind: 'remove' },
        );
        if (step.op === 'add') active.set(step.subject!, current);
        else active.delete(step.subject!);
      }
      all = new Uint8Array(e2ee.concat(all, entry));
      const read = await e2ee.readList(user, all);
      if ('outcome' in read) throw new Error(read.reason);
      list = read;
    }
    expect(e2ee.bytesToHex(all)).toBe(one.bytes);
  });
});
