import { Injectable } from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import {
  AuthDesktopSignInEvent,
  RoomEvents,
} from '@/rooms/room-subscription.events';

/**
 * A new or replaced link is a new way into the account, so the account is told
 * with the sign-in alert's event, marked as a link.
 */
@Injectable()
export class OidcLinkAlertService {
  constructor(private readonly eventEmitter: EventEmitter2) {}

  /** @param exceptSessionId - The session that made the link */
  linkChanged(
    userId: string,
    ipAddress: string | undefined,
    exceptSessionId?: string,
  ): void {
    const event: AuthDesktopSignInEvent = {
      userId,
      ipAddress,
      exceptSessionId,
      kind: 'link',
    };
    this.eventEmitter.emit(RoomEvents.AUTH_DESKTOP_SIGN_IN, event);
  }
}
