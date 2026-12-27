/**
 * Writer and reader result shapes for the web crypto half.
 */
import type { e2ee } from '@semaphore-chat/shared';

export type Refusal = e2ee.Refusal;
export type ReadResult<T> = e2ee.ReadResult<T>;

export type WriteError =
  | 'NotTheWriter'
  | 'WrongKey'
  | 'TooLong'
  | 'Limits'
  | 'MessageId'
  | 'Extension'
  | 'Members'
  | 'RecordNumber'
  | 'Chat'
  | 'Chunk'
  | 'NotAdded'
  | 'NotAMember'
  | 'NotActive';

export interface WriteRefusal {
  readonly ok: false;
  readonly error: WriteError;
}

export type WriteResult<T> =
  | { readonly ok: true; readonly value: T }
  | WriteRefusal;

export function written<T>(value: T): WriteResult<T> {
  return { ok: true, value };
}

export function refusedWrite(error: WriteError): WriteRefusal {
  return { ok: false, error };
}
