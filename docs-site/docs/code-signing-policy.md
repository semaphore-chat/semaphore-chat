# Code signing policy

**Semaphore Chat's downloads for Windows are not code-signed today.** The project intends to apply to
[SignPath Foundation](https://signpath.org) for free code signing. No application has been accepted. This page is the
policy that signing would follow.

Once signing is in place, this applies:

> Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by
> [SignPath Foundation](https://signpath.org).

## What would be signed

Only files built from this project's source code by GitHub Actions from the
[public repository](https://github.com/semaphore-chat/semaphore-chat): the Windows app (`semaphore-app.exe`), its
installer and its uninstaller. The app includes open source libraries built by others, among them LiveKit's prebuilt
libwebrtc (see [Third-party notices](third-party-notices.md)). Those are not signed on their own.

## Roles

- **Authors** (can change the source code without another review) and **reviewers** (review every change from anyone
  else): [members of the semaphore-chat organization](https://github.com/orgs/semaphore-chat/people)
- **Approvers** (approve each signing request by hand, one release at a time):
  [owners of the organization](https://github.com/orgs/semaphore-chat/people?query=role%3Aowner)

Everyone in these roles must use multi-factor authentication on GitHub and on SignPath.

## Privacy

See the [privacy statement](privacy.md). It lists what the apps and a server store, and every connection they make to
a system other than your server.

## Reporting a problem

To report a signed file that does not match this policy, or any security problem, use
[GitHub private vulnerability reporting](https://github.com/semaphore-chat/semaphore-chat/security/advisories/new).
