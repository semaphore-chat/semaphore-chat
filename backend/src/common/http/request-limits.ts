import type { Server } from 'http';
import type { NextFunction, Request, Response } from 'express';

/**
 * How long a client may take to send a whole request, headers and body. Node's
 * default of 5 minutes fails any large upload on a slow connection wherever
 * the reverse proxy streams the body through (Caddy does): 500 MB needs about
 * 14 Mbit/s to arrive in 5 minutes. 2 hours fits 1 GB at 1.2 Mbit/s, and the
 * largest limit an admin can set (2047 MB) at 2.4 Mbit/s. It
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

/**
 * The one route that takes files. Its multipart uploads get
 * REQUEST_TIMEOUT_MS.
 */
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

/**
 * Drops a request whose body takes too long, unless it is a multipart upload.
 */
export function limitOtherBodies(limitMs = OTHER_BODY_TIMEOUT_MS) {
  return (req: Request, res: Response, next: NextFunction): void => {
    // req.is, as the upload parser (multer) decides what it reads
    const isUpload =
      req.path === UPLOAD_PATH && req.is('multipart/form-data') !== false;
    if (!req.complete && !isUpload) limitBody(req, res, limitMs);
    next();
  };
}

/**
 * Drops the connection if the body has not arrived within `limitMs`. Runs
 * until then, not until the answer is sent, and holds nothing afterwards.
 */
function limitBody(req: Request, res: Response, limitMs: number): void {
  const { socket } = req;
  const stop = () => {
    clearTimeout(timer);
    req.off('end', stop);
    socket.off('close', stop);
  };
  const stopIfOver = () => {
    if (req.complete || socket.destroyed) stop();
  };
  const timer = setTimeout(() => {
    stop();
    if (!req.complete) socket.destroy();
  }, limitMs).unref();
  // Fires once a body that is read, or thrown away after the answer, is in
  req.once('end', stop);
  // A small body, or none, is in by now whether or not anything reads it
  setImmediate(stopIfOver);
  res.once('close', () => {
    stopIfOver();
    // Once answered, a request no longer hears that its connection ended
    if (!req.complete && !socket.destroyed) socket.once('close', stop);
  });
}
