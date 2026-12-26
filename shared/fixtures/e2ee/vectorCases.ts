/**
 * Framework-free checks over every case in vectors.json, shared by the
 * backend's Jest test and the frontend's Vitest test. Each test throws on the
 * first mismatched case, so either runner names the case that failed.
 */
import {
  bytesToHex,
  checkSealKey,
  checkSignKey,
  compareLists,
  concat,
  continueList,
  deviceId,
  equal,
  hash,
  headBytes,
  hexToBytes,
  keyId,
  nextGeneration,
  readHead,
  readList,
  readU16BE,
  userIdFromBytes,
  verifySignature,
  type DeviceList,
  type Hash,
  type ListRefusal,
  type SignatureResult,
  type UserId,
} from '../../src/e2ee';
import {
  buildRecipe,
  sha256Raw,
  type BuiltList,
  type ListOut,
  type VectorsFile,
} from './vectorBuilder';

export interface VectorTest {
  name: string;
  run: () => Promise<void>;
}

function decodeHex(text: string, context = 'hex'): Uint8Array {
  const bytes = hexToBytes(text);
  if (bytes === null) throw new Error(`${context}: bad hex`);
  return bytes;
}

function requireUser(text: string, context: string): UserId {
  const user = userIdFromBytes(decodeHex(text, context));
  if (user === null) throw new Error(`${context}: user is not 16 bytes`);
  return user;
}

function expectEqual<T>(actual: T, expected: T, context: string): void {
  if (actual !== expected) {
    throw new Error(`${context}: expected ${String(expected)}, got ${String(actual)}`);
  }
}

function expectGood(result: DeviceList | ListRefusal, context: string): DeviceList {
  if ('outcome' in result) {
    throw new Error(
      `${context}: refused as ${result.outcome} at step ${result.step}: ${result.reason}`,
    );
  }
  return result;
}

/** The active devices by walking the raw entries, without the reader. */
function activeByHand(data: Uint8Array): string[] {
  const active = new Map<string, { seal: string; role: string }>();
  for (let at = 0; at < data.length; at += readU16BE(data, at)) {
    const kind = data[at + 3];
    const role = data[at + 4] === 2 ? 'recovery' : 'app';
    const sign = bytesToHex(data.subarray(at + 46, at + 78));
    const seal = bytesToHex(data.subarray(at + 78, at + 110));
    if (kind === 3) active.delete(sign);
    else active.set(sign, { seal, role });
  }
  return [...active].map(([sign, { seal, role }]) => `${sign} ${seal} ${role}`).sort();
}

function checkActive(list: DeviceList, data: Uint8Array, name: string): void {
  const found = list.active.map(
    ({ sign, seal, role }) => `${bytesToHex(sign)} ${bytesToHex(seal)} ${role}`,
  );
  expectEqual(found.sort().join('\n'), activeByHand(data).join('\n'), `${name}: active devices`);
}

async function checkGoodList(
  list: DeviceList,
  data: Uint8Array,
  out: ListOut,
  name: string,
): Promise<void> {
  expectEqual(bytesToHex(list.identity), out.identity, `${name}: identity`);
  expectEqual(bytesToHex(headBytes(list.head)), out.head, `${name}: head`);
  if (out.number !== undefined) {
    expectEqual(list.entries.length, out.number, `${name}: number`);
  }
  if (out.length !== undefined) {
    expectEqual(list.bytes.length, out.length, `${name}: length`);
  }
  if (out.sha256 !== undefined) {
    expectEqual(bytesToHex(await sha256Raw(list.bytes)), out.sha256, `${name}: sha256`);
  }
  if (list.entries.length === 0 || !equal(list.bytes, data)) {
    throw new Error(`${name}: list bytes differ`);
  }
  checkActive(list, data, name);
  let offset = 0;
  for (let index = 0; index < list.entries.length; index++) {
    const number = index + 1;
    const entry = list.entry(number);
    const entryHash = list.hashAt(number);
    if (entry === undefined || entryHash === undefined) {
      throw new Error(`${name}: missing entry ${number}`);
    }
    const expectedBytes = data.subarray(offset, offset + entry.length);
    if (!equal(entry, expectedBytes)) {
      throw new Error(`${name}: entry ${number} bytes differ`);
    }
    const record = list.entries[index];
    if (record.number !== number || !equal(record.bytes, entry) || !equal(record.hash, entryHash)) {
      throw new Error(`${name}: entry ${number} record differs`);
    }
    const computed = await hash('list entry hash', entry);
    if (!equal(computed, entryHash)) {
      throw new Error(`${name}: entry ${number} hash differs`);
    }
    offset += entry.length;
  }
  expectEqual(offset, data.length, `${name}: entry bytes cover the list`);
  const lastEntry = list.entries[list.entries.length - 1];
  if (!equal(list.head.hash, lastEntry.hash)) {
    throw new Error(`${name}: head hash is not the last entry hash`);
  }
  const head = readHead(headBytes(list.head));
  if (
    head === null ||
    head.generation !== list.head.generation ||
    head.number !== list.head.number ||
    !equal(head.hash, list.head.hash)
  ) {
    throw new Error(`${name}: head does not read back`);
  }
}

function sameBytes(a: Uint8Array, b: Uint8Array, context: string): void {
  if (!equal(a, b)) throw new Error(`${context}: bytes differ`);
}

function expectSignatureFailure(
  result: SignatureResult,
  check: 1 | 2 | 3 | 4,
  reason: string,
  context: string,
): void {
  if (result.ok) throw new Error(`${context}: signature was accepted`);
  expectEqual(result.check, check, `${context}: check`);
  expectEqual(result.reason, reason, `${context}: reason`);
}

export function vectorTests(vectors: VectorsFile): VectorTest[] {
  const tests: VectorTest[] = [];
  const builtCache = new Map<string, Promise<BuiltList>>();

  tests.push({
    name: 'the file has every group of cases',
    run: async () => {
      const least = {
        lists: 8,
        list_errors: 55,
        compare: 15,
        sign_key_checks: 14,
        seal_key_checks: 9,
      } as const;
      for (const group of Object.keys(least) as (keyof typeof least)[]) {
        if (vectors[group].length < least[group]) throw new Error(`${group}: cases are missing`);
      }
    },
  });

  const built = (name: string, limit?: number): Promise<BuiltList> => {
    const recipe = vectors.recipes[name];
    if (recipe === undefined) throw new Error(`missing recipe ${name}`);
    const steps = limit ?? recipe.steps.length;
    const key = `${name}:${steps}`;
    let pending = builtCache.get(key);
    if (pending === undefined) {
      pending = buildRecipe(recipe, steps);
      builtCache.set(key, pending);
    }
    return pending;
  };

  tests.push({
    name: 'fixed key: device id',
    run: async () => {
      const check = checkSignKey(decodeHex(vectors.device_id.sign_key, 'device_id'));
      if (!check.ok) throw new Error(`device_id sign key: ${check.reason}`);
      expectEqual(
        bytesToHex(await deviceId(check.key)),
        vectors.device_id.device_id,
        'fixed device id',
      );
    },
  });

  tests.push({
    name: 'fixed key: key id',
    run: async () => {
      expectEqual(
        bytesToHex(await keyId(decodeHex(vectors.key_id.sending_key, 'key_id'))),
        vectors.key_id.key_id,
        'fixed key id',
      );
    },
  });

  for (const testCase of vectors.lists) {
    tests.push({
      name: `list: ${testCase.name}`,
      run: async () => {
        if (testCase.in !== undefined) {
          if (testCase.bytes === undefined) throw new Error('list case has no bytes');
          const rebuilt = await buildRecipe(testCase.in);
          expectEqual(
            bytesToHex(rebuilt.bytes),
            testCase.bytes,
            `${testCase.name}: rebuilt bytes`,
          );
          const user = requireUser(testCase.in.user, testCase.name);
          const list = expectGood(await readList(user, rebuilt.bytes), testCase.name);
          await checkGoodList(list, rebuilt.bytes, testCase.out, testCase.name);
        } else if (testCase.recipe !== undefined) {
          const rebuilt = await built(testCase.recipe);
          const list = expectGood(await readList(rebuilt.user, rebuilt.bytes), testCase.name);
          sameBytes(list.user, rebuilt.user, `${testCase.name}: user`);
          await checkGoodList(list, rebuilt.bytes, testCase.out, testCase.name);
        } else {
          if (testCase.user === undefined || testCase.bytes === undefined) {
            throw new Error(`${testCase.name}: list case has no input`);
          }
          const user = requireUser(testCase.user, testCase.name);
          const data = decodeHex(testCase.bytes, testCase.name);
          const list = expectGood(await readList(user, data), testCase.name);
          await checkGoodList(list, data, testCase.out, testCase.name);
        }
      },
    });
  }

  for (const testCase of vectors.list_errors) {
    tests.push({
      name: `error: ${testCase.name}`,
      run: async () => {
        const user = requireUser(testCase.context.user, testCase.name);
        let data = decodeHex(testCase.bytes, testCase.name);
        if (testCase.base_recipe !== undefined) {
          const base = await built(testCase.base_recipe, testCase.base_steps);
          data = concat(base.bytes, data);
        }
        const result = await readList(user, data);
        if (!('outcome' in result)) {
          throw new Error(
            `${testCase.name}: accepted, expected ${testCase.error} at step ${testCase.step}`,
          );
        }
        const expectedOutcome = testCase.error === 'too new' ? 'tooNew' : 'damaged';
        expectEqual(result.outcome, expectedOutcome, `${testCase.name}: outcome`);
        expectEqual(result.step, testCase.step, `${testCase.name}: step`);
        if (typeof result.reason !== 'string' || result.reason.length === 0) {
          throw new Error(`${testCase.name}: reason is empty`);
        }
      },
    });
  }

  for (const testCase of vectors.compare) {
    tests.push({
      name: `compare: ${testCase.name}`,
      run: async () => {
        const knownUser = requireUser(testCase.user, `${testCase.name} known`);
        const serverUser = requireUser(testCase.server_user, `${testCase.name} server`);
        const known = expectGood(
          await readList(knownUser, decodeHex(testCase.known, `${testCase.name} known`)),
          `${testCase.name} known`,
        );
        const server = expectGood(
          await readList(serverUser, decodeHex(testCase.server, `${testCase.name} server`)),
          `${testCase.name} server`,
        );
        const comparison = compareLists(known, server);
        expectEqual(comparison.result, testCase.result, `${testCase.name}: result`);
        if (comparison.result === 'Shorter') {
          const missing = comparison.missing.map((entry) => bytesToHex(entry));
          expectEqual(missing.join(','), testCase.missing.join(','), `${testCase.name}: missing`);
        } else if (testCase.missing.length !== 0) {
          throw new Error(`${testCase.name}: unexpected missing entries`);
        }
      },
    });
  }

  for (const check of vectors.sign_key_checks) {
    tests.push({
      name: `sign key rule (${check.result}): ${check.key}`,
      run: async () => {
        const result = checkSignKey(decodeHex(check.key, 'sign key rule'));
        expectEqual(result.ok ? 'ok' : result.reason, check.result, 'sign key rule');
      },
    });
  }

  for (const check of vectors.seal_key_checks) {
    tests.push({
      name: `seal key rule (${check.result}): ${check.key}`,
      run: async () => {
        const result = checkSealKey(decodeHex(check.key, 'seal key rule'));
        expectEqual(result.ok ? 'ok' : result.reason, check.result, 'seal key rule');
      },
    });
  }

  let firstEntry: Promise<{
    body: Uint8Array;
    signer: Uint8Array;
    signature: Uint8Array;
  }> | null = null;
  const getFirstEntry = () => {
    if (firstEntry === null) {
      firstEntry = (async () => {
        const testCase = vectors.lists.find((item) => item.in !== undefined);
        if (testCase?.in === undefined) throw new Error('no recipe list case');
        const rebuilt = await buildRecipe(testCase.in, 1);
        const raw = rebuilt.entries[0];
        return {
          body: concat(rebuilt.user, raw.subarray(0, raw.length - 64)),
          signer: raw.subarray(110, 142),
          signature: raw.subarray(raw.length - 64),
        };
      })();
    }
    return firstEntry;
  };
  const getErrorEntry = (name: string) => {
    const testCase = vectors.list_errors.find((item) => item.name === name);
    if (testCase === undefined) throw new Error(`missing error case: ${name}`);
    const user = decodeHex(testCase.context.user, name);
    const bytes = decodeHex(testCase.bytes, name);
    const length = readU16BE(bytes, 0);
    const raw = bytes.subarray(0, length);
    return {
      body: concat(user, raw.subarray(0, raw.length - 64)),
      signer: raw.subarray(110, 142),
      signature: raw.subarray(raw.length - 64),
    };
  };

  tests.push({
    name: 'signature check: key',
    run: async () => {
      const entry = await getFirstEntry();
      const result = await verifySignature(
        new Uint8Array(32),
        'list entry',
        entry.body,
        entry.signature,
      );
      expectSignatureFailure(result, 1, 'refused', 'signature key');
    },
  });

  tests.push({
    name: 'signature check: first half',
    run: async () => {
      const refused = getErrorEntry('first half is a refused key');
      expectSignatureFailure(
        await verifySignature(refused.signer, 'list entry', refused.body, refused.signature),
        2,
        'refused',
        'first half refused',
      );
      const range = getErrorEntry('first half not below the field prime');
      expectSignatureFailure(
        await verifySignature(range.signer, 'list entry', range.body, range.signature),
        2,
        'range',
        'first half range',
      );
    },
  });

  tests.push({
    name: 'signature check: last half',
    run: async () => {
      const order = getErrorEntry('last half not below the group order');
      expectSignatureFailure(
        await verifySignature(order.signer, 'list entry', order.body, order.signature),
        3,
        'order',
        'last half order',
      );
    },
  });

  tests.push({
    name: 'signature check: verify',
    run: async () => {
      const entry = await getFirstEntry();
      const good = await verifySignature(
        entry.signer,
        'list entry',
        entry.body,
        entry.signature,
      );
      expectEqual(good.ok, true, 'good signature');
      const bad = await verifySignature(
        entry.signer,
        'list entry',
        concat(entry.body, new Uint8Array([0])),
        entry.signature,
      );
      expectSignatureFailure(bad, 4, 'verify', 'bad signature');
    },
  });

  tests.push({
    name: 'next generation',
    run: async () => {
      expectEqual(nextGeneration(0, 0), 1, 'next generation from zero');
      expectEqual(nextGeneration(5, 100), 100, 'next generation uses time');
      expectEqual(nextGeneration(2_147_483_647, 100), 2_147_483_648, 'above 2^31');
      expectEqual(nextGeneration(0xfffffffe, 0), 0xffffffff, 'top generation');
      expectEqual(nextGeneration(5, 0xffffffff), 0xffffffff, 'time at the top');
      expectEqual(nextGeneration(0xffffffff, 100), null, 'no next generation');
      for (const [highest, now] of [[-1, 100], [1, -1], [1, 1.5], [1, 1_798_000_000_000]]) {
        let threw = false;
        try {
          nextGeneration(highest, now);
        } catch (error) {
          threw = error instanceof RangeError;
        }
        if (!threw) throw new Error(`next generation took ${highest}, ${now}`);
      }
    },
  });

  tests.push({
    name: 'head bytes and readHead',
    run: async () => {
      const hash = new Uint8Array(32);
      hash[0] = 0xab;
      hash[31] = 0xcd;
      const head = { generation: 2_147_483_648, number: 1024, hash: hash as Hash };
      const bytes = headBytes(head);
      sameBytes(bytes.subarray(0, 4), new Uint8Array([0x80, 0, 0, 0]), 'head generation');
      sameBytes(bytes.subarray(4, 8), new Uint8Array([0, 0, 4, 0]), 'head number');
      const read = readHead(bytes);
      if (read === null) throw new Error('head did not read');
      expectEqual(read.generation, head.generation, 'readHead generation');
      expectEqual(read.number, head.number, 'readHead number');
      sameBytes(read.hash, head.hash, 'readHead hash');
      if (readHead(new Uint8Array(39)) !== null) throw new Error('short head read');
    },
  });

  tests.push({
    name: 'continue list keeps the original untouched',
    run: async () => {
      const testCase = vectors.lists.find(
        (item) => item.in !== undefined && item.in.steps.length >= 3,
      );
      if (testCase?.in === undefined) throw new Error('no multi-step recipe case');
      const recipe = testCase.in;
      const full = await buildRecipe(recipe);
      const prefix = await buildRecipe(recipe, 2);
      const user = requireUser(recipe.user, 'continue list');
      const original = expectGood(await readList(user, prefix.bytes), 'continue list prefix');
      const beforeBytes = full.bytes.slice(0, prefix.bytes.length);
      const originalHead = headBytes(original.head);
      const continued = expectGood(
        await continueList(original, full.bytes.subarray(prefix.bytes.length)),
        'continue list',
      );
      sameBytes(continued.bytes, full.bytes, 'continued bytes');
      checkActive(continued, full.bytes, 'continued');
      expectEqual(continued.entries.length, full.entries.length, 'continued entries');
      expectEqual(bytesToHex(headBytes(continued.head)), bytesToHex(full.head), 'continued head');
      expectEqual(bytesToHex(continued.identity), bytesToHex(full.identity), 'continued identity');
      sameBytes(original.bytes, beforeBytes, 'original bytes');
      checkActive(original, beforeBytes, 'original after continuing');
      expectEqual(original.entries.length, 2, 'original entries');
      expectEqual(bytesToHex(headBytes(original.head)), bytesToHex(originalHead), 'original head');
      const empty = expectGood(await continueList(original, new Uint8Array(0)), 'continue empty');
      if (empty === original) throw new Error('continue returned the same list object');
      sameBytes(empty.bytes, beforeBytes, 'empty continuation bytes');
      const refused = await continueList(original, new Uint8Array([0, 208]));
      if (!('outcome' in refused)) throw new Error('short continuation was accepted');
      expectEqual(refused.outcome, 'damaged', 'short continuation outcome');
      expectEqual(refused.step, 1, 'short continuation step');
      sameBytes(original.bytes, beforeBytes, 'original after refusal');
    },
  });

  return tests;
}
