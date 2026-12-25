/**
 * Import first, before anything that loads AppModule: the rate limits are only
 * registered, and at their real values, when NODE_ENV isn't 'test'.
 */
process.env.NODE_ENV = 'development';

export {};
