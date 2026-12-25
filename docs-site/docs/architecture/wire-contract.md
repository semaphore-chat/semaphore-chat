# Wire Contract

REST and Socket.IO share one description of what goes over the wire. Clients can be generated from it, in any language.

---

## Where it lives

| File | What it is |
|---|---|
| `backend/src/**/dto/*.dto.ts` | The source: NestJS DTOs |
| `backend/openapi.json` | Generated. The REST API, plus every socket payload as a named component |
| `backend/socket-events.json` | Generated. Socket event names, each pointing at its component in `openapi.json` |
| `shared/src/generated/` | Generated. The TypeScript wire types the backend and the frontend compile against |

CI fails when a generated file is out of date. To regenerate, see OpenAPI SDK Client Regeneration in `CLAUDE.md`.

A message has one shape, `MessageDto`, on REST and on the socket. `toMessageDto()` in `backend/src/messages/message.mapper.ts` is the only way a message row becomes one: it lists every field, so a new column stays private until it is added there and to the DTO.

To add a socket event, add its payload DTO and an entry in `backend/src/websocket/socket-event-schemas.ts`. The map must cover every event, so a new one that isn't listed doesn't compile.

---

## Rules for readers

Clients in the field stay old for a long time, so a client has to survive a newer server.

1. **Ignore unknown fields.** New fields can appear on any object at any time.
2. **Ignore unknown events.** A new server sends events an old client has never heard of.
3. **Treat an unknown enum value as a fallback, not an error.** Enums grow: a new `SpanType` must not lose the rest of the message. For a span, render its `text` if it has one. Never fail the whole payload.
4. **Treat a missing optional field and `null` the same.** Required fields are always present, and are `null` when they have no value. A field may only be missing if it's optional in the schema, or if the server is older than the schema you generated from.
5. **Removed messages are blank.** A message with `deletedAt` set may have no spans, attachments or reactions, depending on what the reader may see.

---

## Rules for writers

Once released, the contract only grows.

- **Don't** remove or rename a field, change its type, or make a nullable field required to send, without a compatibility plan.
- **Don't** change what an enum value means.
- **Do** add new fields and new enum values, and write the code that sends them so old clients can ignore them.
- **Do** use named types: no inline objects or anonymous unions in a DTO, because generators turn them into unusable names, or nothing at all.
- **Do** say `| null` when a field has no value, and make a field optional only when it is really absent.

`backend/test/message-wire-contract.e2e-spec.ts` and `backend/test/socket-events-contract.e2e-spec.ts` check real responses and payloads against the spec with every object closed, so a field the spec doesn't declare fails the test, while the published spec stays open for rule 1. `frontend/src/__tests__/features/messageWireReplay.test.tsx` replays recorded payloads through the real socket handlers and message renderer; run it against an older client's checkout before changing what a message looks like.

---

## Notification levels

`channelNotificationLevelUpdated` (`{ channelId, level }`, `level` null when the override was cleared) and `notificationSettingsUpdated` (the saved settings, whole, as `GET /api/notifications/settings` returns them) go to the user's own sessions only, after the write. The device that made the change gets them too. An older server sends neither: a client then learns of a change at its next read.

---

## Events the contract tests can't drive

Declared in `socket-events.json`, but not exercised end to end:

| Event | Why |
|---|---|
| `replayBufferStopped`, `replayBufferFailed`, `egressSegmentsReady` | They need a running replay recorder. The compiler checks their emit sites against the generated types |
| `replayClipReady`, `replayClipFailed` | They need a replay recording and a queued clip. The compiler checks their emit sites against the generated types |

---

## Presence

Presence is per user and goes only to the people who already see online/offline (a shared community, a DM group or an accepted friend; instance admins get no exemption). A user is `online`, `idle` or `offline`.

`userOnline` is sent when a user comes online and **again whenever they move between online and idle** (both ways), with `status` saying which (`online` or `idle`). `userOffline` carries `status: 'offline'`. `status` is optional in the schema because the same payload type is shared with `userOffline`, but the server always sends it: a missing `status` on `userOnline` means `online` (from an older server).

REST: `GET /api/presence/user/:userId` returns `status` and `isOnline` (`status !== 'offline'`). The bulk and multi-user endpoints return `presence` plus `idleUserIds`, the idle subset of the `true` keys (idle users remain `true`). The community endpoint returns `onlineUserIds`, `onlineCount` and `idleUserIds`; idle users are included in `onlineUserIds` and `onlineCount`. A missing `idleUserIds` from an older server means nobody is idle.

The server derives idle from the `idle` flag clients send on `presenceOnline` (the same flag that says push may be delivered): a user shows idle once every live connection has been idle for at least five minutes. One active device keeps the user online. Idle is a display state only; it never removes the user from online counts or lists. Broadcasts can still arrive out of order across replicas in rare races; clients refetch presence on reconnect.

## Push notifications

A device registers a Web Push subscription with `POST /api/push/subscribe` (`endpoint`, `keys.p256dh`, `keys.auth`, and an optional `userAgent`). `GET /api/push/vapid-public-key` gives the instance's application server key, and `DELETE /api/push/unsubscribe` forgets a subscription. This is the same subscription the PWA's service worker makes; a UnifiedPush distributor hands an Android app one.

The server sends each notification as a Web Push message whose body is `aes128gcm` (RFC 8291), encrypted to that subscription's `p256dh` and `auth`. The push service only stores and delivers the ciphertext; the UnifiedPush connector on the device decrypts it. The decrypted body is this JSON:

```json
{
  "title": "Ada",
  "body": "the first 100 characters of the message",
  "tag": "<notificationId>",
  "data": {
    "notificationId": "...",
    "channelId": "...",
    "communityId": "...",
    "directMessageGroupId": null,
    "type": "USER_MENTION",
    "markReadToken": "...",
    "messageId": "...",
    "parentMessageId": null
  }
}
```

| Field | Meaning |
|---|---|
| `title`, `body` | What the notification shows. |
| `tag` | The notification id; a repeat delivery of the same notification replaces itself. The native client groups by conversation instead (`channel:<id>` / `dm:<id>`). |
| `data.notificationId` | The `Notification.id`. |
| `data.channelId`, `data.directMessageGroupId` | The conversation. One is `null`: a channel message or thread reply names the channel, a DM names the group. |
| `data.communityId` | The channel's community; absent for a DM. |
| `data.type` | The Prisma `NotificationType`: `DIRECT_MESSAGE`, `USER_MENTION`, `SPECIAL_MENTION`, `CHANNEL_MESSAGE` or `THREAD_REPLY`. |
| `data.markReadToken` | Optional, for the PWA's "Mark as read" action button. Absent when the server has no JWT secret to mint one. |
| `data.messageId`, `data.parentMessageId` | What a tap opens: the message, and the thread for a `THREAD_REPLY` (`parentMessageId` is `null` otherwise). |

The ids are `null` where they do not apply, and a reader ignores fields it does not know. An unknown `type` is a channel message, as rule 3 says. The native client reads this with `semaphore_core::notify::from_push_payload` (exported over UniFFI): it drops a payload over 4096 bytes, accepts no missing conversation or notification id, and never logs the title or body.

### Friend request pushes

An incoming friend request is not a `Notification`, so its pushes have their own `data.type` and never carry `data.notificationId`. Both have the tag `friend-request:<friendshipId>`, a TTL of 24 hours and `data.v` 1.

| `data.type` | Sent | Other `data` fields |
|---|---|---|
| `FRIEND_REQUEST` | To all the receiver's subscriptions, when they are not active and not in Do Not Disturb. `title` is the sender's name, `body` is `Sent you a friend request`. | `friendshipId`, `senderId`, `senderName`, `sentAt` (epoch ms) and, if the sender has an avatar, `senderAvatarFileId` |
| `FRIEND_REQUEST_WITHDRAWN` | To Android subscriptions only (user agent `Semaphore-Android/…`), when a request pushed in the last 30 days is accepted, declined, cancelled, cleared by a block, or removed with either account. Remove the alert with this tag; `title` and `body` are empty. It may arrive more than once, and before its `FRIEND_REQUEST`: see below. | `friendshipId` |

A withdrawal can overtake the alert it ends, so a client remembers the friendship ids it has seen end (a `FRIEND_REQUEST_WITHDRAWN` push, or the `friendRequestAccepted`, `friendRequestDeclined` or `friendRequestCancelled` event) and drops an alert, push or `friendRequestNotify`, for one of them. An id is never reused.

The socket event `friendRequestNotify` is sent to the receiver's sessions for the same requests, whether or not a push is. The server sends neither if the receiver turned `friendRequestNotifications` off, for a second request between the same two people within 24 hours, or for a sender's eleventh and later requests within an hour.

## Generating a client

### Rust (progenitor)

Tested with `cargo-progenitor` 0.15.1, with nightly rustfmt. It generates one type per component, including the socket payloads, so a separate generator for events would only create a second `MessageDto`.

Progenitor rejects `multipart/form-data` request bodies, so strip them first, and write `POST /api/file-upload` by hand:

```bash
jq '(.paths[][] | select(.requestBody.content["multipart/form-data"]?)) |= del(.requestBody)' \
  backend/openapi.json > spec.json
RUSTUP_TOOLCHAIN=nightly cargo-progenitor progenitor -i spec.json -o out -n semclient -v 0.1.0
```

!!! warning "Unknown enum values"
    The generated enums are closed: an unknown `SpanType` fails to decode the **whole message**, which breaks rule 3. A Rust client has to handle this itself. Unknown fields are fine.

!!! warning "Fields missing on an older server"
    Progenitor makes every required field a plain, non-optional field, so a field added after the server you talk to was released fails the **whole response** (rule 4). A v0.9.0 server's `ChannelCapabilitiesDto`, for example, has no `pin`, `deleteAny` or `seeRemoved`. Generate against the oldest server you support as well, and make the required fields that it doesn't have optional.

    The native client does this with a **floor**: `native/contract/floor-openapi.json` is `backend/openapi.json` from the oldest supported release (pinned in `native/contract/FLOOR` by `native/scripts/pin-contract.sh --floor <tag>`; v0.16.0 today). `tools/gen-api` turns each required, non-nullable field that the floor's schema lacks into `Option<T>` with `#[serde(default)]`, and code that reads one falls back when it's `None`. The floor is the oldest server the apps still support, now 0.16.0: the desktop and Android apps need a server on 0.16.0 or newer. From now on it is moved up on purpose, never as a side effect, and never set below that release. Move it only to a released tag, and only when dropping support for the releases below it: the fields then become required again, and an older server fails to decode. Regenerate with `native/scripts/gen-api.sh` after moving it.

### Swift and Kotlin (openapi-generator)

Tested for generation only, with 7.17.0 and the `swift6` and `kotlin` generators. Pass `--additional-properties=enumUnknownDefaultCase=true` for rule 3.

!!! warning "Fields missing on an older server"
    Kotlin generates required nullable fields as `val replyTo: ReplyToPreviewDto?` with no default, so a field missing on a server older than the schema would probably fail to decode. Not yet tested.
