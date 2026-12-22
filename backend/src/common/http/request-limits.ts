import type { Server } from 'http';
import type { NextFunction, Request, Response } from 'express';

/**
 * How long a client may take to send a whole request, headers and body. Node's
 * default of 5 minutes fails any large upload on a slow connection wherever
 * the reverse proxy streams the body through (Caddy does): 500 MB needs about
 * 14 Mbit/s to arrive in 5 minutes. 2 hours fits 500 MB at 0.6 Mbit/s. It
 * does not limit responses (downloads, long polls) or websockets.
 */
export const REQUEST_TIMEOUT_MS = 2 * 60 * 60 * 1000;

/**
 * How long a client may take to send the request headers (Node's default).
 * Set explicitly so the long REQUEST_TIMEOUT_MS does not leave slow-header
 * connections open for longer.
 */
export const HEADERS_TIMEOUT_MS = 60 * 1000;

/**
 * How long a connection may stay silent while a request body is still due, so
 * that a stalled or abandoned body does not hold it for REQUEST_TIMEOUT_MS.
 */
export const BODY_IDLE_TIMEOUT_MS = 2 * 60 * 1000;

/** The one route that takes files, and so gets REQUEST_TIMEOUT_MS. */
export const UPLOAD_PATH = '/api/file-upload';

/**
 * How long the body of any other request may take (Node's default for a whole
 * request). Bodies are read before the token is checked, so without it anyone
 * could hold connections for hours.
 */
export const OTHER_BODY_TIMEOUT_MS = 5 * 60 * 1000;

export function setRequestTimeouts(server: Server): void {
  server.requestTimeout = REQUEST_TIMEOUT_MS;
  server.headersTimeout = HEADERS_TIMEOUT_MS;
}

/**
 * Drops a connection that sends nothing for `idleMs` while its request body is
 * incomplete. Once the whole body has arrived the idle timer is switched off,
 * so a slow handler or a long response is not cut.
 *
 * The timer is the socket's own, not a `data` listener on the request: a
 * listener would start the stream before the upload parser is attached.
 */
export function dropStalledRequestBodies(idleMs = BODY_IDLE_TIMEOUT_MS) {
  return (req: Request, res: Response, next: NextFunction): void => {
    if (!req.complete) {
      const { socket } = req;
      socket.setTimeout(idleMs);
      // With a listener on the response, Node leaves the decision to us
      res.on('timeout', () => {
        if (req.complete) socket.setTimeout(0);
        else socket.destroy();
      });
    }
    next();
  };
}

/** Drops a request to any route but the upload one whose body takes too long. */
export function limitOtherBodies(limitMs = OTHER_BODY_TIMEOUT_MS) {
  return (req: Request, res: Response, next: NextFunction): void => {
    if (!req.complete && req.path !== UPLOAD_PATH) {
      const timer = setTimeout(() => {
        if (!req.complete) req.socket.destroy();
      }, limitMs);
      timer.unref();
      res.on('close', () => clearTimeout(timer));
    }
    next();
  };
}
