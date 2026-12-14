/**
 * The message length limit on the composer and the edit field (#1226): the server's limit from the public settings,
 * the length of a draft counted as the server counts it (`messageTextLength` over the spans the draft sends), and the
 * counter's rule, as the native clients' `draft_length`: shown only in the last tenth of the limit, as Discord does,
 * and always once over it.
 */
import { useQuery } from '@tanstack/react-query';
import { MAX_MESSAGE_LENGTH, messageTextLength, type MessageLengthSpan } from '@semaphore-chat/shared';
import { instanceControllerGetPublicSettingsOptions } from '../../api-client/@tanstack/react-query.gen';

/** The server's limit, or the shared default while the settings load (or an older server leaves it out). */
export function useMessageLimit(): number {
  const { data } = useQuery(instanceControllerGetPublicSettingsOptions());
  return messageLimitFrom(data?.maxMessageLength);
}

/** Pure: a usable limit from the settings' value. */
export function messageLimitFrom(value: number | null | undefined): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? Math.floor(value) : MAX_MESSAGE_LENGTH;
}

export interface DraftLength {
  /** Characters left; negative is over the limit. */
  remaining: number;
  /** The composer's counter: `remaining` in the last tenth of the limit and over it, else undefined (hidden). */
  counter: number | undefined;
  /** Over the limit: the server would refuse it, so Send and Save are off. */
  over: boolean;
}

/** Pure: where a draft's spans stand against the limit. */
export function draftLength(spans: readonly MessageLengthSpan[], limit: number): DraftLength {
  const remaining = limit - messageTextLength(spans);
  return {
    remaining,
    counter: remaining <= Math.floor(limit / 10) ? remaining : undefined,
    over: remaining < 0,
  };
}

/** Said when Send is pressed over the limit: "Your message is 27 characters too long". */
export function tooLongText(remaining: number): string {
  const over = -remaining;
  return over === 1 ? 'Your message is 1 character too long' : `Your message is ${over} characters too long`;
}
