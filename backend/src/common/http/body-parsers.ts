import type { NestExpressApplication } from '@nestjs/platform-express';
import { json, type NextFunction, type Request, type Response } from 'express';
import { E2EE_MAX_LIST_REQUEST_BYTES } from '@/e2ee/e2ee.constants';

/**
 * The content type LiveKit sends its webhooks with. It isn't
 * `application/json`, so Nest's default JSON parser leaves such a body
 * unparsed: the webhook DTO then fails validation (400) before
 * LivekitWebhookController runs, and no participant_joined/left event is
 * ever handled.
 */
export const LIVEKIT_WEBHOOK_CONTENT_TYPE = 'application/webhook+json';

/**
 * Body parsers on top of Nest's defaults. Create the app with
 * `rawBody: true`: webhook signatures are checked against the exact bytes
 * received (`req.rawBody`), which a re-serialized body doesn't reproduce
 * (LiveKit's protojson output varies its whitespace).
 */
export function configureBodyParsers(app: NestExpressApplication): void {
  // A whole device list is larger than the usual JSON limit. This route's
  // parser comes first; the general one then leaves the parsed body alone.
  const listParser = json({
    limit: E2EE_MAX_LIST_REQUEST_BYTES,
    inflate: false,
  });
  app.use(
    '/api/e2ee/lists',
    (req: Request, res: Response, next: NextFunction) => {
      // The route itself, not what lies under it
      if (req.method === 'POST' && req.path === '/') listParser(req, res, next);
      else next();
    },
  );
  // This replaces Nest's default JSON parser (it skips its own once a JSON
  // parser is registered), so it must cover application/json as well.
  // `inflate: false` rejects any compressed request body (gzip, deflate,
  // br) with 415 instead of handing it to a decompressor: no client sends
  // compressed request bodies, and keeping them out of Node's Brotli decoder
  // removes the Node2Shell (CVE-2026-111497) attack surface from the request
  // path. LiveKit's webhook body goes through this same parser.
  app.useBodyParser('json', {
    type: ['application/json', LIVEKIT_WEBHOOK_CONTENT_TYPE],
    inflate: false,
  });
  // Nest also registers a urlencoded parser of its own (extended: true) at
  // init, before this runs; registering one here with the same name makes
  // Nest skip its default, so compressed urlencoded bodies are rejected too.
  // No raw or text body parser is registered, so there is nothing else to
  // configure.
  app.useBodyParser('urlencoded', {
    extended: true,
    inflate: false,
  });
}
