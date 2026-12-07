import { ServiceUnavailableException } from '@nestjs/common';

/**
 * 503: the replay couldn't start because this server is busy making others
 * (no free copy slot in time). The controller adds `Retry-After`.
 */
export class ReplayBusyException extends ServiceUnavailableException {
  constructor(readonly retryAfterSeconds = 10) {
    super('Replay is busy, try again in a moment.');
  }
}
