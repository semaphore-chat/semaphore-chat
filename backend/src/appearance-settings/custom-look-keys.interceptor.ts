import {
  BadRequestException,
  CallHandler,
  ExecutionContext,
  Injectable,
  NestInterceptor,
} from '@nestjs/common';
import { CUSTOM_LOOK_KEYS } from './dto/custom-look.dto';

/**
 * Refuses a custom look with a key it doesn't have, judged on the body as sent.
 * The DTO can't see every one: the validation pipe deletes `__proto__`,
 * `constructor` and `prototype`, and class-transformer skips `toString`.
 * Interceptors run before pipes.
 */
@Injectable()
export class CustomLookKeysInterceptor implements NestInterceptor {
  intercept(context: ExecutionContext, next: CallHandler) {
    const { body } = context
      .switchToHttp()
      .getRequest<{ body?: Record<string, unknown> }>();
    for (const field of ['customDark', 'customLight']) {
      const look = body?.[field];
      if (
        typeof look === 'object' &&
        look !== null &&
        Object.keys(look).some((key) => !CUSTOM_LOOK_KEYS.includes(key))
      ) {
        throw new BadRequestException(
          `${field} takes only base, accent, tint and shade`,
        );
      }
    }
    return next.handle();
  }
}
