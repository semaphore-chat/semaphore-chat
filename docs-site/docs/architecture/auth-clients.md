# Auth Clients

How a client signs in, stores its refresh token and stays signed in. This is
the contract for anything that talks to the API: the web app, the Electron app,
and native desktop or mobile clients. The OpenAPI spec describes the same
headers and fields per endpoint.

## Client types

A client says what it is with the `X-Client-Type` header:

| Value | Client | Refresh token |
|---|---|---|
| `web`, or no header, or an unknown value | A web browser | `refresh_token` cookie (httpOnly, SameSite=Strict) |
| `electron` | The Electron desktop app | Response body |
| `desktop-native` | A native desktop app | Response body, no cookies |
| `mobile-native` | A native mobile app | Response body, no cookies |

The web app doesn't send the header. A client that gets its refresh token in
the body stores it itself (OS keychain, iOS Keychain, Android Keystore) and
sends it back in the body. The token is an opaque string to the client, and
gets replaced on every refresh.

## Headers

| Header | Who | What |
|---|---|---|
| `X-Client-Type` | Non-web clients | See above |
| `X-Device-Id` | Every client; required for native | A random UUID generated once per install and kept. A new sign-in replaces the sessions of the same install, and a refresh within the grace window must come from the same id |
| `User-Agent` | Every client; required for native | Compared, exactly, when a rotated token is presented again within the grace window, so keep it stable between requests |
| `X-Device-Name` | Native, optional | The name in the owner's sessions list, as percent-encoded UTF-8. The server takes out control and format characters and angle brackets and caps it at 64 characters. It is user-supplied: don't log it or render it unescaped |

A native client without `X-Device-Id` or a `User-Agent` gets a 400, before a
sign-in code is spent.

## Signing in

`POST /auth/login` and `POST /auth/desktop/token` answer with `accessToken`
and, for a client that gets body delivery, `refreshToken`.

Password sign-ins to one username from one address are refused with 429 for 15
minutes after 10 wrong passwords; a right one clears the count.

**Sign in with browser** is PKCE: the client creates a verifier, sends the user
to `/#/desktop-login` in the system browser with its challenge, gets a
single-use code back and redeems it with the verifier at
`POST /auth/desktop/token`. The endpoints know nothing about how the code gets
back to the client; the page picks one of two fixed targets, never a URL taken
from the link:

- the desktop app's loopback listener (`&port=…`):
  `http://127.0.0.1:<port>/callback`, RFC 8252 section 7.3;
- the Android app (`&return=android`, offered when the public settings say
  `appBrowserLogin`): an `intent:` URL pinned to the app's package
  (`ANDROID_APP_PACKAGE` in `frontend/src/utils/desktopLogin.ts`), which opens
  `app.semaphorechat.android://sign-in?code=…&state=…` in the app, RFC 8252 section 7.1. A
  backgrounded Android app can be frozen while the browser is in front, so it
  doesn't listen on loopback.

## Signing in with a code

A signed-in device shows a code, as a QR code or eight letters, and a new
device uses it to sign in. The public settings say `deviceLinkSignIn: true`
when the server offers it; it is missing on older servers, which means `false`.
An admin can switch it off with `PATCH /instance/settings`
(`deviceLinkSignIn`). The steps for people using it are in
[Sign in with a code](../installation/sign-in-with-a-code.md).

The signed-in device, with its access token in the `Authorization` header
(a cookie alone is refused):

1. `POST /auth/device-link` with `password`, or `oidcFlow` and `proofNonce` (a
   `confirm` sign-in at the provider started with `confirmFor: "makeCode"` and
   `proofNonce` as its `codeChallenge`). Answers `id`, `secret`, `userCode`, `serverUrl` (the
   server's public address, or `null`) and `expiresInSeconds`. A new code
   replaces the session's waiting or scanned one; an approved code is left
   alone until it is redeemed or expires.
2. `GET /auth/device-link/:id`, every 2 s while the code is on screen.
   `status` is `waiting`, `scanned`, `approved` or `done`; once scanned,
   `device { name, clientType }` and `digits` are set. A code that is gone, or
   another session's, is a 404.
3. `POST /auth/device-link/:id/approve` (409 if the code has not been claimed
   yet or was approved already; 404 if it is gone or another session's).
4. `DELETE /auth/device-link/:id` refuses or closes the code. After an
   approval it takes it back, until the new device has redeemed it; after
   that it answers 409.

The new device, signed out, with the same headers as any sign-in:

1. `POST /auth/device-link/claim` with `secret` or `userCode` (case, spaces and
   dashes don't matter) and a PKCE S256 `codeChallenge`. Answers `code`,
   `digits` (the signed-in device shows the same ones) and `expiresInSeconds`.
2. `POST /auth/device-link/poll` with `code` and `codeVerifier`, every 2 s.
   `status` is `waiting`, `approved`, `refused` or `expired`.
3. Once approved, `POST /auth/desktop/token` with `code` and `codeVerifier`,
   as for Sign in with browser.

A code works for one claim. It lasts 5 minutes, then 2 minutes from the claim
to approve it, then 60 seconds to redeem it. Errors carry `errorCode`:
`DEVICE_LINK_OFF` (403, switched off), `DEVICE_LINK_USED` (409, already
claimed) and `DEVICE_LINK_EXPIRED` (404). After 10 failed `userCode`
claims in 15 minutes, an address gets 429 for typed codes; claims by `secret`
are limited per request only. While Redis is unreachable every step fails.

The two devices can pass each other one opaque text each while they pair:
the claim takes an optional `deviceNote`, which the signed-in device reads in
the status (step 2); approve takes an optional `approvalNote`, which the new
device gets in its poll once `approved`. Each is 1 to 4096 base64url
characters, kept only with the pending sign-in and never interpreted. Public
settings say `deviceLinkNotes: true` when the server passes them on; older
servers drop them.

The new session is listed with the device name and type that were shown for
approval. A code approved while it was allowed can still be finished: switching
the feature off leaves the 60 seconds to redeem, and switching password sign-in
off leaves a code already made with a password up to 8 minutes.

The QR code holds `<server address>/#/link?v=1&s=<secret>`; ignore parameters
you don't know, and ask for an app update on a higher `v`. Don't log the link,
the secret, the code or the letters.

## Signing in with your own provider

The server can use [one OIDC provider](../installation/sign-in-provider.md).
`GET /instance/settings/public` says what is offered:

| Field | Meaning |
|---|---|
| `passwordSignIn` | `false`: `POST /auth/login` and `POST /users` answer 403 `PASSWORD_SIGN_IN_OFF`. Missing on older servers, which means `true` |
| `oidc` | `{ buttonText, autoLaunch, startUrl }`, or `null` when there is no provider |

Native clients don't talk to the provider. They use **Sign in with browser**
and add `&via=oidc` to the page's address, and get their tokens from
`POST /auth/desktop/token` as before.

The web app's flow, all under `/auth/oidc`:

1. `POST start` answers with the provider's address and a `flow` id, and sets
   a cookie for this attempt.
2. The provider redirects to `GET callback`. It never makes a session: it sends
   the browser to `/#/oidc?flow=…`, with `&error=<code>` on failure.
3. `POST resolve` signs in, or asks for a username (`POST create`) or an
   existing account (`POST link-existing`).

All three finishing calls need the attempt's cookie, and take the same headers
as other sign-ins. A signed-in browser connects and disconnects with
`start-linked`, `confirm-link` and `unlink`; `GET /auth/methods` says what the
account has.

`POST /auth/desktop/authorize` takes **either** `password` **or** `oidcFlow`, a
provider sign-in made for that app's challenge within the last 5 minutes.

A provider sign-in proves one thing, set when it starts: `start-linked` with
`purpose: "confirm"` takes `confirmFor`: `approveApp` (the default), `makeCode`
(a [sign-in code](#signing-in-with-a-code)) or `e2eeList`. It also takes
`codeChallenge`: the app's PKCE challenge for `approveApp`, or a random
`proofNonce` for `makeCode` and `e2eeList`. One flow can prove only the thing
it started for. `start` with a `codeChallenge` can only approve that app.

## Refreshing

`POST /auth/refresh` takes the token from the body or the cookie:

| Request | Used | Answer |
|---|---|---|
| Cookie only | The cookie | New cookies. **Never** a refresh token in the body, whatever the headers say |
| Valid token in the body (with or without a cookie) | The body token | The new refresh token in the body |
| Invalid token in the body (with or without a cookie) | Nothing | 401. The cookie isn't tried |

## Logging out and sessions

`POST /auth/logout` takes the access token, and the refresh token from the
cookie or the body. `GET /auth/sessions` and `DELETE /auth/sessions` find the
current session from the refresh cookie or, without one, the access token's
`sid`. WebSocket authentication and `REAUTHENTICATE` use the access token and
are the same for every client type; send it in the `Authorization` header
rather than the `token` query parameter, which ends up in access logs.

## Sign-in notices

The account's other sessions get the `desktopSignIn` socket event, and show
"Your account was signed in to on another device", when:

- a password or provider sign-in comes from a device that is new to the
  account. A device is known while the account has a session of its
  `X-Device-Id`, or for 180 days after it signed out of a session at least 24
  hours old (the newest 50 such devices). A sign-in without `X-Device-Id`
  counts as new;
- an app is signed in through **Sign in with browser** or a code.

When a sign-in provider is connected to the account, the event carries
`kind: "link"` and the apps say so instead; disconnecting it is in
**Settings → Sessions** on the web.

The new device itself is not told. The notice reaches apps that are connected
at that moment.

The account forgets signed-out devices when its other sessions are all ended,
when its password is reset or set by an administrator or the server command,
and when it is deleted. Ending one session forgets that session's device.

## Older servers and clients

The desktop and Android apps need a server on 0.16.0 or newer. With an older one they say that the server needs an update: on the connect screen, or in place of the app for someone already signed in, who stays signed in and can try again after the update. A server tells the apps how old it is with `apiLevel` in its public settings; for one that doesn't send it (0.16 and 0.17), they ask for a route that 0.16.0 added.

- **A native client on a server from before this contract** gets no
  `refreshToken` from a sign-in. It should tell the user that the server is too
  old, and must not pretend to be something else.
- **The Electron app on an older server** works: it keeps its default user
  agent, and the server ignores the new header.
- **Electron builds from before the header on a newer server** work: a sign-in
  from an `Electron` user agent counts as `electron`. That fallback goes away
  in a later release, when those builds are gone.

## What protects the refresh token

Script in a web page (XSS) must not get a browser's refresh token. What
prevents that:

1. **The cookie is httpOnly, and a cookie refresh never answers in the body.**
   A page can't read the cookie, so it has no token to put in a request body.
   This is the protection, and it doesn't depend on any header.
2. **`POST /auth/login` needs a password and `POST /auth/desktop/token` a PKCE
   code.** Script in a page can't make either by itself, so body delivery on
   these endpoints gives it nothing new.
3. **The provider sign-in routes (`/auth/oidc/*`) always use cookie delivery**,
   whatever the request says it is. A provider sign-in can go through without
   the person typing anything, and only the web app in a browser uses these
   routes: an app signs in with `POST /auth/desktop/token`.

### The header checks are defense in depth

`X-Client-Type` is a request, not proof. On top of the above, the sign-in
endpoints don't give body delivery to a request that visibly comes from a web
page: an `http(s)` `Origin`, or `Sec-Fetch-Site: same-origin` or `same-site`
(`isBrowserPageRequest`). Native clients also can't have any `Origin` or
`Sec-Fetch-*` header. **This is not a security boundary**, and nothing should
rely on it:

- Firefox lets page script forge `User-Agent`, and a same-origin `fetch` with
  `mode: 'same-origin'` and `referrerPolicy: 'no-referrer'` sends `Origin: null`
  there. Chromium does neither. `frontend/e2e/auth-token-delivery.spec.ts` pins
  this per browser. `Origin: null` passes the check for `electron`, in case
  builds in the field send it; the current packaged app sends no `Origin` at
  all, and `Sec-Fetch-Site: cross-site` where fetch metadata is sent.
- `Sec-Fetch-Site` catches that case only where browsers send it: HTTPS and
  localhost. On an instance served over plain HTTP, Firefox page script gets
  past the check.
- Web views get no exception: a mobile app built on one has an `http(s)`
  `Origin` and gets cookies.

### What this doesn't cover

- Script in the Electron renderer can ask the preload bridge for the stored
  token.
- `POST /auth/desktop/authorize` and `POST /auth/device-link` need the
  account's password or a new sign-in at the provider besides the page's
  access token. Script in a page can use them only if it gets hold of one.
