import { WsLoggingExceptionFilter } from './ws-exception.filter';
import {
  ArgumentsHost,
  BadRequestException,
  ForbiddenException,
  Logger,
} from '@nestjs/common';
import { ErrorCode } from '@semaphore-chat/shared';
import { WsException } from '@nestjs/websockets';
import { ValidationFailedException } from '@/common/pipes/app-validation.pipe';

describe('WsLoggingExceptionFilter', () => {
  let filter: WsLoggingExceptionFilter;
  let mockHost: ArgumentsHost;
  let mockClient: any;

  beforeEach(() => {
    filter = new WsLoggingExceptionFilter();

    mockClient = {
      emit: jest.fn(),
    };

    mockHost = {
      switchToWs: jest.fn().mockReturnValue({
        getData: jest
          .fn()
          .mockReturnValue({ event: 'test', data: { foo: 'bar' } }),
        getClient: jest.fn().mockReturnValue(mockClient),
        getPattern: jest.fn(),
      }),
      switchToHttp: jest.fn(),
      switchToRpc: jest.fn(),
      getArgByIndex: jest.fn(),
      getArgs: jest.fn(),
      getType: jest.fn(),
    };
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(filter).toBeDefined();
  });

  describe('catch', () => {
    it('sends validation failures from the global pipe as a WsException with the class-validator errors', () => {
      const validationErrors = [
        {
          property: 'channelId',
          children: [],
          constraints: { isString: 'channelId must be a string' },
        },
      ];
      const loggerSpy = jest
        .spyOn(filter['logger'], 'error')
        .mockImplementation();

      filter.catch(
        new ValidationFailedException(validationErrors, [
          'channelId must be a string',
        ]),
        mockHost,
      );

      expect(mockClient.emit).toHaveBeenCalledWith(
        'exception',
        validationErrors,
      );
      expect(loggerSpy).toHaveBeenCalledWith(
        expect.stringContaining('code=VALIDATION_FAILED'),
        undefined,
      );
    });

    it('reports an HTTP exception with its message and a code', () => {
      jest.spyOn(filter['logger'], 'error').mockImplementation();

      filter.catch(new BadRequestException('nope'), mockHost);

      expect(mockClient.emit).toHaveBeenCalledWith(
        'exception',
        expect.objectContaining({
          status: 'error',
          message: 'nope',
          errorCode: ErrorCode.BAD_REQUEST,
          retryable: false,
        }),
      );
    });

    it('keeps a specific code and retryAfterMs from an HTTP exception', () => {
      jest.spyOn(filter['logger'], 'error').mockImplementation();

      filter.catch(
        new ForbiddenException({
          message: 'Wait',
          errorCode: ErrorCode.SLOWMODE,
          retryAfterMs: 5000,
        }),
        mockHost,
      );

      expect(mockClient.emit).toHaveBeenCalledWith(
        'exception',
        expect.objectContaining({
          message: 'Wait',
          errorCode: ErrorCode.SLOWMODE,
          retryable: true,
          retryAfterMs: 5000,
        }),
      );
    });

    describe('the ack of a send', () => {
      const ack = jest.fn();
      const asSend = (protocol?: number, pattern = 'sendMessage') => {
        const ws = mockHost.switchToWs() as unknown as {
          getPattern: jest.Mock;
        };
        ws.getPattern.mockReturnValue(pattern);
        mockClient.handshake = { auth: { protocol } };
        (mockHost.getArgByIndex as jest.Mock).mockReturnValue(ack);
        jest.spyOn(filter['logger'], 'error').mockImplementation();
      };

      beforeEach(() => ack.mockClear());

      it('stays unanswered for a client that did not ask', () => {
        asSend();
        filter.catch(new ForbiddenException('No'), mockHost);
        expect(ack).not.toHaveBeenCalled();
        expect(mockClient.emit).toHaveBeenCalled();
      });

      it('stays unanswered for other events', () => {
        asSend(2, 'addReaction');
        filter.catch(new ForbiddenException('No'), mockHost);
        expect(ack).not.toHaveBeenCalled();
      });

      it('carries a service error, with its wait', () => {
        asSend(2);
        filter.catch(
          new ForbiddenException({
            message: 'Wait',
            errorCode: ErrorCode.SLOWMODE,
            retryAfterMs: 5000,
          }),
          mockHost,
        );
        expect(ack).toHaveBeenCalledWith({
          ok: false,
          error: {
            errorCode: ErrorCode.SLOWMODE,
            message: 'Wait',
            retryable: true,
            retryAfterMs: 5000,
          },
        });
      });

      it('carries a validation failure', () => {
        asSend(2);
        filter.catch(new ValidationFailedException([], ['bad']), mockHost);
        expect(ack).toHaveBeenCalledWith({
          ok: false,
          error: {
            errorCode: ErrorCode.VALIDATION_FAILED,
            message: 'Validation failed',
            retryable: false,
          },
        });
      });

      it('hides an unexpected error', () => {
        asSend(2);
        const loggerSpy = jest
          .spyOn(Logger.prototype, 'error')
          .mockImplementation();
        filter.catch(new Error('secret detail'), mockHost);
        loggerSpy.mockRestore();
        expect(ack).toHaveBeenCalledWith({
          ok: false,
          error: {
            errorCode: ErrorCode.INTERNAL,
            message: 'Internal server error',
            retryable: true,
          },
        });
      });
    });

    it('never reveals an unexpected error', () => {
      const loggerSpy = jest
        .spyOn(Logger.prototype, 'error')
        .mockImplementation();

      filter.catch(new Error('secret detail'), mockHost);
      loggerSpy.mockRestore();

      expect(mockClient.emit).toHaveBeenCalledWith(
        'exception',
        expect.objectContaining({
          message: 'Internal server error',
          errorCode: ErrorCode.INTERNAL,
          retryable: true,
        }),
      );
    });

    describe('the log', () => {
      const userId = '11111111-1111-4111-8111-111111111111';
      const channelId = '22222222-2222-4222-8222-222222222222';
      const parentMessageId = '33333333-3333-4333-8333-333333333333';
      const secret = 'the words of the message';
      const payload = {
        channelId,
        parentMessageId,
        directMessageGroupId: secret,
        messageId: null,
        spans: [{ type: 'PLAINTEXT', text: secret }],
        other: secret,
      };
      let logged: jest.SpyInstance;

      beforeEach(() => {
        // Every Nest logger, BaseWsExceptionFilter's own included
        logged = jest.spyOn(Logger.prototype, 'error').mockImplementation();
        const ws = mockHost.switchToWs() as unknown as {
          getData: jest.Mock;
          getPattern: jest.Mock;
        };
        ws.getData.mockReturnValue(payload);
        ws.getPattern.mockReturnValue('sendMessage');
        mockClient.handshake = { user: { id: userId }, auth: {} };
      });

      afterEach(() => logged.mockRestore());

      const output = () => JSON.stringify(logged.mock.calls);
      const context = `event=sendMessage user=${userId}`;
      const ids = `channelId=${channelId} parentMessageId=${parentMessageId}`;

      it('has the event, who, the status, code and ids of a refused send', () => {
        filter.catch(
          new ForbiddenException({
            message: `No: ${secret}`,
            errorCode: ErrorCode.SLOWMODE,
          }),
          mockHost,
        );

        expect(logged.mock.calls).toEqual([
          [
            `WebSocket error: ${context} status=403 code=SLOWMODE ${ids}`,
            undefined,
          ],
        ]);
        // The sender still gets its own payload back
        expect(mockClient.emit).toHaveBeenCalledWith(
          'exception',
          expect.objectContaining({
            cause: { pattern: 'sendMessage', data: payload },
          }),
        );
      });

      it('leaves out what a validation failure quotes', () => {
        filter.catch(
          new ValidationFailedException(
            [{ property: 'spans', value: secret, children: [] }],
            [secret],
          ),
          mockHost,
        );

        expect(output()).not.toContain(secret);
        expect(output()).toContain(
          `${context} status=400 code=VALIDATION_FAILED ${ids}`,
        );
      });

      it('has where an unexpected error was thrown, without its message', () => {
        const error = Object.assign(new Error(`bad query:\n  ${secret}`), {
          code: 'P2003',
        });
        filter.catch(error, mockHost);

        expect(logged).toHaveBeenCalledTimes(1);
        expect(output()).not.toContain(secret);
        expect(output()).toContain(`${context} error=Error code=P2003 ${ids}`);
        expect(logged.mock.calls[0]).toEqual([
          expect.any(String),
          expect.stringContaining('ws-exception.filter.spec.ts'),
        ]);
        expect(mockClient.emit).toHaveBeenCalledWith('exception', {
          status: 'error',
          message: 'Internal server error',
          errorCode: ErrorCode.INTERNAL,
          retryable: true,
          cause: { pattern: 'sendMessage', data: payload },
        });
      });

      it.each([
        ['an object', { detail: secret }],
        ['a string', secret],
        ['null', null],
        ['undefined', undefined],
      ])('says nothing about %s that was thrown', (_name, thrown) => {
        filter.catch(thrown, mockHost);

        expect(logged.mock.calls).toEqual([
          [`WebSocket error: ${context} error=unknown ${ids}`, undefined],
        ]);
      });

      it.each([null, undefined, 'text', 123, [channelId]])(
        'logs no ids from a payload that is %p',
        (data) => {
          (
            mockHost.switchToWs() as unknown as { getData: jest.Mock }
          ).getData.mockReturnValue(data);

          filter.catch(new WsException(secret), mockHost);

          expect(logged.mock.calls).toEqual([
            [`WebSocket error: ${context} code=unknown`, undefined],
          ]);
        },
      );
    });
  });
});
