/**
 * Build the signed list bytes described by a vectors.json recipe. Test-only:
 * the reader tests both replay the stored bytes and rebuild the recipes, so
 * the shared cases can be checked without a list writer in production.
 */
import {
  concat,
  hexToBytes,
  writeU16BE,
  writeU32BE,
  base64UrlToBytes,
} from '../../src/e2ee/bytes';
import { hash, labelBytes, type Label } from '../../src/e2ee/keys';
import type { UserId } from '../../src/e2ee/types';
import { userIdFromBytes } from '../../src/e2ee/types';

export interface RecipeDevice {
  seed: string;
}

export interface RecipeStep {
  op: 'first' | 'add' | 'remove' | 'new_seal';
  device?: number;
  signer?: number;
  subject?: number;
  seal?: string;
  role?: number;
  extension?: string;
}

export interface RecipeInput {
  user: string;
  generation: number;
  devices: RecipeDevice[];
  steps: RecipeStep[];
}

export interface BuiltList {
  user: UserId;
  bytes: Uint8Array;
  entries: Uint8Array[];
  hashes: Uint8Array[];
  identity: Uint8Array;
  head: Uint8Array;
  number: number;
}

export interface ListOut {
  identity: string;
  head: string;
  number?: number;
  length?: number;
  sha256?: string;
}

export interface ListCase {
  name: string;
  in?: RecipeInput;
  recipe?: string;
  user?: string;
  bytes?: string;
  out: ListOut;
}

export interface ErrorCase {
  name: string;
  bytes: string;
  context: { user: string };
  error: 'too new' | 'damaged';
  step: number;
  base_recipe?: string;
  base_steps?: number;
}

export interface CompareCase {
  name: string;
  user: string;
  server_user: string;
  known: string;
  server: string;
  result: string;
  missing: string[];
}

export interface KeyCheckCase {
  key: string;
  result: string;
}

export interface VectorsFile {
  device_id: { sign_key: string; device_id: string };
  key_id: { sending_key: string; key_id: string };
  sign_key_checks: KeyCheckCase[];
  seal_key_checks: KeyCheckCase[];
  recipes: Record<string, RecipeInput>;
  lists: ListCase[];
  list_errors: ErrorCase[];
  compare: CompareCase[];
}

interface SubtleLike {
  digest(algorithm: string, data: Uint8Array): Promise<ArrayBuffer>;
  importKey(
    format: string,
    keyData: Uint8Array,
    algorithm: string,
    extractable: boolean,
    keyUsages: readonly string[],
  ): Promise<unknown>;
  exportKey(format: string, key: unknown): Promise<unknown>;
  sign(algorithm: string, key: unknown, data: Uint8Array): Promise<ArrayBuffer>;
}

function isSubtleLike(value: unknown): value is SubtleLike {
  if (typeof value !== 'object' || value === null) return false;
  if (!('digest' in value) || typeof value.digest !== 'function') return false;
  if (!('importKey' in value) || typeof value.importKey !== 'function') return false;
  if (!('exportKey' in value) || typeof value.exportKey !== 'function') return false;
  return 'sign' in value && typeof value.sign === 'function';
}

function subtle(): SubtleLike {
  const globalValue: object = globalThis;
  const cryptoValue: unknown = 'crypto' in globalValue ? globalValue.crypto : undefined;
  if (typeof cryptoValue !== 'object' || cryptoValue === null || !('subtle' in cryptoValue)) {
    throw new Error('WebCrypto is unavailable');
  }
  const subtleValue: unknown = cryptoValue.subtle;
  if (!isSubtleLike(subtleValue)) throw new Error('WebCrypto is unavailable');
  return subtleValue;
}

function decodeHex(text: string): Uint8Array {
  const bytes = hexToBytes(text);
  if (bytes === null) throw new Error(`bad hex: ${text}`);
  return bytes;
}

const PKCS8_PREFIX = decodeHex('302e020100300506032b657004220420');

class Device {
  readonly seed: Uint8Array;
  private loaded: Promise<{ privateKey: unknown; publicKey: Uint8Array }> | null = null;

  constructor(seed: Uint8Array) {
    this.seed = seed;
  }

  private keys(): Promise<{ privateKey: unknown; publicKey: Uint8Array }> {
    if (this.loaded === null) {
      this.loaded = (async () => {
        const webCrypto = subtle();
        const pkcs8 = concat(PKCS8_PREFIX, this.seed);
        const privateKey = await webCrypto.importKey('pkcs8', pkcs8, 'Ed25519', true, ['sign']);
        const jwk = await webCrypto.exportKey('jwk', privateKey);
        if (
          typeof jwk !== 'object' ||
          jwk === null ||
          !('x' in jwk) ||
          typeof jwk.x !== 'string'
        ) {
          throw new Error('Ed25519 JWK has no public x');
        }
        const publicKey = base64UrlToBytes(jwk.x);
        if (publicKey === null || publicKey.length !== 32) {
          throw new Error('Ed25519 JWK x is not 32 bytes');
        }
        return { privateKey, publicKey };
      })();
    }
    return this.loaded;
  }

  async publicKey(): Promise<Uint8Array> {
    return (await this.keys()).publicKey;
  }

  async signLabeled(label: Label, message: Uint8Array): Promise<Uint8Array> {
    const webCrypto = subtle();
    const { privateKey } = await this.keys();
    const signed = concat(labelBytes(label), message);
    return new Uint8Array(await webCrypto.sign('Ed25519', privateKey, signed));
  }
}

interface EntryFields {
  kind: 1 | 2 | 3 | 4;
  role: 1 | 2;
  generation: number;
  number: number;
  previous: Uint8Array;
  subjectSign: Uint8Array;
  subjectSeal: Uint8Array;
  signerPublic: Uint8Array;
  consent?: Uint8Array;
  extension: Uint8Array;
}

const SUITE_DEVICE = 1;
const ZERO32 = new Uint8Array(32);

async function encodeEntry(
  user: Uint8Array,
  fields: EntryFields,
  signer: Device,
): Promise<Uint8Array> {
  const isAdd = fields.kind === 2;
  const base = 142 + (isAdd ? 64 : 0);
  const length = base + 2 + fields.extension.length + 64;
  const parts: Uint8Array[] = [
    writeU16BE(length),
    new Uint8Array([1, fields.kind, fields.role, SUITE_DEVICE]),
    writeU32BE(fields.generation),
    writeU32BE(fields.number),
    fields.previous,
    fields.subjectSign,
    fields.subjectSeal,
    fields.signerPublic,
  ];
  if (isAdd) parts.push(fields.consent ?? new Uint8Array(64));
  parts.push(writeU16BE(fields.extension.length), fields.extension);
  const body = concat(...parts);
  if (body.length !== length - 64) throw new Error('entry body length is wrong');
  const signature = await signer.signLabeled('list entry', concat(user, body));
  if (signature.length !== 64) throw new Error('Ed25519 signature is not 64 bytes');
  return concat(body, signature);
}

function index(step: RecipeStep, name: 'device' | 'signer' | 'subject'): number {
  const value = step[name];
  if (value === undefined || !Number.isInteger(value) || value < 0) {
    throw new Error(`recipe step has no ${name}`);
  }
  return value;
}

function roleOf(step: RecipeStep): 1 | 2 {
  if (step.role === 1 || step.role === 2) return step.role;
  throw new Error('recipe add step has a bad role');
}

function sealOf(step: RecipeStep): Uint8Array {
  if (typeof step.seal !== 'string') throw new Error('recipe step has no seal');
  const seal = decodeHex(step.seal);
  if (seal.length !== 32) throw new Error('recipe seal is not 32 bytes');
  return seal;
}

function extensionOf(step: RecipeStep): Uint8Array {
  return typeof step.extension === 'string' && step.extension.length > 0
    ? decodeHex(step.extension)
    : new Uint8Array(0);
}

/** Build a recipe list, optionally only its first `limit` steps. */
export async function buildRecipe(recipe: RecipeInput, limit?: number): Promise<BuiltList> {
  const userBytes = decodeHex(recipe.user);
  const user = userIdFromBytes(userBytes);
  if (user === null) throw new Error('recipe user is not 16 bytes');
  const devices = recipe.devices.map((device) => new Device(decodeHex(device.seed)));
  const active = new Map<number, { seal: Uint8Array; role: 1 | 2 }>();
  const entries: Uint8Array[] = [];
  const hashes: Uint8Array[] = [];
  let identity: Uint8Array | null = null;
  const steps = limit === undefined ? recipe.steps : recipe.steps.slice(0, limit);
  for (const step of steps) {
    const extension = extensionOf(step);
    if (step.op === 'first') {
      const deviceIndex = index(step, 'device');
      const device = devices[deviceIndex];
      const publicKey = await device.publicKey();
      const seal = sealOf(step);
      const raw = await encodeEntry(
        userBytes,
        {
          kind: 1,
          role: 1,
          generation: recipe.generation,
          number: entries.length + 1,
          previous: hashes.length === 0 ? ZERO32 : hashes[hashes.length - 1],
          subjectSign: publicKey,
          subjectSeal: seal,
          signerPublic: publicKey,
          extension,
        },
        device,
      );
      entries.push(raw);
      hashes.push(await hash('list entry hash', raw));
      identity = await hash('identity', concat(userBytes, raw));
      active.set(deviceIndex, { seal, role: 1 });
    } else if (step.op === 'add') {
      const signer = devices[index(step, 'signer')];
      const subjectIndex = index(step, 'subject');
      const subject = devices[subjectIndex];
      const subjectPublic = await subject.publicKey();
      const signerPublic = await signer.publicKey();
      const seal = sealOf(step);
      const role = roleOf(step);
      if (identity === null) throw new Error('add step before first');
      const consentBody = concat(
        userBytes,
        identity,
        new Uint8Array([role, SUITE_DEVICE]),
        subjectPublic,
        seal,
      );
      const consent = await subject.signLabeled('join', consentBody);
      const raw = await encodeEntry(
        userBytes,
        {
          kind: 2,
          role,
          generation: recipe.generation,
          number: entries.length + 1,
          previous: hashes[hashes.length - 1],
          subjectSign: subjectPublic,
          subjectSeal: seal,
          signerPublic,
          consent,
          extension,
        },
        signer,
      );
      entries.push(raw);
      hashes.push(await hash('list entry hash', raw));
      active.set(subjectIndex, { seal, role });
    } else if (step.op === 'remove') {
      const signer = devices[index(step, 'signer')];
      const subjectIndex = index(step, 'subject');
      const subject = devices[subjectIndex];
      const subjectPublic = await subject.publicKey();
      const signerPublic = await signer.publicKey();
      const current = active.get(subjectIndex);
      if (current === undefined) throw new Error('remove step of inactive subject');
      const raw = await encodeEntry(
        userBytes,
        {
          kind: 3,
          role: current.role,
          generation: recipe.generation,
          number: entries.length + 1,
          previous: hashes[hashes.length - 1],
          subjectSign: subjectPublic,
          subjectSeal: current.seal,
          signerPublic,
          extension,
        },
        signer,
      );
      entries.push(raw);
      hashes.push(await hash('list entry hash', raw));
      active.delete(subjectIndex);
    } else if (step.op === 'new_seal') {
      const signerIndex = index(step, 'signer');
      const signer = devices[signerIndex];
      const signerPublic = await signer.publicKey();
      const seal = sealOf(step);
      const current = active.get(signerIndex);
      if (current === undefined) throw new Error('new seal step of inactive device');
      const raw = await encodeEntry(
        userBytes,
        {
          kind: 4,
          role: 1,
          generation: recipe.generation,
          number: entries.length + 1,
          previous: hashes[hashes.length - 1],
          subjectSign: signerPublic,
          subjectSeal: seal,
          signerPublic,
          extension,
        },
        signer,
      );
      entries.push(raw);
      hashes.push(await hash('list entry hash', raw));
      active.set(signerIndex, { seal, role: current.role });
    } else {
      throw new Error('unknown recipe op');
    }
  }
  const lastHash = hashes.length === 0 ? ZERO32 : hashes[hashes.length - 1];
  return {
    user,
    bytes: concat(...entries),
    entries,
    hashes,
    identity: identity ?? ZERO32,
    head: concat(writeU32BE(recipe.generation), writeU32BE(entries.length), lastHash),
    number: entries.length,
  };
}

/** Raw SHA-256, for checking the stored long-list sha256 output. */
export async function sha256Raw(bytes: Uint8Array): Promise<Uint8Array> {
  return new Uint8Array(await subtle().digest('SHA-256', bytes));
}
