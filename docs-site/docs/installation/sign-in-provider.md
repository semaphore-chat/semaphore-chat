# Sign in with your own provider

People can sign in to your server through your own identity provider, such as
Keycloak or Authentik. It uses OpenID Connect (OIDC). There is one provider per
server. Password sign-in stays on unless you turn it off.

Only an instance owner can set this up.

!!! info "Which providers were tried"
    Only **Keycloak** (26.8) has been tried, over plain HTTP in our test setup.
    The notes for other providers are [untested](#provider-notes).

## Set it up

1. **Open your server over HTTPS** at the address people use. Your provider
   must use HTTPS too.
2. **At your provider**, make a client:
    - a confidential web client (it has a client secret);
    - the authorization code flow;
    - scopes `openid email profile`;
    - one redirect URI: `https://<your server>/api/auth/oidc/callback`.

    The same address serves the web app, the desktop apps and the Android app.
3. **In Semaphore Chat**, open **Admin → Sign-in**
   (`<your server>/#/admin/sign-in`).
4. Fill in the **Issuer URL**, **Client ID** and **Client secret**.
5. Check the **Public address of this server**. The redirect URI is built from
   it. If `PUBLIC_APP_URL` is set on the server, it is used and the field is
   locked. Without it, type the address here.
6. Choose **Check connection**, turn **Sign in with your provider** on, and
   choose **Save changes**.
7. Sign in once through the provider to see that it works.

The client secret is stored encrypted with a key made from `JWT_SECRET`. It is
never shown again. If you change `JWT_SECRET`, enter the secret again.

### The settings

| Setting | What it does | Default |
|---|---|---|
| Button text | The words on the sign-in button | `Sign in with your provider` |
| Scope | The scopes asked for | `openid email profile` |
| Auto register | Makes an account for someone new. It works in every registration mode, also closed. Off: only people with an account here can use the provider | on |
| Auto launch | Starts the provider sign-in as soon as the sign-in page opens in a browser | off |
| Admin claim | A claim that gives or takes the Instance Admin role. Empty means no claim is used | empty |

With auto launch on, open `<your server>/#/login?autoLaunch=0` to stay on the
sign-in page.

## What people see

**First sign-in.** They choose a username once, or choose **I already have an
account** and enter that account's username and password to connect it.
Accounts are never matched by email alone. Usernames can't be changed later,
and two accounts can't be merged.

**Later sign-ins** go straight in.

**Settings → Sessions → Sign-in methods** connects or disconnects the provider.
Both ask for the password. Someone without a password can't disconnect.

**Desktop and Android apps** sign in through the browser. The app asks for a
fresh sign-in at the provider, then one click to approve it. See
[Sign in with browser](desktop-browser-sign-in.md).

## The admin claim

Set **Admin claim** to the name of a claim your provider sends, for example
`semaphore_role`. The value must be plain text. It is read at every provider
sign-in:

| The claim says | What happens |
|---|---|
| `admin` | The account gets the Instance Admin role |
| `user` | The Instance Admin role is **taken away**, also if you gave it in the app |
| anything else, or no claim | Nothing changes |

Removing someone from the admin group at your provider often just stops the
claim being sent, and then **they stay an admin here**. To take the role away
from the provider, send `user` for everyone who is not an admin. A change takes
effect at the person's next provider sign-in, not at once. To take the role away
now, remove it in the app too.

A claim never makes or unmakes an owner.

## Turn password sign-in off

First connect your own account under **Settings → Sessions**. Then use **Turn
off password sign-in** on the Sign-in page.

You must have signed in with the provider, or connected to it, since its
settings last changed: the issuer, client ID, client secret, scope or public
address. Otherwise the page and the server command say so. Sign out, sign in
with the provider once, and try again. This shows that the settings work.

While password sign-in is off:

- Changing one of those settings asks you to confirm. Stay signed in until a
  provider sign-in has worked.
- One owner stays connected to the provider: the last connected owner's link
  can't be removed, and that owner can't be demoted.

- Nobody can sign in or register with a username and password.
- People who are signed in stay signed in.
- Someone whose account is not connected signs in at the provider, then enters
  their old password once to connect it.
- No password-reset emails are sent. (They are also never sent to an account
  without a password.)

To turn it on again, use the button on the same page, or the server command.

## Server commands

If nobody can sign in, run `semaphore-admin` in the backend container:

```bash
docker compose exec backend semaphore-admin enable-password-login
kubectl exec deploy/<backend> -- semaphore-admin enable-password-login
```

| Command | What it does |
|---|---|
| `status` | Shows how people can sign in now |
| `enable-password-login` | Lets people sign in with a password again |
| `disable-password-login` | Turns password sign-in off. The provider must be on, and an owner must have signed in with it since its settings last changed |
| `enable-oidc-login` / `disable-oidc-login` | Turns provider sign-in on or off. It can't be turned off while password sign-in is off |
| `reset-password <username>` | Prints a new random password once and signs the account out everywhere. It also works for an account that never had a password. It does not remove the provider connection |
| `unlink <username>` | Removes the account's provider connection and signs it out everywhere |
| `move-issuer <old> <new>` | Keeps accounts connected when your provider gets a new issuer address. Write both exactly as the provider does, including any final `/` |

Changes work at once, with no restart. If you forgot the owner's password, run
`reset-password`. If password sign-in is off, also run
`enable-password-login`. After `move-issuer`, check the connection on the
Sign-in page.

## Removing people

!!! warning "Removing someone at the provider does not sign them out here"
    Their open sessions keep working, and keep renewing, until they sign out.
    **Ban them here too.**

- **Ban** keeps them out. A banned account can't sign in through the provider.
- **Delete** does not keep them out. With auto register on, they can sign in
  again and get a new, empty account.
- To move an account to another person at the provider, an admin does this on
  the Users page:
    1. Choose **Remove provider link**.
    2. Choose **Reset password**, and give the new password to that person.
    3. The person signs in at the provider, chooses **I already have an
       account**, and enters the account's username and the new password.

    If they choose a new username instead, they get a second, empty account.
    This works while password sign-in is off too.

Signing out in Semaphore Chat does not sign you out at the provider.

## Networks and certificates

With Docker Compose, a variable in `.env` alone does not reach the backend. Add
`PUBLIC_APP_URL`, `NODE_EXTRA_CA_CERTS` or `OIDC_ALLOW_INSECURE_HTTP` under
`backend: environment:` in your Compose file, for example
`PUBLIC_APP_URL: ${PUBLIC_APP_URL}`.

- The server must reach the issuer URL, and so must people's browsers. Both use
  the same address.
- A provider on a home network works. Loopback, link-local and cloud metadata
  addresses are refused.
- **A private certificate authority:** mount its certificate into the backend
  container and set `NODE_EXTRA_CA_CERTS` to its path.
- **Plain HTTP** is refused. For a closed test network only, set
  `OIDC_ALLOW_INSECURE_HTTP=true` on the backend. The client secret and tokens
  then travel unencrypted; the backend logs a warning at start and the Sign-in
  page says so. See
  [Configuration](configuration.md#sign-in-with-your-own-provider).

## Provider notes

Every provider needs the client described under [Set it up](#set-it-up).
"Their docs" means the note comes from the provider's own documentation or
source code. "Not checked" means nobody has confirmed it.

### Keycloak (tried)

- Issuer URL: `https://<host>/realms/<realm>`.
- Turn **Client authentication** on for the client.
- First sign-in, later sign-ins, connecting an existing account and app
  approval were tried.
- Admin claim (not tried): add a mapper to the client that sends a plain text
  claim, and include it in the ID token or user info.

### Authentik (not tried)

- Issuer URL: `https://<host>/application/o/<slug>/` (not checked).
- Pick a signing key on the provider (not checked). Without one, tokens are
  signed with HS256, which Semaphore Chat refuses.
- `email_verified` is false by default (their docs). Semaphore Chat doesn't use
  it.

### Authelia (not tried)

- Issuer URL: `https://<host>` (not checked).
- Email and name are only in user info by default (their docs). Semaphore Chat
  reads user info, so no `claims_policy` is needed.
- Leave the token auth method on its default, `client_secret_basic` (their
  docs).

### Pocket ID (not tried)

- Issuer URL: its `APP_URL` (not checked).
- It accepts both client secret methods and `prompt=login` (their source).
- You can limit a client to some groups. Use that to choose who gets in (not
  checked).

### Zitadel (not tried)

- Issuer URL: `https://<instance domain>` (not checked).
- Choose "Code" with a client secret (not checked).
- `preferred_username` is `name@domain` (their docs). The username offered here
  is the part before the `@`.
- Its roles claim is not plain text, so the admin claim needs an action that
  sends `admin` or `user` (not checked).

### Others

Any OIDC provider with the client above should work. One that doesn't send
`auth_time` can't prove that an app approval used a fresh sign-in; **Check
connection** tells you.

## Upgrading and going back

- The upgrade adds a database migration.
- **Going back to 0.17 or older:** accounts without a password can't sign in
  there.
- During a rolling update, an old copy of the backend answers with an error
  (500) if someone tries a password for an account that has none.
