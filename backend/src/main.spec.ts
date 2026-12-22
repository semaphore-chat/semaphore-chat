import { createServer, Server } from 'http';

/** Boots src/main.ts against a stand-in Nest app with a real HTTP server. */
const mockServer: Server = createServer();
const mockUse = jest.fn();
let mockListening: () => void;
const listening = new Promise<void>((resolve) => (mockListening = resolve));

jest.mock('@nestjs/core', () => ({
  ...jest.requireActual<object>('@nestjs/core'),
  NestFactory: {
    create: () =>
      Promise.resolve({
        getHttpServer: () => mockServer,
        use: mockUse,
        listen: () => mockListening(),
        get: jest.fn(),
        set: jest.fn(),
        useBodyParser: jest.fn(),
        useWebSocketAdapter: jest.fn(),
        useGlobalInterceptors: jest.fn(),
        useGlobalPipes: jest.fn(),
        setGlobalPrefix: jest.fn(),
        enableCors: jest.fn(),
        enableShutdownHooks: jest.fn(),
      }),
  },
}));
jest.mock('./app.module', () => ({ AppModule: class {} }));
jest.mock('./adapters/redis-io.adapter', () => ({
  RedisIoAdapter: class {
    connectToRedis = jest.fn();
  },
}));
jest.mock('./config/secret-checks', () => ({
  validateSecrets: jest.fn(),
  warnCookieSecureWithoutTrustProxy: jest.fn(),
}));

describe('main', () => {
  const swagger = process.env.ENABLE_SWAGGER;

  beforeAll(async () => {
    process.env.ENABLE_SWAGGER = 'false';
    await import('./main');
    await listening;
  });

  afterAll(() => {
    if (swagger === undefined) delete process.env.ENABLE_SWAGGER;
    else process.env.ENABLE_SWAGGER = swagger;
  });

  it('gives a whole request 2 hours and its headers 60 seconds', () => {
    expect(mockServer.requestTimeout).toBe(2 * 60 * 60 * 1000);
    expect(mockServer.headersTimeout).toBe(60 * 1000);
  });
});
