# Channel permissions

*Needs Semaphore Chat 0.15.0 or newer.*

A channel can be opened to some roles only, and each role can be allowed or denied single actions in it. In the new
design, open the channel's editor (the gear beside its name, or **Community settings > Channels**) and choose
**Permissions**. You need the *manage channel permissions* permission.

## Who can see a channel

| Channel | Who sees it |
|---|---|
| Not private | Every community member, except people with a role that is denied **View channel** and no role allowed it |
| Private | People added to it under **Private channels**, plus anyone with a role allowed **View channel** |

- Turn on **Private channel**, then tick **Roles that can see this channel**. A role you tick can read everything
  already posted, and so can anyone given that role later.
- Someone added by name still sees a private channel, even if one of their roles is denied it.
- Turning **Private channel** off shows the channel and its history to the whole community.
- The instance owner sees every channel.

The editor says who will see the channel before you save, and the privacy and permissions are saved together.

## Presets

**Normal**, **Read-only** and **Announcement** set who may post. Choosing one replaces the channel's other permission
settings, but leaves who can see the channel as it is.

## Advanced permissions

Pick `@everyone` or a role, then set each action to **Deny**, **Inherit** or **Allow**:

- **Inherit** leaves it to the person's community roles. For a role, the editor says what that comes to.
- A person's permissions start from their roles. `@everyone`'s settings apply next, then their roles' settings in the
  channel. If one of their roles allows what another denies, the allow wins.
- `@everyone` has no **View channel** setting: make the channel private instead.
- Voice channels also have the voice actions. Losing **Join** or **View channel** removes a person from the call.
  **Speak** and **Use soundboard** also decide whether someone's entrance sound plays when they join a voice channel.

## What you can't change

The editor disables these and says why:

- an action you don't have yourself;
- denying something to a role ranked at or above yours, or taking away an allow it depends on;
- a role above yours that already has a deny;
- who can see the channel, if you can't see it yourself.

A save that would hide the channel from you is blocked.
