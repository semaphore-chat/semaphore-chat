import { SetMetadata } from '@nestjs/common';

export const CHECKED_ELSEWHERE_KEY = 'rbacCheckedElsewhere';

/**
 * Marks a handler that declares no permission action on purpose. The reason
 * says who may call it and what enforces that. It goes on the handler itself,
 * never on the class, so a new handler does not inherit it.
 */
export const CheckedElsewhere = (reason: string): MethodDecorator =>
  SetMetadata(CHECKED_ELSEWHERE_KEY, reason);
