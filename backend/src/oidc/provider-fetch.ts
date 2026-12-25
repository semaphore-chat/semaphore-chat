import { BlockList, isIP } from 'net';
import { Agent, fetch } from 'undici';
import {
  classifyAddress,
  guardedLookup,
} from '@/common/utils/public-address.util';

/** How long one request to the provider may take, body included. */
export const PROVIDER_TIMEOUT_MS = 10_000;
/** The largest answer read from the provider. */
export const PROVIDER_MAX_BYTES = 1024 * 1024;

const loopback = new BlockList();
loopback.addSubnet('127.0.0.0', 8, 'ipv4');
loopback.addAddress('::1', 'ipv6');

const isLoopback = (address: string) => {
  const family = isIP(address);
  if (family === 0) return false;
  return loopback.check(address, family === 4 ? 'ipv4' : 'ipv6');
};

export interface ProviderRequest {
  method?: string;
  headers?: Record<string, string>;
  body?: unknown;
  signal?: AbortSignal;
}

export type ProviderFetch = (
  url: string,
  options?: ProviderRequest,
) => Promise<Response>;

export interface ProviderFetchOptions {
  /** `OIDC_ALLOW_INSECURE_HTTP`: `http:` and loopback providers. */
  allowInsecure: boolean;
  /** Which hosts may be on a private network; default: any. */
  allowPrivateNetwork?: (hostname: string) => boolean;
  timeoutMs?: number;
  maxBytes?: number;
}

/** A request the provider rules refuse. The message is safe to show. */
export class ProviderFetchError extends Error {}

/**
 * The only way the server talks to the identity provider. A provider may sit
 * on a home network, so private ranges are allowed; loopback, link-local and
 * cloud metadata addresses are refused when the connection is made. Redirects
 * are not followed, and each answer is limited in time and size.
 */
export function createProviderFetch({
  allowInsecure,
  allowPrivateNetwork = () => true,
  timeoutMs = PROVIDER_TIMEOUT_MS,
  maxBytes = PROVIDER_MAX_BYTES,
}: ProviderFetchOptions): ProviderFetch {
  const alsoAllow = allowInsecure ? isLoopback : undefined;
  const dispatcher = new Agent({
    connect: { lookup: guardedLookup(allowPrivateNetwork, alsoAllow) },
  });

  return async (url, options = {}) => {
    const target = new URL(url);
    if (
      target.protocol !== 'https:' &&
      !(allowInsecure && target.protocol === 'http:')
    ) {
      throw new ProviderFetchError('The provider must be reached over https');
    }
    // A literal address skips the lookup, so it is checked here
    const host = target.hostname.replace(/^\[|\]$/g, '');
    const kind = isIP(host) !== 0 ? classifyAddress(host) : 'public';
    if (
      (kind === 'forbidden' && !alsoAllow?.(host)) ||
      (kind === 'private-network' && !allowPrivateNetwork(host))
    ) {
      throw new ProviderFetchError(
        `Refusing to connect to the address ${host}`,
      );
    }

    const timeout = AbortSignal.timeout(timeoutMs);
    const response = await fetch(target, {
      method: options.method,
      headers: options.headers,
      body: options.body as string | URLSearchParams | undefined,
      redirect: 'manual',
      signal: options.signal
        ? AbortSignal.any([options.signal, timeout])
        : timeout,
      dispatcher,
    });

    if (response.status >= 300 && response.status < 400) {
      await response.body?.cancel();
      throw new ProviderFetchError(
        'The provider answered with a redirect, which is not followed',
      );
    }

    const chunks: Uint8Array[] = [];
    let size = 0;
    for await (const chunk of response.body ?? []) {
      size += (chunk as Uint8Array).length;
      if (size > maxBytes) {
        throw new ProviderFetchError(
          'The provider answered with too much data',
        );
      }
      chunks.push(chunk as Uint8Array);
    }

    // Node's own Response, which openid-client expects. The body is already
    // decoded, so the headers that described the encoded one go.
    const headers = new Headers([...response.headers]);
    headers.delete('content-encoding');
    headers.delete('content-length');
    return new Response(chunks.length ? Buffer.concat(chunks) : null, {
      status: response.status,
      headers,
    });
  };
}
