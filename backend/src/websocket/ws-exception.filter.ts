import {
  ArgumentsHost,
  Catch,
  HttpException,
  IntrinsicException,
  Logger,
} from '@nestjs/common';
import { BaseWsExceptionFilter, WsException } from '@nestjs/websockets';
import { ApiErrorFields, ErrorCode, SendAck } from '@semaphore-chat/shared';
import { isUUID } from 'class-validator';
import type { Socket } from 'socket.io';
import { answersFailureWithAck } from './send-ack';
import type { AuthenticatedSocket } from '@/common/utils/socket.utils';
import {
  errorCodeForStatus,
  isPlainObject,
  withErrorFields,
} from '@/common/errors/error-fields';
import { ValidationFailedException } from '@/common/pipes/app-validation.pipe';

/** Codes for the plain-string errors Nest and BaseWsExceptionFilter send. */
const CODE_FOR_MESSAGE: Partial<Record<string, ErrorCode>> = {
  'Forbidden resource': ErrorCode.FORBIDDEN,
  'Internal server error': ErrorCode.INTERNAL,
};

/** The ids of a payload that go into the log. Nothing else of it does. */
const LOGGED_IDS = [
  'channelId',
  'directMessageGroupId',
  'parentMessageId',
  'messageId',
] as const;

@Catch()
export class WsLoggingExceptionFilter extends BaseWsExceptionFilter {
  private readonly logger = new Logger(WsLoggingExceptionFilter.name);

  catch(caught: unknown, host: ArgumentsHost) {
    const exception = this.toWsException(caught, host);

    this.log(caught, exception, host);
    // BaseWsExceptionFilter logs an unknown error whole. It is logged above,
    // and an IntrinsicException gets the same answer without that.
    super.catch(
      exception instanceof WsException ? exception : new IntrinsicException(),
      host,
    );
    this.answerAck(exception, host);
  }

  /**
   * One line: the event, who sent it, the error and the ids it was about. An
   * unexpected error adds where it was thrown, without its message.
   */
  private log(caught: unknown, exception: unknown, host: ArgumentsHost) {
    const ws = host.switchToWs();
    const client = ws.getClient<Partial<AuthenticatedSocket>>();
    const data: unknown = ws.getData();

    const fields = [
      `event=${ws.getPattern()}`,
      `user=${client.handshake?.user?.id ?? 'unknown'}`,
    ];
    let stack: string | undefined;

    if (exception instanceof WsException) {
      const error: unknown = exception.getError();
      const code = Array.isArray(error)
        ? ErrorCode.VALIDATION_FAILED
        : isPlainObject(error)
          ? error.errorCode
          : undefined;
      if (caught instanceof HttpException) {
        fields.push(`status=${caught.getStatus()}`);
      }
      fields.push(`code=${typeof code === 'string' ? code : 'unknown'}`);
    } else if (exception instanceof Error) {
      const { code } = exception as Error & { code?: unknown };
      fields.push(`error=${exception.name}`);
      if (typeof code === 'string') fields.push(`code=${code}`);
      // The stack starts with the message, which may quote what was sent
      const start = exception.stack?.indexOf(exception.message) ?? -1;
      if (start >= 0) {
        stack = exception.stack!.slice(start + exception.message.length);
      }
    } else {
      fields.push('error=unknown');
    }

    if (isPlainObject(data)) {
      for (const key of LOGGED_IDS) {
        const value = data[key];
        // Only an id: a client can put anything under these keys
        if (isUUID(value)) fields.push(`${key}=${value as string}`);
      }
    }

    this.logger.error(`WebSocket error: ${fields.join(' ')}`, stack);
  }

  /** Fails the ack of a send, for a client that asked (see send-ack.ts). */
  private answerAck(exception: unknown, host: ArgumentsHost) {
    const ws = host.switchToWs();
    const ack: unknown = host.getArgByIndex(2);
    if (
      typeof ack !== 'function' ||
      !answersFailureWithAck(ws.getClient<Socket>(), ws.getPattern())
    ) {
      return;
    }

    const error =
      exception instanceof WsException ? exception.getError() : null;
    const fields = Array.isArray(error)
      ? {
          message: 'Validation failed',
          errorCode: ErrorCode.VALIDATION_FAILED,
        }
      : isPlainObject(error)
        ? error
        : { message: error ?? 'Internal server error' };
    const message = fields.message;
    const { errorCode, retryable, retryAfterMs } = withErrorFields(
      fields,
      (typeof message === 'string' && CODE_FOR_MESSAGE[message]) ||
        (error === null ? ErrorCode.INTERNAL : ErrorCode.BAD_REQUEST),
    ) as ApiErrorFields;

    (ack as (answer: SendAck) => void)({
      ok: false,
      error: {
        errorCode,
        message: Array.isArray(message) ? message.join('. ') : String(message),
        retryable,
        ...(retryAfterMs ? { retryAfterMs } : {}),
      },
    });
  }

  /** The last stop for every error payload, so all of them get the fields. */
  emitMessage(client: never, event: string, payload: unknown) {
    const message = isPlainObject(payload) ? payload.message : undefined;
    super.emitMessage(
      client,
      event,
      isPlainObject(payload)
        ? withErrorFields(
            payload,
            (typeof message === 'string' && CODE_FOR_MESSAGE[message]) ||
              ErrorCode.BAD_REQUEST,
          )
        : payload,
    );
  }

  private toWsException(caught: unknown, host: ArgumentsHost): unknown {
    // The global AppValidationPipe validates gateway payloads too (Nest 12
    // runs global pipes on gateways). Send its failures as a WsException
    // carrying the class-validator errors, as gateways did before Nest 12,
    // instead of letting BaseWsExceptionFilter report a BadRequestException
    // as "Internal server error".
    if (caught instanceof ValidationFailedException) {
      return new WsException(caught.validationErrors);
    }

    // Same for an error a service threw for a client to read. Anything else
    // stays "Internal server error": it may hold details clients shouldn't see.
    if (caught instanceof HttpException) {
      const response = caught.getResponse();
      const body = isPlainObject(response) ? response : { message: response };
      const ws = host.switchToWs();
      return new WsException(
        withErrorFields(
          {
            status: 'error',
            message: body.message,
            ...(body.errorCode ? { errorCode: body.errorCode } : {}),
            ...(body.retryAfterMs ? { retryAfterMs: body.retryAfterMs } : {}),
            cause: { pattern: ws.getPattern(), data: ws.getData<unknown>() },
          },
          errorCodeForStatus(caught.getStatus()),
        ),
      );
    }

    return caught;
  }
}
