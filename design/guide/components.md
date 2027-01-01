# Components

The kit is the app's own set of components. The web client and the native
client use the same names and the same options, so a screen built from the
kit looks and behaves the same in both.

Screens are built only from kit components. Do not make a one-off button,
field or label for a single screen. If you need something the kit does not
cover, do not improvise: follow [Extending the system](extending.md). The kit's provider supplies the colours and fonts to everything
inside it.

The live examples are the kit stories in `frontend/src/stories/kit/`. A story
id is the file name plus the export name, in lower-case words joined by
hyphens. The export `States` in `KitButton.stories.tsx` is `kit-button--states`.
The stories show each component in dark, light and tinted colour, and in its
states. Copy from them, not from a picture.

Sixty-six components exist so far: Text, Button, Icon, IconButton, PillButton (native kit only so far), KeyCap,
Tabs, Switch, Checkbox, RadioGroup, Slider, TrimTimeline (web kit only so far), TextField, SelectField, Avatar,
AvatarStack, MediaTile, SplitHandle (native kit only), VideoPreview, Viewfinder (Android kit only), Badge, Pill, Spinner, LinearProgress, SignalBars,
MediaLoading, LevelMeter, QrCode, Skeleton, Alert, LoadState,
Toast, TransferStack (native only), ListRow, ActionArea (web kit only so far), PickerGrid, Table, Menu, Popover, Tooltip, Dialog, ConfirmDialog, MediaViewer, Island,
Card, Sheet, Dock, DockDivider, DockItem, Stack, CallStack, CallFooter, PanelPane, and the chat pieces
MessageRow, MessageText, ListSeparator, ReactionChip, Composer, JumpToLatest,
UnreadBar, SeenLine, ChatPane, MessageQuote, AttachmentTile, LinkCard, TypingLine and SuggestionList.

The Android app's Compose kit (`native/android/kit`) has the pieces its first
screens need, with the same names and options in Compose's style (enums for
the variants, lambdas for the handlers, slots for `leading` and `trailing`):
Text, Button, Icon, IconButton, TextField, ListRow, Avatar (with the
`readableBackground` ink and the speaking ring), AvatarStack, Badge, Pill,
Skeleton, Spinner, Alert, Island, Card, Sheet (a bottom sheet that takes the
system Back while open), ProfileCover and Dock, DockDivider and DockItem, and in
`kit/chat` the chat pieces its conversation screens use (MessageRow,
ListSeparator, JumpToLatest, UnreadBar, SeenLine, TypingLine and the rest). They take the touch values in [Tokens and colour](tokens-and-colour.md)
("Touch density"). Their stories are in
`native/android/kit/src/test/.../stories/KitStories.kt` (ids `kit-text`,
`kit-button`, `kit-icon-button`, `kit-text-field`, `kit-list-row`,
`kit-avatar`, `kit-avatar-stack`, `kit-badge`, `kit-pill`, `kit-skeleton`,
`kit-spinner`, `kit-alert`, `kit-surfaces`, `kit-dock`, `kit-sheet` and the
sample screen `kit-sign-in`). The app's screens are in `native/android/screens`,
with stories in `ScreenStories.kt` (ids `screen-*`), and
`native/scripts/android-ui-review.sh` renders both.
On Android, Avatar shows initials only for now (pictures come with the
authenticated file fetch), and Button and IconButton leave out the web's
`aria-disabled`, `onUnavailablePress`, `current` and `hold`.

## Rules every component follows

- **Props are a closed list.** A component takes only the variants and sizes
  listed for it. There is no per-use styling: no custom colour, width or
  padding. If none of the listed options fits, the system needs extending.
- **Every interactive control has a label.** The label may be hidden from the
  eye (`labelHidden`, or the `label` of an icon button), but it is never
  missing. Screen readers and keyboard users depend on it.
- **Hover only on devices that hover.** A touch screen never shows a stuck
  hover. Pressed and keyboard focus always show.
- **Disabled takes a control out of the tab order** and dims it.
- **Loading is not disabled.** A busy control stays focusable and reachable by
  keyboard. It tells assistive technology that it is busy, and it ignores
  clicks and Enter. Use `loading` for work in progress. Use `disabled` only
  when the action is not available. If both are set, `disabled` wins: the
  control is disabled and shows no spinner.
- **Motion is small and optional.** Animations only fade or move, use the
  timing tokens, and stop for people who ask their system for reduced motion.
- **Colours and sizes come only from the tokens and palette roles** described
  in [Tokens and colour](tokens-and-colour.md).

## How a screen is built

The ground is the page. Islands float on the ground and hold everything: a
screen is a few islands and nothing outside them. Inside an island go rows,
cards, text and controls. Overlays float above everything, and they are the
only thing that does.

|Layer|What it is|Palette role|
|---|---|---|
|Ground|The page behind everything|`ground`|
|Island|A large rounded panel that floats on the ground|`surface`|
|Card|A soft block inside an island|`fill`|
|Overlay|A Dialog, a Sheet or another floating panel|`surface`, with a border and a shadow|

The gap between islands belongs to the layout, not to the island. See
[Tokens and colour](tokens-and-colour.md) for the palette roles. The layout
templates that arrange islands into a screen are in [Layouts](layouts.md).

Kit pieces know which layer they sit on and adjust their own colours, so a
designer never picks a different colour for a button because it is on a card.
A soft Button on the ground or an island is `fill`; on a Card (itself `fill`)
it is `surface`; inside a Dialog opened from that Card it is `fill` again,
because an overlay panel is its own layer. A selected ListRow is the accent
layer, and the pieces in it switch to the colours that read on the accent.

## Text

All words on a screen that are not inside another component. It sets the type
style and the colour role of the words.

**Use it when** you show a title, a name, body copy, a small note or a tag.

**Do not use it when** the words are the label of a control. Pass them to that
control as its label. Do not use it to make a link or a button. Use a Button
with the `text` variant.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`variant`|`title`, `section`, `name`, `body`, `bodyStrong`, `meta`, `small`, `tag`, `digits` (Android today)|`body`|The type style. The sizes are in the Tokens and colour chapter.|
|`tone`|`default`, `secondary`, `dim`, `accent`, `positive` (web), `danger`|`default`|The colour role of the words.|
|`as`|`span`, `p`, `div`, `label`, `h1` to `h6`|none|The page element, for structure. It does not change the look.|
|`truncate`|true, false|false|Cuts long text to one line with an ellipsis.|
|`preserveSpaces`|true, false|false|Web. Shows runs of spaces as they are (a name to be typed back); lines still wrap. GPUI and Compose text does already.|

Stories: `kit-text--variants`, `kit-text--tones`, `kit-text--truncated`,
`kit-text--variants-light`, `kit-text--tones-tinted`.

## Button

A control with a text label that starts an action.

**Use it when** the user does something: save, send, join, delete.

**Do not use it when** the control shows only an icon. Use IconButton. Do not
use it to switch between views or modes. Use Tabs. Do not use it to turn a
setting on or off. Use Switch.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`variant`|`primary`, `soft`, `ghost`, `positive`, `danger`, `quietDanger`, `text`|`soft`|How loud the button is. See the guide below.|
|`size`|`sm`, `md`, `lg`|`md`|The size of the button.|
|`startIcon`|an icon|none|An icon before the label.|
|`flush`|true, false|false|A `text` button on its own line under some text: its words start where that text starts, and its hover fill reaches out to the side. Web kit only so far.|
|`fullWidth`|true, false|false|Stretches the button to the width of its space.|
|`wrap`|true, false|false|Lets a label too long for one line, or at a large font size, take a second one; the button grows with it. Android only so far.|
|`loading`|true, false|false|The button is busy. See the rules above.|
|`disabled`|true, false|false|The action is not available.|
|`aria-disabled`|true, false|false|Not available right now, but still focusable: it reads as unavailable, looks dimmed and ignores clicks. Use it when focus may already sit on the button (Cancel while a ConfirmDialog works).|
|`tip`|text|none|A tooltip, for a button that shows only an icon or emoji: as IconButton's, but not while `disabled`. Web kit only so far.|
|`type`|`button`, `submit`|`button`|Use `submit` for the button that sends a form.|

A small button (`sm`) keeps its look but, on a touch screen (a coarse
pointer), its hit area reaches `control.md`. An Alert's actions reach the touch
minimum, `layout.touchTarget`. Web kit only so far.

### Which variant

- `primary`: the one main action on a surface. Use one per surface.
- `soft`: ordinary actions.
- `ghost`: low-emphasis actions in toolbars and rows.
- `positive`: accepting something that is happening now, such as answering a
  call: Answer in the full-screen ring, Join in the card or banner of a ring.
  Green in every theme, so it stays apart from Decline when the accent is red.
  Do not use it for saving, confirming or joining something that is not ringing
  you: that is `primary`. The desktop client's ring draws it as a round icon
  button.
- `danger`: a destructive action that is the main action of a confirmation.
- `quietDanger`: a destructive action that sits among other actions.
- `text`: an inline action that reads like a link.

Stories: `kit-button--variants`, `kit-button--states`,
`kit-button--long-label`, `kit-button--focused`,
`kit-button--focused-ghost`, `kit-button--focused-danger`,
`kit-button--focused-positive`, `kit-button--positive-fire-truck`,
`kit-button--positive-cherry-cola`, `kit-button--positive-pine`,
`kit-button--variants-light`, `kit-button--variants-tinted`.

## Icon

A small picture from the app's icon set. It is for looking at, not pressing.

**Use it when** an icon sits beside text or on its own as a plain symbol.

**Do not use it when** the user can press it. Use IconButton. Do not draw an
icon that is not in the set. Ask for it to be added.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`name`|a name from the icon set|none (required)|Which icon.|
|`size`|`xs`, `sm`, `md`, `lg`, `xl`|`md`|14, 16, 18, 20 or 24 pixels.|
|`tone`|`inherit`, `default`, `secondary`, `dim`, `accent`, `danger`, `positive`, `warning`|`inherit`|The colour role. `inherit` takes the colour of the text around it.|
|`label`|text|none|Names the icon. Give one when the icon alone carries meaning. Without one it is decoration. On the web it is also the icon's tooltip.|
|`tip`|text|the label|A tooltip for a meaningful icon that is named some other way (hidden text, the row). Web kit only so far.|

Stories: `kit-icon--all`, `kit-icon--sizes`, `kit-icon--tones`,
`kit-icon--all-light`.

## PillButton

A small clickable pill: the height and type of a small Pill, as a control. Native kit only so far (the web's small toggles are IconButtons); the web follow-up is to add it there with the same options.

**Use it when** a tag in a dense row is also an action or a toggle: the Live pill that starts watching a screen share in a voice room's row, and the camera toggle beside it.

**Do not use it when** the pill only shows a status. Use Pill. Do not use it for a main action. Use Button, or IconButton for an icon in a toolbar.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`name`|text|none (required)|The accessible name, and an icon-only pill's tooltip. Say what a press does, and change it with the state ("Watch Ann's screen", "Stop watching Ann's screen").|
|`tip`|text|none|Words for the tooltip. Give one to a pill with a word when the word does not say what a press does.|
|`text`|text|none|The visible word. Without it the pill is an icon-only round toggle, as high as a small Pill.|
|`icon`|a name from the icon set|none|An icon before the word, at the Pill's small icon size.|
|`tone`|`neutral`, `danger`|`neutral`|The colour of the pill, as the Pill's.|
|`pressed`|true, false|false|A toggle that is on: it fills (danger, or the accent for neutral), with the eye or the icon to say so without colour alone.|

At rest it looks exactly like the Pill of its tone. Hover and pressed tint it as every button; keyboard focus draws the focus ring.

Stories: `kit-pill-button-states`, `kit-pill-button-states-light`, `kit-pill-button-focused` (native).

## IconButton

A button that shows only an icon.

**Use it when** the action is well known from its icon and space is tight,
such as a toolbar or a row of actions.

**Do not use it when** the action needs words to be understood. Use Button.

On a touch screen (a coarse pointer) the web's `sm` and `md` buttons keep their
look and take a press over `layout.touchTarget` (44) each way. Two of them side
by side need room for both areas: twice the reach, 12 between two `sm` and 4
between two `md`, 8 between one of each. ListRow's and Table's slots leave it;
a screen that lines buttons up itself uses a `Stack` gap that does.

Rows are stacked with little or nothing between them, so in a ListRow's
`trailing` and `hoverTrailing` slots the area goes up and down only as far as
the row does: the edge of a button you can see is always its own. A `md` row
with a control in `trailing` is `layout.touchTarget` high on a touch screen; a
`sm` row (a channel) keeps its height, and a small button in it takes presses
over 32 up and down.

It always needs a `label`. The label is not drawn. It names the button for
screen readers, so write it to read well as a tooltip too: sentence case, what a
press does.

**Tooltip.** Every IconButton shows its label as a [Tooltip](#tooltip)
(web: hover and keyboard focus; native: hover), also while disabled,
`aria-disabled` or loading. The tooltip leaves out ", current" and the badge's
words. `tip` puts other words there (why it is off, a shorter name). While the
menu or panel the button opened is showing, there is no tooltip (web:
`aria-expanded`; native: `popupOpen`). Never wrap an IconButton in a second
tooltip.
On the web, Escape closes this tooltip and carries on (one press still closes the
dialog or panel underneath), and a `tip` that differs from the name describes the
button all the time. On the web a press also puts the
tooltip away, and focus the app moves itself (a dialog's first control, focus
coming back after Escape) does not open it: only Tab, the arrows, Home and End
do.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`icon`|a name from the icon set|none (required)|Which icon.|
|`label`|text|none (required)|The accessible name, and the tooltip.|
|`tip`|text|the label|Words for the tooltip in place of the label.|
|`variant`|`ghost`, `soft`, `primary`, `danger`|`ghost`|The same looks as the Button variants of those names.|
|`size`|`sm`, `md`, `lg`|`md`|The size of the button.|
|`selected`|true, false|not set|Marks a toggle as on. It fills the button and gives the icon the accent colour.|
|`popupOpen`|true, false|false|The menu or panel it opens is showing: no tooltip. Native only: the web reads `aria-expanded`.|
|`loading`|true, false|false|The button is busy. See the rules above.|
|`disabled`|true, false|false|The action is not available.|
|`hoverReplaces`|true, false|false|`hoverTrailing` takes `trailing`'s place while it shows, in the same room (the inbox's Dismiss over a mention's time), instead of keeping room of its own beside it. The hidden controls take no press, and a tap that reveals them on a screen with a mouse and touch does not press them. Without hover (touch) both show. Stories: `kit-list-row--hover-replaces`, `kit-list-row--hover-replaces-light`. Web kit only so far.|
|`focus`|`rowFocus(id)` from `useListFocus`|none|Joins a keyboard list: today the Dock's. The button is then one stop of the list's single Tab stop. A disabled button ignores it. See [Dock](#dock).|
|`aria-disabled`|true, false|false|Not available right now, but still a Tab stop with its name, as Button's: it reads as unavailable, looks dimmed, and a press does not run `onClick` or start a `hold`. Use it when the user must be able to find out why (the call bar's mic while a moderator has muted you), and say why with `onUnavailablePress` and a visible line. `disabled` and `loading` win over it. Web kit only so far.|
|`onUnavailablePress`|a function|none|Called instead of `onClick` when an `aria-disabled` button is pressed (a click, Enter or Space): say why it cannot act, with `useAnnounce`. Web kit only so far.|
|`badge`|a number|none|A count over the button's corner, the same danger Badge a DockItem shows (the Dock's Inbox). 0, or a number that is not finite, shows nothing. The count is added to the name: "Inbox, 9 unread".|
|`badgeMeaning`|`unread`, `mentions`|`unread`|What `badge` counts, in the name: "9 unread", or "1 mention" / "2 mentions".|
|`current`|true, false|false|The place you are in, for an item on the Dock: the accent ring a current DockItem has (a surface gap, then the accent), ", current" in the name before the count, and `aria-current="page"`. Not a toggle: use `selected` for that. With keyboard focus the focus ring moves outside the current ring (its usual offset, past the ring), so the two never overlap. Web kit only so far.|
|`hold`|`{ onStart, onEnd }`|none|Makes it a press-and-hold control (hold to talk). See below.|
|`transmitting`|true, false|false|Your voice is going out: a ring in the positive colour around the button. For a call's mic button. Native kit only so far (the web's call bar draws its own).|

**Press and hold.** With `hold` the button is held, not clicked: `onStart` runs
when a finger, pen or the main mouse button goes down on it, and `onEnd` runs
exactly once when that hold ends. The pointer is captured, so sliding off the
button keeps the hold, and lifting it anywhere ends it. Only the pointer that
started the hold ends it: a second finger tapping the button neither starts
another hold nor ends this one. The hold also ends when
the pointer is cancelled (a call, the system taking the gesture), when capture
is lost, when the button becomes disabled or stops being a hold control, and
when it unmounts, so nothing is left held with no finger on it. The button does
not scroll the page, select text or open the long-press menu. It has no pressed
state of its own: show a hold that is running with `variant` (the call bar uses
`primary` while it transmits). Keys do not hold it. Use it only where holding is
the action (hold to talk); for anything else use a plain button.

Web kit only so far; the native kit has not caught up (see
[Extending the system](extending.md#the-native-kit-is-catching-up)).

Stories: `kit-icon-button--variants`, `kit-icon-button--states`,
`kit-icon-button--focused`, `kit-icon-button--variants-light`,
`kit-icon-button--variants-tinted`, `kit-icon-button--badge-and-current`,
`kit-icon-button--badge-and-current-light`, `kit-icon-button--badge-and-current-tinted`,
`kit-icon-button--current-focused`, `kit-icon-button--current-focused-light`,
`kit-icon-button--current-focused-tinted`, `kit-icon-button--hold`,
`kit-icon-button--hold-light`, `kit-icon-button--unavailable`,
`kit-icon-button--unavailable-light`.

## InfoMark

A small icon mark that stands for one sentence: the sentence is its name and its tooltip, and a press shows it in a
popover, so it can be read on touch.

- Use it when a person or a row has a standing fact to mark and no room for the words ("Mike's replay includes
  voices").
- Do not use it for an action (that is an IconButton), for a fact that needs no words on touch (a labelled Icon), or
  inside another button (say the sentence in that button's name).

```tsx
<InfoMark icon="History" label="Mike's replay includes voices" />
```

Web only so far.

## KeyCap

A small key shape that shows one keyboard key, such as a shortcut hint.

**Use it when** you tell the user which key to press.

**Do not use it when** the text is not a key. Use Text.

It takes one string as its content and has no options.

Stories: `kit-key-cap--keys`, `kit-key-cap--keys-light`.

## Tabs

A row of choices where exactly one is selected.

**Use it when** the user picks one of a few views or options, and the choice
stays visible.

**Do not use it when** the choice is a setting to turn on or off (use Switch),
one option out of a form that needs descriptions (use RadioGroup), or a long
list of options (use SelectField).

Each tab has an `id`, a `label`, and optionally a `count`, `disabled` and
`panelId`. The `label` prop names the whole row for screen readers. A tab with a
count is named "Mentions, 3" for screen readers; the eye sees the label and the
count as they are drawn. Clicking the tab that is already selected does nothing.

To link a tab to the panel it controls, give the tab a `panelId` (it becomes
`aria-controls`) and label the panel by the tab: every tab gets the id
`<list id>-tab-<tab id>`, and `tabElementId(listId, tabId)` returns it. Pass
your own `id` to Tabs so the screen can build the panel's `aria-labelledby`
with that helper. Without an `id`, Tabs makes one of its own, and the tab ids
are still unique on the page.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`variant`|`underline`, `segmented`|`underline`|The look. See below.|
|`fullWidth`|true, false|false|Spreads the tabs across the width of their space.|
|`value`|a tab id|none (required)|The selected tab.|
|`id`|text|made for you|The id of the row. Also the start of every tab's id.|

A row that is wider than its space scrolls inside it, with a thin scrollbar,
and starts scrolled so the selected tab is visible, also when `value` changes
from outside. Tabs takes no `ref`.

Keys come from the list focus pattern ([Behaviour](behaviour.md#list-focus)):
the row is one Tab stop (the selected tab), Left and Right and also Up and Down
move to the next or previous tab and select it, wrapping round, Home and End go
to the ends, and disabled tabs are skipped. There is no typeahead. When focus
comes back to the row, it lands on the selected tab, also if `value` changed
while focus was elsewhere. Tabbing in never changes the tab, and a tab is
chosen on click, not when the pointer goes down.

### Underline or segmented

- `underline`: switch between views of a page, such as the sections of a
  settings screen.
- `segmented`: filter or switch mode within one view. Keep it to a few short
  options.

Stories: `kit-tabs--underline`, `kit-tabs--segmented`,
`kit-tabs--with-counts`, `kit-tabs--overflow`, `kit-tabs--last-tab-selected`,
`kit-tabs--segmented-focused`, `kit-tabs--segmented-focused-light`,
`kit-tabs--segmented-light`, `kit-tabs--segmented-tinted`.

## Switch

A control that turns one setting on or off at once.

**Use it when** the change takes effect immediately, such as muting a sound.

**Do not use it when** the choice is part of a form that is saved later, or
when the user may choose several items from a list. Use Checkbox.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`checked`|true, false|none (required)|On or off.|
|`label`|text|none (required)|The name of the setting.|
|`description`|text|none|A line of help under the label.|
|`labelHidden`|true, false|false|Hides the text from the eye. It still names the switch.|
|`disabled`|true, false|false|The setting is not available.|

Stories: `kit-switch--states`, `kit-switch--focused`,
`kit-switch--long-label`, `kit-switch--switch-light`,
`kit-switch--switch-tinted`.

## Checkbox

A box the user ticks to include or exclude an item.

**Use it when** the user picks any number of items from a list, or agrees to
something in a form.

**Do not use it when** the change takes effect at once (use Switch) or when
exactly one option must be chosen (use RadioGroup).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`checked`|true, false|none (required)|Ticked or not.|
|`indeterminate`|true, false|false|Shows a dash (the Minus icon) for a parent whose children are only partly ticked. The dash stays for as long as you pass `true`, also after a click: your `onChange` decides what happens next.|
|`label`|text|none (required)|The name of the choice.|
|`description`|text|none|A line of help under the label.|
|`labelHidden`|true, false|false|Hides the text from the eye. It still names the checkbox.|
|`disabled`|true, false|false|The choice is not available.|

Stories: `kit-checkbox--states`, `kit-checkbox--focused`,
`kit-checkbox--long-label`, `kit-checkbox--checkbox-light`,
`kit-checkbox--checkbox-tinted`.

## RadioGroup

A set of options where exactly one is chosen.

**Use it when** there are a few options and the user should see them all at
once, perhaps each with a description.

**Do not use it when** there are many options (use SelectField), when the
options are views of a page or a filter (use Tabs), or when the choice is a
single on or off (use Switch or Checkbox).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the group. Shown above the options unless `labelHidden`.|
|`labelHidden`|true, false|false|Hides the group label from the eye. It still names the group.|
|`options`|a list of `value`, `label`, and optionally `description` and `disabled`|none (required)|The choices.|
|`orientation`|`vertical`, `horizontal`|`vertical`|How the options are laid out.|
|`appearance`|`list`, `tiles`|`list`|`tiles`: boxes in a row (two across on a phone), each label over its description, the chosen one filled. For a few short choices compared side by side, such as how much to capture; not for long labels. Web kit only so far: the desktop dialog draws its own ([#1778](https://github.com/semaphore-chat/semaphore-chat/issues/1778)).|
|`disabled`|true, false|false|The whole group is not available.|

Stories: `kit-radio-group--states`, `kit-radio-group--focused`,
`kit-radio-group--long-label`, `kit-radio-group--radio-group-light`,
`kit-radio-group--radio-group-tinted`, `kit-radio-group--tiles`.

## TriState

Deny, inherit or allow: one permission's setting, as three joined segments with a cross, a dash and a check.

**Use it when** a setting can also be left to what is set elsewhere, as a channel's permission for a role.

**Do not use it when** the choice is on or off (use Switch or Checkbox), or three options of any other kind
(use RadioGroup, or Tabs for a view or a filter).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the control. Shown beside the segments unless `labelHidden`.|
|`labelHidden`|true, false|false|Hides the label, description and hint from the eye. They still name and describe it.|
|`description`|text|none|What the setting does.|
|`hint`|text|none|What Inherit comes to here, such as "Inherit: allowed".|
|`value`|`deny`, `inherit`, `allow`|none (required)|The chosen segment.|
|`blocked`|a list of `deny`, `allow`|empty|Segments that take focus but cannot be chosen.|
|`reason`|text|none|Why segments are blocked, or why the control is disabled.|
|`disabled`|true, false|false|The whole control is read-only.|

It is a radio group: one Tab stop, and the arrows move and select. The arrows also reach a blocked segment, to
hear why, and leave the value as it was. The segment names are "Deny", "Inherit" and "Allow". The chosen one is
filled (danger, a neutral grey or positive), so it does not rest on colour.

A blocked segment says why on hover and keyboard focus (a tooltip), and under the control once it is pressed or
touched. A disabled control shows its reason all the time. On a touch screen each segment is at least
`control.lg` on the web and `control.md` of the touch density on Android. In a narrow space the segments go
under the text. The Android control has no tooltips and no arrow-key handling of its own.

Stories: `kit-tri-state--states`, `kit-tri-state--dense`, `kit-tri-state--long-label`,
`kit-tri-state--focused`, `kit-tri-state--asked`, `kit-tri-state--tri-state-light`,
`kit-tri-state--tri-state-tinted`.

## Slider

A control for choosing a number in a range by dragging.

**Use it when** the exact number matters less than the feel, such as a
volume.

**Do not use it when** the user must type an exact value. Number entry will be
its own component; TextField takes text only.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the slider. Shown above it unless `labelHidden`.|
|`min`, `max`|numbers|0 and 100|The ends of the range.|
|`step`|a number|1|The size of one step. Values snap to the grid of steps counted from `min`, so a step of 0.1 gives 0.3 and not 0.30000000000000004.|
|`formatValue`|a function from number to text|none|Turns the value into the text shown beside the label, for example "80%". It is also what screen readers read.|
|`labelHidden`|true, false|false|Hides the label row from the eye. It still names the slider.|
|`disabled`|true, false|false|The slider is not available.|
|`ref`|a ref to an input element|none|Reaches the slider's input, so a form can focus it.|

The label uses the same style as the labels of fields.

Stories: `kit-slider--states`, `kit-slider--focused`,
`kit-slider--focused-at-min`, `kit-slider--focused-at-max`,
`kit-slider--formatted`, `kit-slider--long-label`,
`kit-slider--slider-light`, `kit-slider--slider-tinted`.

## TrimTimeline

A start and an end handle over one bar with a time ruler, the selection between
them, and "Start", "Duration" and "End" under it.

**Use it when** the user cuts a stretch out of a recording.

**Do not use it when** one number is chosen (use Slider).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`max`|whole seconds|none (required)|The recording's length.|
|`start`, `end`|whole seconds|none (required)|The selection, at least a second long.|
|`onStartChange`, `onEndChange`|functions|none (required)|A handle moved.|
|`onSeek`|a function|none|A press away from the handles seeks the preview. Without it the press moves the nearer handle there.|
|`playhead`|seconds|none|The preview's position, drawn as a line.|
|`formatValue`|a function from seconds to text|none (required)|The ruler, the times and what each handle is read as.|
|`hint`|text|none|A line under the times.|

The handles are sliders named "Trim start time" and "Trim end time": arrows
move 1 s (Shift or Page Up and Down: 10 s), Home and End go as far as the
handle can. The ruler labels every 30 s, every minute past 5 minutes, fewer on
a phone or wherever the labels would not fit. A finger takes a handle from 22 px
away and the drag does not scroll.

Web kit only so far. The desktop client's capture dialog has its own trimmer,
in `replay/trim/`, which works differently and is not part of the kit
([#1778](https://github.com/semaphore-chat/semaphore-chat/issues/1778)): the
picture, a "Last" row (30 s, 1 min, 5 min), a timeline that zooms, with two ends
and a playhead, "Start here", "Play" and "End here", and the clip's length.
Dragging the picture, the timeline or the position bar only looks around; only
an end changes the clip. Its rules and geometry are in
`semaphore_core::trimmer`, and its stories are `replay-trim-*` and
`replay-capture*`.

Stories: `kit--trim-timeline--states`, `kit--trim-timeline--trim-timeline-light`,
`kit--trim-timeline--trim-timeline-tinted`, `kit--trim-timeline--narrow`.

## TextField

A field where the user types text, on one line or on several.

**Use it when** the user enters a name, a message, a search, a password or any
free text.

**Do not use it when** the answer is one of a fixed list. Use SelectField or
RadioGroup.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the field. Shown above it unless `labelHidden`.|
|`placeholder`|text|none|A hint inside the empty field. It does not replace the label.|
|`helper`|text|none|A line of help under the field.|
|`error`|text|none|An error message. It marks the field invalid and replaces the helper.|
|`describedBy`|an element's id|none|Text elsewhere on the screen that describes the field, read with the helper or error. Web only.|
|`required`|true, false|false|Marks the field as required.|
|`disabled`|true, false|false|The field is not available.|
|`labelHidden`|true, false|false|Hides the label from the eye. It still names the field.|
|`shape`|`field`, `round`|`field`|`field` is the standard shape. `round` is the fully rounded shape.|
|`type`|`text`, `password`, `email`, `search`, `url`, `time`|`text`|The kind of text. `time` is the browser's own time entry (`HH:MM`), as for Do Not Disturb's hours. Numbers have no type here: number entry will be its own component. Android also has `code`: the letters of a sign-in code, typed in capitals in the `title` style, with no suggestions, keyboard learning or autofill, and shown in two groups of four with a dash the field draws itself. A letter it drops leaves the cursor where it was. The web and desktop kits do not have it yet. Android also has `secret`: a long key the user must read while typing, shown as typed, with no suggestions, autocorrect, keyboard learning or autofill.|
|`multiline`, `rows`|true, false; a number|false|Makes the field several lines tall.|
|`startIcon`|a name from the icon set|none|An icon at the start of the field.|

A multiline field without `rows` starts three rows tall and grows with its
text; one with `rows={1}` is as tall as a single-line field. The error message
is not a live region: an error that appears after a submit is read out when the
field gets focus again, not when it appears. Move focus to the first invalid
field after a failed submit.

**Enter submits.** In a single-line field inside a form, a plain Enter does what
the form's own button does, so a click and Enter meet the same busy check. Shift+Enter
and Ctrl/Cmd+Enter do not submit, and neither does Enter while an input method is
composing text. (The web gets this from its `<form>`; the native kit has
`submit_on_enter`.)

Stories: `kit-text-field--states`, `kit-text-field--shapes`,
`kit-text-field--multiline`, `kit-text-field--narrow`,
`kit-text-field--states-light`, `kit-text-field--states-tinted`.

## PasswordField

A TextField for a password, with a button at its end that shows or hides the text.

**Use it when** a password is typed or chosen: signing in, registering, setting
or resetting a password.

**Do not use it when** the text is not a secret (use TextField), or for a
one-time code (a TextField).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the field. Shown above it.|
|`helper`|text|none|A line of help under the field.|
|`error`|text (web, Android); true, false (desktop, with `helper` as the message)|none|Marks the field invalid and shows the message in place of the helper.|
|`required`|true, false|false|Marks the field as required.|
|`disabled`|true, false|false|The field and its button are not available.|
|`visible`|true, false|the field's own state, hidden|Whether the text shows. Pass it to show a password a dialog generated.|
|`onVisibilityChange`|a function|none|Called with the new value when the button is pressed (desktop `on_visibility`, Android `onVisibleChange`).|
|`autoComplete`|`current-password`, `new-password`|none (required on the web)|Which password a manager may fill: the one being entered, or a new one. On Android `contentType` says the same.|

The button is named "Show password" in both states and is a pressed button
(`aria-pressed`, selected on Android): its icon is an eye that is struck through
while the text shows. Pressing it keeps the text, the caret and the focus
where they were. The web hides the text again on a submit, so a password that
was shown is never left on screen after signing in.

Stories: on the web `kit-password-field--empty`, `--filled-hidden`, `--shown`,
`--error`, `--disabled` and the light ones; on desktop and Android
`kit-password-field` (hidden, shown, error, disabled, on a card), and
`kit-password-field-light` on desktop.

## ColourField

A colour: a row of ready-made swatches, then a hex field for any other colour.

**Use it when** the user picks a colour that can be anything, with a few good
choices offered first: the base colour in Settings > Appearance, a role's name
colour in the role editor.

**Do not use it when** the choice is one of a fixed few with names (use
RadioGroup), or the colour is a person's (people colours are derived, never
picked).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the group. Shown above it unless `labelHidden`; the hex field is "`label` (hex)".|
|`value`|`#rrggbb`, any case; also none (`null` on the web) with `noneLabel`|none (required)|The colour.|
|`onChange`|a function|none (required)|Called with a lower-case `#rrggbb`: a swatch, or a valid hex typed in the field. With `noneLabel`, also with none.|
|`noneLabel`|text|none|Adds one more radio after the swatches, a struck circle, for no colour ("No color"). Emptying the hex field chooses it too.|
|`onInvalidChange`|a function|none|Web and Android. Called when the hex field starts or stops holding text that is not a colour, so a form can hold its save. Desktop: `ColourField::is_invalid`.|
|`swatches`|a list of `value` (`#rrggbb`) and `label`|none (required)|The ready-made colours. `label` names each swatch for screen readers and as its tooltip.|
|`helper`|text|none|A line of help under the hex field.|
|`disabled`|true, false|false|Nothing can change it.|
|`onPreview`|a function|none|Web only so far. Adds a ColourPicker at the end of the hex field, named "`label` picker". Called with each color passed over while it is dragged and with none when that ends: draw it without saving. `onChange` gets the settled color once.|
|`labelHidden`|true, false|false|Hides the label from the eye (a heading above already says it). It still names the group.|

On a touch screen (a coarse pointer) each swatch takes a press over
`layout.touchTarget`; it is drawn no bigger.

The swatches are native radios, so the arrows move between them and only the
chosen one is a Tab stop. The chosen swatch has a ring of the text colour with a
gap, and a check in whichever of black or white reads on it. The hex field keeps
what is typed until it is a colour (`#rgb` or `#rrggbb`, the `#` optional), then
calls `onChange`; until then it says "Enter a color like #8e75ff." An empty
field is not an error. A value from outside (a swatch, a reset) replaces the
text. `parseHex` (from the kit) is the same parsing for other code.

**Desktop.** `kit::ColourField` is an entity (`ColourField::new(..).none_label(..).helper(..)`)
that emits `ColourFieldEvent::Changed`; `set_value` puts in a value from outside and `reset`
also drops whatever is typed. A form saves `typed_value`: the text counts before Enter or a blur
has taken it.

**Android.** `value` is a colour or none, and the swatches are 48 dp targets. Its stories are
`kit-colour-field` (preset, none, custom, invalid, disabled). Beside it, `NameColourPreview`
draws a name in a colour on the dark and light themes, and `ColourDot` marks a role in a list
(`kit-role-colour`).

Stories: `kit-colour-field--default`, `kit-colour-field--custom`,
`kit-colour-field--disabled`, `kit-colour-field--narrow`,
`kit-colour-field--light`, `kit-colour-field--tinted`,
`kit-colour-field--none`, `kit-colour-field--picker`,
`kit-colour-field--picker-narrow-light`. Desktop also `--invalid`.

## ColourPicker

The browser's own color picker (`input type="color"`) behind a round swatch of
the current color, with the tooltip "Pick a color". Web only so far; the desktop
and Android kits follow.

**Use it when** a color that can be anything is worth finding by eye. It is
normally part of a ColourField (`onPreview`), beside the hex field.

**Do not use it when** the choice is one of a fixed few (RadioGroup, or a
ColourField's swatches alone), or alone where someone must be able to type the
color.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|The accessible name.|
|`value`|`#rrggbb`|none (required)|The color the swatch shows.|
|`onPreview`|a function|none|Each color passed over while picking, then none once the choice is made.|
|`onChange`|a function|none (required)|Called once with the color the picker rested on for 600 ms, or had when it lost focus or went away. Not called when that is the color it started on.|
|`disabled`|true, false|false|Nothing can change it.|

On a touch screen it takes a press over `layout.touchTarget`. Stories:
`kit-colour-field--picker`, `kit-colour-field--picker-narrow-light`.

## ThemeGrid

A grid of looks to pick one of: each tile is a small drawing of the app (frame,
two islands, accent bar, lines of text, composer) in the look's own colors, with
its name below. Web only so far; the desktop and Android kits follow.

**Use it when** the user picks a whole look: the themes in Settings > Appearance.

**Do not use it when** the choice is one color (ColourField) or a few named
options (RadioGroup).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the radio group. Say it in a heading too: it is not drawn.|
|`value`|an option's `value` or none (`null` on the web)|none (required)|The picked tile.|
|`onChange`|a function|none (required)|Called with the picked option's `value`.|
|`options`|a list of `value`, `name`, `line`, `highContrast` and `palette`|none (required)|The tiles. A tile reads its name, then its line, then "High contrast." where it applies.|

Tiles are native radios, so the arrows move and pick. A grid has at least three
columns, and tiles of 132 px or more where there is room. The picked tile has a
2 px ring in `text` with a gap, a check and a heavier name: never color alone.
Stories: `kit-theme-grid--dark`, `--light`, `--none-picked`.

## ThemeGrid

The named themes and the custom look as tiles, one radio group named "Dark themes" or "Light
themes". A tile is a small drawing of the app in that theme's colors (frame, two islands, accent
bar, text lines, composer) with the name under it; it reads name, then the theme's line, then
"High contrast" where it applies. The chosen tile has a 2 px ring in `text` with a gap, and a
check on its drawing: never color alone. Tiles wrap; arrows move and choose.

**Desktop.** `kit::ThemeGrid` with a `ThemeTile` for each choice. Stories:
`settings-appearance-themes*`.

**Android.** `ThemeGrid` with a `ThemeOption` for each choice: equal-width tiles,
three in a row on a phone (two with a large font), more on a tablet or an
unfolded phone. The whole tile is the touch target. Stories: `kit-theme-grid-*`,
`settings-appearance-themes*`.

## PictureField

A profile's or a community's picture or banner: how it looks now, Upload (or
Change) and Remove.

**Use it when** the user sets one of their own pictures or a community's: the
avatar and banner in Settings > Profile, a community's picture and banner in its
Overview.

**Do not use it when** the file is a message attachment, a custom emoji or a
sound: those have their own lists and limits.

It takes JPEG, PNG, GIF and WebP. A still picture can be up to 25 MB, as the
crop shrinks it; the file handed over (a moving one as picked) must be within
`maxBytes`. It says why it refuses another file. It changes nothing itself: the owner keeps the draft and uploads it. Web
only for now; the native counterpart is a follow-up.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the field.|
|`noun`|text|none (required)|What the buttons call it: "Upload `noun`", "Change `noun`", "Remove `noun`".|
|`helper`|text|none|A line under the label.|
|`shape`|`round`, `rounded`, `banner`|none (required)|A person's picture, a community's, or a 3:1 banner.|
|`picture`|an address, a `File`, none|none (required)|What shows now. A `File` is shown through an address the field makes and releases.|
|`hasPicture`|true, false|none (required)|There is a picture, even while its address loads.|
|`name`|text|none (required)|For the letters while there is no picture.|
|`maxBytes`|a number|none (required)|The most the server takes for this picture.|
|`preview`|true, false|true|False where the screen already shows the picture.|
|`onPick`|a function|none (required)|A file that passed the checks.|
|`onRemove`|a function|none (required)|Remove was pressed.|
|`busy`|true, false|false|This picture is uploading.|
|`disabled`|true, false|false|Nothing can change it.|

A picked picture is cropped first (PictureCrop). A moving GIF, WebP or PNG is
taken as it is, and a picture the browser can't decode says so in the field.

Stories: `kit-picture-field--fields`, `kit-picture-field--fields-light`,
`kit-picture-field--fields-tinted`, `kit-picture-field--pick`,
`kit-picture-field--cannot-open`, `kit-picture-field--no-preview`.

## PictureCrop

The crop step of a PictureField: a Sheet (a bottom sheet on phones) with the
picture under a frame in the shape it will show in. Screens do not use it on
their own.

**Use it when** a PictureField's pick is a still picture: it opens by itself.

**Do not use it when** the file is uploaded as it is (attachments, emoji) or
moves (cropping on a canvas would freeze it).

Drag to move; zoom with the slider (up to 400%), the wheel or a pinch. The
picture takes focus: the arrows move it (Shift: further) and `+` and `-` zoom.
Reset puts it back, Cancel takes nothing, Apply saves what the frame shows.
The hint names touch on a touch device, mouse and keys elsewhere. The frame is
capped by the window's height, so nothing needs scrolling on a small phone; in
a low window the slider goes beside it. The three actions keep one row on phones
(Sheet's `inlineActions`).

|Shape|Frame|Saved at most|
|---|---|---|
|`round`|circle|1024 × 1024|
|`rounded`|rounded square|1024 × 1024|
|`banner`|3:1|1500 × 500|

A picture is never scaled up. JPEG stays JPEG, PNG and WebP keep their type
and transparency, a still GIF becomes a PNG. EXIF orientation is applied. Web
only for now; the native counterpart is a follow-up.

Stories: `kit-picture-field--crop-avatar`,
`kit-picture-field--crop-avatar-light`,
`kit-picture-field--crop-community-picture`, `kit-picture-field--crop-banner`,
`kit-picture-field--crop-banner-light`, `kit-picture-field--crop-zoomed`,
`kit-picture-field--crop-phone-small`,
`kit-picture-field--crop-banner-phone-small`,
`kit-picture-field--crop-phone-landscape`,
`kit-picture-field--crop-banner-phone-landscape`.

## ColourDot

The mark of a role's colour, beside the role's name or in an icon's place in a
list row.

**Use it when** a row stands for a role that has a colour.

**Do not use it when** the dot would be the only sign of something: the role's
name goes beside it. For a person, use Avatar.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`colour`|`#rrggbb`; on the web also `null`|none|The role's stored colour, drawn through the role-colour rule ([Role colours](tokens-and-colour.md#role-colours)); anything else is `text`.|
|`tone`|`positive`|none|Web. A status instead of a colour: the green dot beside "Recording", with the words next to it.|

It is hidden from screen readers. Stories: `kit-colour-field--dots`; desktop also
`--dots-light`.

## NameColourPreview

A name in a role colour on the dark and on the light theme, side by side,
whichever theme is on now.

**Use it when** the user chooses a colour for names: the role editor.

**Do not use it when** you show a person's name: draw the name in its colour
(MessageRow, ListRow).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`name`|text|none (required)|The name drawn. A long one is cut with an ellipsis.|
|`colour`|`#rrggbb` or none (`null` on the web)|none (required)|The chosen colour; none draws `text`.|

The two halves use the palettes of the dark and the light look in use (a named theme or a custom look). It is a group named
"Name preview"; each half says which theme it shows. Stories:
`kit-colour-field--preview`; desktop also `--preview-light`.

## SelectField

A field where the user picks one option from a list that opens on demand.

**Use it when** there are more options than fit on the screen, or the field
sits in a form beside other fields.

**Do not use it when** there are only a few options and they should all be
visible (use RadioGroup), or when the choice switches a view (use Tabs).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the field. Shown above it unless `labelHidden`.|
|`options`|a list of `value`, `label`, and optionally `disabled`|none (required)|The choices.|
|`placeholder`|text|none|Shown while the value matches no option.|
|`helper`|text|none|A line of help under the field.|
|`error`|text|none|An error message. It marks the field invalid and replaces the helper.|
|`disabled`|true, false|false|The field is not available.|
|`labelHidden`|true, false|false|Hides the label from the eye. It still names the field.|
|`ref`|a ref to an element|none|Receives the combobox element, so a form can focus the first invalid field.|

Clicking the label focuses the field without opening the list, as a native
select does. A `value` that matches no option shows the placeholder, and in
development MUI logs a warning about it; pass a value from `options` or an empty
string. The list's shadow is lighter in light mode than in dark mode.

Stories: `kit-select-field--states`, `kit-select-field--open`,
`kit-select-field--open-light`, `kit-select-field--long-options`,
`kit-select-field--select-field-light`,
`kit-select-field--select-field-tinted`.

## Avatar

A person's or community's picture. When there is no picture, it shows their
initials.

**Use it when** you show who someone is, or which community something belongs
to, beside a name, a message or a row.

**Do not use it when** the picture is a plain symbol. Use Icon. Do not use it
for a group of people. Use AvatarStack.

A person's or community's own colour is the one colour in the system that
comes from data, not from the palette. The app may show it a little lighter or
darker than they chose, so that the initials stay readable. People are
circles. Communities are rounded squares. If the picture is missing or fails
to load, the initials stay in its place and the layout does not move. A blank
name gives a person icon.

Presence is shown by a small dot at the bottom right, and each state has its
own shape as well as its own colour. `online` is a filled green dot. `away` is
a filled amber dot with a bar across it. `offline` is a hollow grey ring. For
`speaking` the whole avatar gets a green ring. The state is always also in the
accessible name, for example "Ana Ruiz, away".

When the picture has loaded, the initials are no longer painted, so a logo with
a transparent background shows no letters through it. The community colour still
shows behind such a logo. Before the picture loads, and when it fails, the
initials show. Punctuation and symbols at the start of a name are skipped, so
"(mike)" gives "MI".

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`name`|text|none (required)|Who it is. It is the accessible name and the source of the initials.|
|`src`|an image address|none|The picture, shown over the initials.|
|`colour`|a colour as `#rrggbb`|none|The person's or community's own colour. Without it the avatar uses the neutral fill. For a person, pass `personColour(their user id)`.|
|`size`|`xs`, `sm`, `md`, `lg`, `xl`|`md`|20, 28, 36, 44 or 64 pixels. See Avatar sizes in the Tokens and colour chapter.|
|`shape`|`circle`, `rounded`|`circle`|`circle` for people, `rounded` for communities.|
|`presence`|`online`, `away`, `offline`, `speaking`|none|The dot or ring, and the state in the accessible name.|
|`decorative`|true, false|false|Hides the avatar from screen readers. Use it only when the person's name is written right beside it.|

A person's Avatar in a screen always gets `colour={personColour(id)}`, with
their user id, so everyone keeps one colour on every screen and in both clients
(see People colours in the Tokens and colour chapter). A person with no id and a
webhook keep the neutral fill.

Stories: `kit-avatar--sizes`, `kit-avatar--presence`,
`kit-avatar--communities`, `kit-avatar--fallbacks`, `kit-avatar--transparent-image`,
`kit-avatar--sizes-light`, `kit-avatar--presence-tinted`, `kit-avatar--people-colours`,
`kit-avatar--people-colours-light`, `kit-avatar--people-colours-tinted`.

## AvatarStack

A few avatars overlapping in a row, with the rest counted as "+N".

**Use it when** you show who is in a group, such as the people in a voice
channel or the members of a conversation, in a small space.

**Do not use it when** each person needs to be read or pressed on their own.
Use a list of rows with an Avatar each.

The stack is named as a whole, for example "Ana, Ben and 2 more". It is one
image to a screen reader, and the avatars inside it are decorative. A blank name
is read as "Unknown user". A stack with no people shows nothing.

A person who is talking (`speaking`) wears the same green ring as an Avatar with
`presence="speaking"`, and the name says so after the names: "pri, dropbear and
aiko, dropbear is talking", or "pri and dropbear are talking" for two or more. The
name counts everyone who is talking, also someone behind the "+N", who has no ring
to show. More than three speakers are "A, B and 4 more are talking". A `label`
replaces the whole name, so it must say who is talking itself. A speaking avatar
does not overlap its neighbours: it and the avatar after it sit a ring's width
apart, so the ring is whole and covers no one's initials; the stack is its own
stacking context, so it never paints over anything outside it. (Avatar and MediaTile say ", speaking" in their
names; the stack says "is talking" because it names a group.)

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`people`|a list of `name`, and optionally `src`, `colour` and `speaking`|none (required)|Who is in the group. `speaking` draws the speaking ring on that avatar and adds them to the name.|
|`max`|a number|3|How many avatars to show before the "+N".|
|`size`|`xs`, `sm`, `md`, `lg`, `xl`|`sm`|The size of each avatar.|
|`label`|text|the shown names and "and N more"|The accessible name of the group.|

Stories: `kit-avatar--stack`, `kit-avatar--stack-speaking`,
`kit-avatar--stack-speaking-light`, `kit-avatar--stack-speaking-tinted`.

## ProfileCover

The top of a person's profile: their banner, with their avatar standing on its
lower edge.

**Use it when** you show one person's profile: the profile Sheet, a
conversation's profile island, the preview in Settings > Profile.

**Do not use it when** you show a person in a list or a header. Use an Avatar.
Do not use it for a community's banner.

The banner is 3:1, but never taller than a third of a small dialog's width, so
in a wide island it is a wider strip. The picture covers it (it is cropped,
never stretched).
With no banner picture it is the person's colour (`personColour`), or the
neutral fill without one. The avatar is `xl`, ringed in the colour of what the
cover sits on. Put the name and handle under the cover: the banner names
nothing, and the avatar is decorative unless it has a `presence`, when it is
named with it ("Aiko, online") like any Avatar with a presence.

On the web and Android (`native/android/kit`, `ProfileCover`, with the file ids
`avatarFileId` and `bannerFileId` in place of the addresses); the desktop native kit follows
in #1005.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`name`|text|none (required)|Whose profile: the avatar's initials when there is no picture.|
|`colour`|`#rrggbb`|none|The person's colour: the avatar's fill, and the banner's when there is no banner picture.|
|`avatarSrc`|a picture address|none|The avatar picture.|
|`bannerSrc`|a picture address|none|The banner picture.|
|`presence`|`online`, `away`, `offline`, `speaking`|none|The avatar's presence dot; it also names the avatar.|

Stories: `kit-profile-cover--covers`, `kit-profile-cover--covers-light`,
`kit-profile-cover--covers-tinted`; Android `kit-profile-cover`.

## MediaTile

A 16:9 rounded box for one participant's video, a shared screen, or, when they
have no video, their avatar.

**Use it when** you show a video call's picture of one person or one shared
screen: the call surface, the voice room.

**Do not use it when** you show a person in a list (use ListRow with an Avatar)
or a small round picture (use Avatar). Put buttons beside it, not in it, except
the one `action` over its middle and the two corner actions.

The tile is one group named by its `label`, with ", speaking" added while
`speaking` is on; the ring is the same green ring Avatar uses for speaking, so
the state is in the name as well as the colour. The tile has no video of its own:
give it `videoRef` and it renders a muted, inline, auto-playing `<video>` that
fills the tile (a `screen` is shown whole, a `camera` fills the box), and the
label moves to a chip at the bottom left, so it reads on any picture. Without
`videoRef`, or for `avatar`, the label is centred, with a large Avatar above it
for `avatar`. A long label is cut with an ellipsis. The box is always 16:9 and
as wide as its container; the container sets the size. A blank label reads
"Unknown user".

**Attaching a video.** `videoRef` is a callback ref, not a ref object. The
`<video>` element is drawn only while `videoRef` is set and `kind` is not
`avatar`, and a new element is made whenever that changes (and when the tile
remounts, for example when a keyed grid reorders). So attach the stream in the
callback and detach on `null`:

```tsx
const shown = useRef<HTMLVideoElement | null>(null);
const attach = useCallback(
  (element: HTMLVideoElement | null) => {
    if (element !== null) track.attach(element); // or element.srcObject = stream
    else if (shown.current !== null) track.detach(shown.current);
    shown.current = element;
  },
  [track],
);
<MediaTile kind="camera" label="pri" videoRef={track ? attach : undefined} />
```

Pass `videoRef` only while the track is live. When the track ends, or the person
turns the camera off, pass `undefined` (and, for a camera, change `kind` to
`avatar`): the tile falls back to the label or the avatar and the callback gets
`null`. When `kind` changes between `screen` and `camera` the same element stays
and its `object-fit` changes. Until the first frame the tile shows only its fill
and the chip.

**Status marks.** Muted, muted by a moderator, deafened and, natively so far,
"Replay includes voices" (the history icon) on someone whose app keeps the
call's voices. A voice room's person row carries the same mark, with their name
in its sentence.

**Corner actions.** `cornerAction` (top right, before the status marks) and `footAction` (bottom right) each
take one `sm` IconButton over a `screen` or `camera` tile's picture, such as "Stop watching" and a share's volume.
With a pointer that hovers they show on hover, on focus within the tile and while the button's popover is open; on
touch they always show. Mark a control that must stay (a muted share's speaker) with `data-kit-keep`. The name
keeps clear of the foot action. A pressable tile takes neither. Stories: `kit-media-tile--corner-actions`,
`kit-media-tile--corner-actions-focused`. In the native kit these are `.controls(..)` (top left) and the screen's
own speaker at the bottom right.

**Full screen.** `fullScreen` adds a button in the top corner, before `cornerAction`, that puts the tile's video
full screen. It belongs to the kit because the kit owns the `<video>`: an iPhone can only show the video element's
own player full screen. Used for a watched shared screen; not on a pressable tile. Web only: the native clients
have their own screen viewing. Story: `kit-media-tile--full-screen-button`.

**Small tiles.** The tile measures its own width (a container query, widths
from the avatar, spacing and text tokens). An avatar tile below about 203 px steps
the avatar from `xl` to `lg`, below about 168 px it also takes the smaller
padding (`md` avatar from about 139 px), and below that the name under the avatar
goes: it is still the group's name. Nothing is cut off at any width, so two tiles
side by side on a phone are fine.

**Room for the ring.** The speaking ring is drawn outside the box by two
`border.selected`. A container that clips (`overflow` hidden or auto) must leave
that much room around the tile, or the ring is cut at the edges.

**Actions on a right-click.** With `onOpenActions`, a right-click calls it with
the point of the cursor and keeps the browser's own menu back, so the screen can
open a Menu there. The tile stays what it was, a group or its one button: this
adds no button and no Tab stop. It is not the only way in. A group tile has no
keyboard path, and iOS sends no `contextmenu` on a long press, so the screen must
also give a visible actions button (an IconButton in the tile's action slot, or
beside it). From the keyboard — the menu key or Shift+F10 — the callback gets
the tile's bottom-left corner, so the menu opens at the tile.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Whose tile or what it shows. The accessible name, the caption and the source of an avatar tile's initials.|
|`kind`|`screen`, `camera`, `avatar`|none (required)|What the tile is. `avatar` never draws a video.|
|`speaking`|true, false|false|The speaking ring, and ", speaking" in the name.|
|`sound`|`{ emoji, name }`|none|The soundboard sound the person is playing: an emoji (a speaker without one) and the name on a chip at the top left, cut with an ellipsis, and ", playing <name>" in the tile's name.|
|`detail`|text|none|A few words about the picture on a chip at the top left, such as a shared screen's `1080p 60`. It lies over the picture, so it comes and goes without moving anything, and it is not in the tile's name. Not drawn while there is a `sound`, which has that corner. Web kit only so far.|
|`videoRef`|a callback `(element: HTMLVideoElement or null) => void`|none|Draws a `<video>` for `screen` and `camera` and hands it to you; called with `null` when it goes. See above.|
|`onOpenActions`|a callback `(at: { x, y }) => void`|none|A right-click or the context-menu key on the tile: the point to open at (the cursor's, or the tile's bottom-left from the keyboard), with the browser's menu held back. It is not a second button; give the screen a visible actions button too.|

Stories: `kit-media-tile--kinds`, `kit-media-tile--kinds-light`,
`kit-media-tile--kinds-tinted`, `kit-media-tile--speaking`,
`kit-media-tile--speaking-light`, `kit-media-tile--long-label`,
`kit-media-tile--small-tiles`, `kit-media-tile--small-tiles-light`,
`kit-media-tile--phone-pair`, `kit-media-tile--open-actions`,
`kit-media-tile--detail`. The native kit adds `kit-media-tile--sound`,
`kit-media-tile--sound-light`, `kit-media-tile--speaking-cropped`,
`kit-media-tile--speaking-cropped-light`, `kit-media-tile--blank-label`,
`kit-media-tile--blank-label-light` and `kit-media-tile--long-label-light`.

`replayNote` marks a person whose replay keeps the call's voices: a mark beside the status marks that says the
sentence (an InfoMark; on a pressable tile an icon, with the sentence in the tile's name). Web only so far.

**In the native kit** the tile is `MediaTile::new(id, label, kind)` with
`.speaking(..)`, `.sound(emoji, name)`, `.controls(elements, wrap)`,
`.on_surface(..)` and `.fit(..)`. `.sound` is the web's `sound` prop.
`.controls` puts the screen's own marks and buttons at the top left, in one row
before the sound's chip, so neither covers the other; the chip shrinks with an
ellipsis, and the status marks stay at the row's far end. With `wrap`, for a
small tile, the row wraps. The video is a slot, not
a ref: `.video(|slot| ...)` returns the element that paints the frames (a
`canvas` over the call's frames). The tile lays it out over its whole box,
under the caption chip, and hands it a `VideoSlot` with the `fit` and the corner
`radius`. The fit is `Contain` for a `screen` and `Cover` for a `camera`;
`.fit(VideoFit::Contain)` shows a focused camera whole. The tile clips the
element to its box and paints its own corner masks over it, so a frame painted
square or oversized (cropped to cover) comes out rounded; the speaking ring is
drawn after the masks, so it is always whole. Pass the slot only while the track
is live; an `avatar` tile never builds it. A blank label draws no line under the
avatar and no chip over video. GPUI has no container queries, so the avatar
steps are chosen from the tile's laid-out width in the same frame, at the same
widths as the web's.

**Pressing a tile and watching a stream (native).** `.on_press(handler)` is the
web's `onPress`: the whole tile is one button named by its label, pressed with a
click, Enter or Space, with the focus ring while the keyboard is on it (inside the
edge while `speaking`, so both rings show);
`.track_focus(handle)` lets the screen keep the focus on a tile it redraws
elsewhere. `.watch(person, hint)` is for a `camera` or `screen` tile whose stream
is not being received: the person's avatar, their name beside a camera or
screen icon, and the hint ("Click to watch"); the label stays the tile's name. As
the tile narrows the avatar steps down, then the hint goes, then the name.
**Use it when** a call lists a stream the user has to ask for. **Do not use it
when** the person has no stream (that is `avatar`). The web kit has `onPress`
but no watch variant yet: the web app's own call view draws that tile. Stories:
`kit-media-tile--watch`, `kit-media-tile--watch-light`.

## SplitHandle

The thin bar between two panes stacked one above the other, which sets how much
of the height the upper one takes.

**Use it when** the user chooses the split, as between a DM's call and its
conversation. **Do not use it when** the sizes are the layout's to choose, or to
break up a list (use ListSeparator or a menu divider).

It is a Tab stop: Up and Down move it 5% at a time, Home and End go to the
limits. It is named by its label and spoken as "<subject> takes 55% of the
height". The pointer drag is the screen's (it measures the panes), begun by
`on_drag_start`.

|Option|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|The accessible name, such as "Resize the call".|
|`subject`|text|none (required)|What the upper pane is, for the spoken value.|
|`ratio`, `limits`|0 to 1|none (required)|The upper pane's share, and the range it stays in.|
|`on_change`|callback|none|A key moved it: the new ratio. Saving it is the caller's job.|
|`on_drag_start`|callback|none|The pointer took hold of it.|

On the web the separator is part of ChatPane (`onCallRatio`); in the native
client it is this component. Stories: `kit-split-handle`,
`kit-split-handle-light`.

## Viewfinder

What the camera sees while the app looks for something in it: the full width of what holds it, 3:4
where that is at most half the screen high and shorter where not, cropped and never mirrored, with a
camera mark until the first frame. It has no controls and says nothing to a screen reader: the
screen's words say what to point at.

**Use it when** the screen reads something off the camera, such as a sign-in code.

**Do not use it when** you show a call participant (MediaTile).

**In the native kit** it is Android's `Viewfinder` (`kit/voice/VideoTile.kt`): only the phone scans,
so the web and desktop kits have none yet. Stories: `kit-viewfinder`, `kit-viewfinder-waiting`.

## VideoPreview

A 16:9 box holding a video the screen drives itself, at most 40% of the window high (the picture is letterboxed
then; web kit). It draws no controls and has no source of its own: the owner
sets both through `videoRef`, and its buttons are the player.

**Use it when** the screen has to play, seek and loop a video from its own controls, such as the replay trim.

**Do not use it when** you show a file someone sent or saved (AttachmentTile: the browser's player, fetched on
Play) or a call participant (MediaTile).

|Prop|Values|Default|What it does|
|---|---|---|---|
|`label`|text|none (required)|Names the video.|
|`videoRef`|a ref to the `<video>`|none|The owner's handle on it.|
|`busy`|boolean|false|There is no picture yet: a MediaLoading over the box.|
|`busyLabel`|text|"Loading"|Its words.|
|`children`|a node|none|Drawn over the top of the box, such as an Alert for a video that could not load.|

Stories: `kit-video-preview--idle`, `kit-video-preview--busy`, `kit-video-preview--failed`.

**In the native kit** this is the `player` module's video player (`native/crates/semaphore-ui/src/player`).

## Badge

A count, or a dot, attached to something else.

**Use it when** you show how many unread messages, mentions or requests an item
has, or that something needs attention.

**Do not use it when** you name a state or a category in words. Use Pill. A
Badge is not clickable. Put it on an item that is.

A count of 0 shows nothing. A count above `max` reads "99+". The number alone
does not say what it counts, so a Badge always has a `label`, such as
"3 unread".

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|What it means. It is the accessible name.|
|`count`|a number|none|The number to show.|
|`max`|a number|99|The largest number shown. Above it the badge reads, for example, "99+".|
|`dot`|true, false|false|A small dot with no number. It shows even when there is no count.|
|`tone`|`accent`, `danger`|`danger`|The colour role.|

Stories: `kit-badge--counts`, `kit-badge--counts-light`,
`kit-badge--counts-tinted`.

## Pill

A short word that names a state or a category.

**Use it when** you label a role, a status or the selected item: "Admin",
"Live", "Muted".

**Do not use it when** you show a count. Use Badge. Do not use it as a button
or a filter. A Pill is not clickable. Use Button, or Tabs for filters. Keep the
text to a word or two.

The text always carries the meaning. The dot or icon is decoration. A tone
other than `accent` colours the text on the neutral fill, so the word stays
readable.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`children`|text|none (required)|The word.|
|`tone`|`neutral`, `accent`, `danger`, `positive`, `warning`|`neutral`|The colour role.|
|`dot`|true, false|false|A dot before the text, in the colour of the tone.|
|`dotColour`|a colour from `useRoleColour`|none|A dot in this colour instead: a role's pill. Web kit only so far.|
|`icon`|a name from the icon set|none|An icon before the text.|
|`size`|`sm`, `md`|`md`|The size of the pill.|

Stories: `kit-pill--tones`, `kit-pill--tones-light`, `kit-pill--tones-tinted`, `kit-pill--role-dots`, `kit-pill--role-dots-light`.

## Spinner

A small turning ring that shows something is working.

**Use it when** a short wait happens inside a control or a small panel, such as
a button that is busy. For a button, use its `loading` option, which uses a
Spinner for you.

**Do not use it when** content is loading in place and you know its shape. Use
Skeleton. Do not use it when the wait spans a region or has a known length. Use
LinearProgress.

It takes the colour of the text around it. The ring is a fixed arc that turns;
it does not grow and shrink, and it stops under reduced motion. Without a `label` it is decoration
and is hidden from screen readers. Give a `label` when the spinner is the only
sign that something is busy.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`size`|`xs`, `sm`, `md`, `lg`, `xl`|`sm`|The same sizes as Icon.|
|`label`|text|none|Names the busy state for screen readers.|

Stories: `kit-spinner--sizes`.

## MediaLoading

The wait for a picture, over the whole of the picture's box: what is there is dimmed, and in the
middle a large spinner and a few words sit on a dark rounded backing, so they read on any picture,
white or black.

**Use it when** a video or preview is on its way: before its first frame, or while a seek that is
taking a while leaves an older frame on screen (which would otherwise look finished).

**Do not use it when** the wait is in a button or a small panel (use Spinner) or you know the shape
of what is coming (use Skeleton).

It takes no clicks. The two clients differ in how it is heard:

- **Web:** it is only seen. Each player keeps one visually hidden `status` mounted and changes its
  text (a repeat wait under 1 s is not said). AttachmentTile and VideoPreview do both themselves.
- **Native:** it is a polite `status` named by its words. A screen that shows it in more than one box
  in turn makes it `silent` and announces the wait itself, once.

On the web a video attachment has no browser controls until its first frame; they also appear when
playback is held back until a press (iOS Safari), on an error, or, under the view, after 10 s with no
data. They then stay.

|Option|Values|Default|Meaning|
|---|---|---|---|
|words|text|none (required)|What is loading.|
|`compact`|true, false|false|For a box too small for the words: the spinner alone on its backing.|
|`silent` (native)|true, false|false|Not a `status` of its own.|
|`radius` (native)|a length|0|The box's corner radius. The web takes it from the parent.|
|`clearOfControls` (web), `clear_of` (native)|true, false; a length|false; 0|A control bar runs along the bottom of the box. The web leaves it uncovered; native puts the badge above it.|

Stories: `kit-media-loading--over-pictures`, `kit-media-loading--over-pictures-light` (both
clients); `kit-media-loading--video-attachments`, `kit-media-loading--press-to-play` (web).

## LinearProgress

A thin bar that shows a wait across a region, such as an upload or a page.

**Use it when** the wait spans a region. Give it a `value` when you know how far
along it is. Leave the value out when you do not, and the bar slides.

**Do not use it when** the wait is short and sits inside a control. Use
Spinner. Do not use it when content is loading in place. Use Skeleton.

It always has a `label` that says what is in progress. A value outside 0 to 100
is held to that range. The bar keeps rounded ends at every value. Under reduced
motion the sliding bar becomes a full, dimmed bar, which reads as "busy" and
not as a number.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|What is in progress. It is the accessible name.|
|`value`|0 to 100|none|How far along it is. Without it the bar has no known length.|
|`tone`|`accent`, `positive`, `danger`|`accent`|The colour role of the bar.|

Stories: `kit-linear-progress--values`, `kit-linear-progress--values-light`,
`kit-linear-progress--values-tinted`.

## SignalBars

A small three-bar mark for a level or a signal: connection quality, an audio
level, how well something is going.

**Use it when** you show a coarse strength with a shape as well as a colour:
three bars, some lit. The name is `label`, and `valueText` says what the bars
mean; the tone says whether that is good, a caution, bad or not known.

**Do not use it when** the value runs over a known range: use LevelMeter. Do
not use it as the only sign of a problem: pair it with words.

Three bars, 6, 10 and 14 px tall and bottom-aligned, the first `bars` of them
lit in the tone's palette role (`positive`, `warning`, `danger` for `negative`,
`textSecondary` for `unknown`). The lit bars reach 3:1 against the layer they
sit on; a tone fainter than that takes the text role instead. The unlit bars
are the rail of the layer. The mark is one image and carries no text of its
own, so pass the quality in `valueText` (for example `valueText="Poor"`): the
name is then "Connection: Poor", and the level is announced, not only what it
measures.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`bars`|0, 1, 2, 3|none (required)|How many bars are lit.|
|`tone`|`positive`, `warning`, `negative`, `unknown`|none (required)|The colour, and the meaning, of the lit bars.|
|`label`|text|none (required)|The accessible name: what the bars measure.|
|`valueText`|text|none|What the bars say, in words, after the label: the quality or the count ("Poor", "2 of 3").|

Stories: `kit-signal-bars--all`, `kit-signal-bars--all-light`,
`kit-signal-bars--all-tinted`.

## LevelMeter

A horizontal bar that shows a level over a known range, such as a microphone
level, with an optional mark where it should not go.

**Use it when** the number runs from 0 to 100 and the reader watches it change:
an input level, a score against a target.

**Do not use it when** the value is progress through a known task: use
LinearProgress. Do not use it for a coarse strength: use SignalBars.

The meter is named by `label` and reports the level to assistive technology as
a value from 0 to 100; the value is rounded and held to that range. The fill is
the accent role, on the same rail as LinearProgress. Give a `threshold` and a
mark crosses the track at that point, so the reader can see the level pass it;
the threshold is held to the same range and left out when it is not a number.
The mark stays whole: its ends are held inside the track at 0 and 100. When a
threshold is set the meter also says it, in `aria-valuetext` ("40, threshold
80"); without one there is no value text.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|What the level measures. It is the accessible name.|
|`value`|0 to 100|none (required)|The current level.|
|`threshold`|0 to 100|none|Where the level should not go: a mark across the track.|
|`thresholdLabel`|text|`threshold`|What the mark is called when it is spoken with the level.|

Stories: `kit-level-meter--states`, `kit-level-meter--states-light`,
`kit-level-meter--states-tinted`.

## QrCode

A text drawn as a QR code, for a phone's camera to read.

**Use it when** something on this screen has to reach another device without
being typed, such as a sign-in link.

**Do not use it when** the reader is on the same device (give a link or a copy
button), or as the only way through: a camera can be missing or broken, so
offer a typed way beside it.

It is black on white in every theme, with a margin of four modules, at error
correction level M. The text may be a secret: the component only draws it, and
it is written into no label, log, message or debug output (the drawing itself can
of course be read back). While the text is not
there yet the same space holds a Spinner, so nothing moves when the code
arrives. A text no code can hold (empty or too long) shows "Can't show the
code." The web client loads the drawing library on first use, and offers "Try
again" when that fails; both clients
paint hard module edges (the native one on whole device pixels).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`text`|text, or none while loading|none (required)|What the code holds. Never shown as text.|
|`label`|text|none (required)|The accessible name of the code and of the wait. Say what to do with it, not what it holds.|
|`size`|`sm`, `md`|`md`|`layout.codeSm` (160) or `layout.codeMd` (200) pixels square.|

Stories: `kit-qr-code--states`, `kit-qr-code--states-light`,
`kit-qr-code--states-tinted`.

## Skeleton

A grey placeholder in the shape of content that is still loading.

**Use it when** content is loading in place and you know its shape: lines of
text, a round picture, a block.

**Do not use it when** the shape is not known, or the wait is inside a control.
Use Spinner. Do not use it for a wait that spans a region. Use LinearProgress.

A Skeleton is hidden from screen readers. Name the loading state somewhere else
on the screen, for example with a Spinner that has a `label`. The `shape`
decides which other option applies.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`shape`|`text`, `circle`, `rect`|none (required)|The shape of the placeholder.|
|`lines`|a number|1|For `text`: how many lines, from 1 to 20 (anything else is held to that range). Each line is as tall as a line of body text.|
|`size`|`xs`, `sm`, `md`, `lg`, `xl`|`md`|For `circle`: the same sizes as Avatar.|
|`height`|`sm`, `md`, `lg`|`lg`|For `rect`: the same heights as a control, 32, 40 or 48 pixels.|

Stories: `kit-skeleton--shapes`, `kit-skeleton--shapes-light`.

## Alert

A message that belongs to a place on the page.

**Use it when** you tell the user something about the screen they are on, and it
should stay until the situation changes or they dismiss it: a connection
problem, a warning above a form, a note about a setting.

**Do not use it when** the message is about something that just happened and
can pass. Use Toast. Do not use it for an error on one field. Use the `error` of
that field.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`severity`|`info`, `success`, `warning`, `danger`|none (required)|What kind of message. It sets the icon and its colour. `danger` also has a `border.selected` border in `danger`, the invalid field's mark, so an error reads at a glance (web kit only so far).|
|`title`|text|none|A bold first line.|
|`children`|text or content|none (required)|The message.|
|`action`|a `label`, an `onClick` and an optional `variant` (`positive`)|none|One action, shown as a text button under the message. With `positive` it is a filled positive button, for answering a call. Android writes `positive = true` on the action; the desktop client has `positive_action`.|
|`secondaryAction`|a `label` and an `onClick`|none|A second text button beside `action` (Join and Decline on an incoming call). It is a choice, not a dismiss: dismissing is `onClose`. The buttons wrap onto a second line when they do not fit.|
|`onClose`|a function|none|Adds a Dismiss button. Without it the alert cannot be dismissed.|
|`announce`|true, false|true|Whether screen readers speak it when it appears.|
|`oneLine`|true, false|false|One line, for the banner row while a phone's on-screen keyboard is up: the title and the text run together and are cut with an ellipsis; the actions and Dismiss stay beside them. The whole text stays in the alert for screen readers. The Android kit has it too.|
|`compact`|true, false|false|Where height is short (Android kit only so far): tight padding, with `action` (drawn as its `icon` when it has one, the label said for it) and Dismiss beside it.|

`warning` and `danger` interrupt screen readers when they appear. `info` and
`success` wait for a pause. Screen readers speak a live message when it shows
up, so a banner that is already on the page when it loads would be read out on
every visit. For those, pass `announce={false}`: the alert becomes a quiet note.
Leave it on for an alert that appears because something happened.

Stories: `kit-alert--severities`, `kit-alert--severities-light`,
`kit-alert--severities-tinted`, `kit-alert--with-actions`,
`kit-alert--long-text`, `kit-alert--secondary-action`,
`kit-alert--secondary-action-light`, `kit-alert--secondary-action-long`,
`kit-alert--secondary-action-one-long`, `kit-alert--one-line`, `kit-alert--one-line-light`.
The Android kit's compact form is its story `kit-alert-compact`.

## LoadState

What a screen shows while it loads from the server: a skeleton, the content, an
empty state, an error, or the content while it refreshes.

**Use it when** a region of a screen fetches its data and has to show all of
those faces. Pass it the controller from `useLoadState` or `useQueryLoadState`
(see [Behaviour](behaviour.md#load-state)).

**Do not use it when** the wait is inside a control (a button's own `loading`),
or when the content has no empty or error face worth drawing.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`state`|the controller from `useLoadState` or `useQueryLoadState`|none (required)|Which face to show, and what Try again calls.|
|`label`|text|none (required)|Names the region: "Members" reads "Loading members".|
|`skeleton`|content|none (required)|Skeletons in the shape of the content.|
|`empty`|content|none (required)|What shows when there is nothing to show.|
|`errorTitle`|text|none (required)|The first line of the error: "Couldn't load members".|
|`children`|content|none (required)|The content, shown when ready and while refreshing.|

- Loading: the skeleton and `aria-busy` on the region. A visually hidden `status`
  reads "Loading members". It sits outside the busy region (a screen reader may
  hold back changes inside one), is on the page on every face, and gets its text
  one commit after it mounts, so it is announced. The Skeleton itself is hidden
  from screen readers.
- The region is a `group` named by `label`, focusable by script only
  (`tabIndex={-1}`). Try again moves focus to it as the button goes, so focus
  does not fall to the page, but only if focus is still on the page body then:
  focus the user moved elsewhere stays. It shows the kit focus ring on
  `:focus-visible` (after a keyboard Try again), none after a pointer press.
- The error face offers Try again only when `state.retryable` (an offline
  first load has none: it loads by itself when the connection returns).
- Error: a `danger` Alert with `errorTitle` and a Try again button, and the
  controller's message as its body when there is one (a screen's
  `errorMessage`, or the offline text). The default failure has no body: the
  title says what failed and the button what to do. It only shows when there
  is nothing else to show.
- Refreshing: the content stays, with `aria-busy`. The refresh button reads
  `state.refreshByUser` for its own `loading`, so only a refresh the user started
  shows busy.
- A failed refresh does not replace the content. The toast host shows it.

Stories: `kit-load-state--loading`, `kit-load-state--loading-light`,
`kit-load-state--ready`, `kit-load-state--empty`, `kit-load-state--empty-light`,
`kit-load-state--error-with-retry`, `kit-load-state--error-with-retry-light`,
`kit-load-state--error-with-message`,
`kit-load-state--refreshing`, `kit-load-state--user-refresh-busy`,
`kit-load-state--user-refresh-busy-light`, `kit-load-state--error-offline`,
`kit-load-state--live`, `kit-load-state--refresh-fails-toast`.

## Toast

A passing notice about something that just happened.

**Use it when** you confirm or report the result of an action: "Message sent",
"Could not save".

**Do not use it when** the message belongs to a place on the page or must stay
until the user acts. Use Alert.

A Toast is only the look of one notice. How long toasts stay and how they queue
belong to the [Behaviour](behaviour.md#toast-queue) chapter.

A `danger` toast interrupts screen readers when it appears. The others wait for
a pause. `announce={false}` makes a toast a quiet note, for one that is already
on the page at load.

**Screens never render a Toast.** They call `useToasts()` from the kit, from
event handlers and effects (never while rendering):
`show({ id, tone, message, action })` returns the toast's id, and `dismiss(id)`
takes it away. `action` is `{ label, onAction }`; pressing it dismisses the
toast and then runs `onAction`, so a follow-up shown under the same id (Retry
failing again) stays. An action that throws or rejects is reported and the
queue carries on. Use one `id` per subject (`'offline'`,
`` `upload-${fileId}` ``), so a second report replaces the first. `AppFrame`
renders the toast region where [Layouts](layouts.md#where-toasts-sit) says, and
the host announces each toast, so the region's Toast is quiet. A screen's
bottom-pinned element (the composer) calls `useToastClearance(ref)` so toasts
sit above it. Rendering `Toast` directly is for the kit and its stories.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`message`|text|none (required)|What happened.|
|`tone`|`neutral`, `positive`, `danger`|`neutral`|The colour role. `positive` and `danger` add an icon.|
|`action`|a `label` and an `onClick`|none|One action, shown as a text button, such as "Undo".|
|`onClose`|a function|none|Adds a Dismiss button.|
|`announce`|true, false|true|Whether screen readers speak it when it appears.|

Stories: `kit-toast--tones`, `kit-toast--tones-light`,
`kit-toast--tones-tinted`, `kit-toast--long-message`; the region on the
templates: `kit-toast-region--in-call` and the others listed in
[Layouts](layouts.md#where-toasts-sit).

## TransferStack

The downloads that are running, in a card in the corner where toasts show, above
them. Native client only: the web hands downloads to the browser.

**Use it when** work goes on for long enough that a person may want to watch or
stop it, and there can be several at once. **Do not use it when** you report a
result. Use Toast.

It draws up to three rows (name, LinearProgress, the amount or a state such as
"Waiting for the server", Cancel), counts the rest ("and 2 more"), and can be
hidden; its owner brings it back only for new work. Nothing in it is a live
region: the owner announces the start, a wait and the end. The result is a
normal Toast. A screen never renders it: its owner hands it to the toast area
(`Toasts::set_standing`), so it sits clear of the composer and the call
controls.

Stories: `download-stack-one`, `download-stack-three`, `download-stack-five`,
`download-stack-unknown-length`, `download-stack-waiting`,
`download-stack-long-name`, `download-stack-light`, `download-stack-narrow`.

## ListRow

One row in a list of channels, people or places. It is the row of every list
the user can move through or pick from.

**Use it when** you show a list of things the user opens, picks or just reads:
channels, direct messages, members, settings pages.

**Do not use it when** you compare records by column (use Table), or when the
row is a free-form card with its own layout.

A row takes one of three forms, set by what you pass it:

- A link, when it goes somewhere. Pass `href`.
- A button, when it does something. Pass `onClick`.
- Plain, when it only shows information. Pass neither.

The whole row is the hit area of a link or a button: a press on the padding or
the gap beside the text counts too, and so does the pointer cursor. `trailing`
sits beside the link or button, not inside it, so it may hold buttons of its
own. It sits above the row's hit area, so a press on one of those buttons is
that button's, and it does not show the row as pressed. The focus ring outlines
the whole row. On a selected row it is drawn in the ink that reads on the
accent, just inside the pill, because a ring in the focus colour would vanish
into the accent (and the selected row is a keyboard list's Tab stop).

`selected` draws the solid accent pill. It is the system's "selected row": it
means "this is the current item", such as the channel you are in. Use it on one
row of a list. It also tells assistive technology which item is current. On a
selected row the text takes the colour that reads on the accent, so `unread` and
`muted` do not change how it looks.

Kit components in `leading` and `trailing` know which layer they sit on. On the
accent pill (a selected row) they switch to the colours that read on it: an
Icon, Text or ghost or soft IconButton takes the on-accent ink, and an accent
Badge or Pill turns round (an on-accent fill with accent text) so it stays
visible. A danger Badge and the status Pills keep their own colours. An
unselected row does not reset the layer: it keeps what is around it, so a row
inside a Card is on the Card (its hover and pressed tint are mixed over the
Card's fill, and a soft IconButton in `trailing` draws on `surface`). A Menu or
Popover opened from a button in the row is its own layer and draws normally,
even from a selected row. Content that is not a kit component does not get any
of this, so keep it out of the slots of a selected row, or give it colours that
read on the accent.

`unread` makes the main line bolder and brings it to the full text colour. `muted`
dims both lines: a muted channel's row is `muted` and never `unread`, keeps its mention Badge, and says
"muted" in `trailingLabel` (Android, which draws `trailingLabel`, takes it in `spokenState`, which is only spoken). Disabled dims the row and a disabled link or button cannot be
used.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`primary`|text|none (required)|The main line. It is cut to one line with an ellipsis.|
|`primaryColour`|a colour from `useRoleColour`|none|A person's role colour on `primary`. Not drawn on a selected, muted or disabled row. Web kit only so far. Stories: `kit-list-row--role-colours`, `--role-colours-light`.|
|`primarySuffix`|text|none|The rest of the main line in the row's own ink (" · 14:05" after a coloured name). Web kit only so far.|
|`secondary`|text|none|A second, smaller line. It is cut to one line too.|
|`wrap`|true, false|false|Both lines wrap instead of being cut, and the row grows. For words that must be read in full on a narrow screen (a device's name in Sessions). Web kit only so far.|
|`leading`|an Avatar or an Icon|none|What sits before the text. See below.|
|`trailing`|a Badge, a Pill or an IconButton|none|What sits at the end of the row. See below.|
|`size`|`sm`, `md`, `lg`|`md`|`sm` is a compact one line high and fully rounded. On Android it is `density.touch.hitArea` (48) high, still a whole press target, for a long list of people (`kit-list-row-sm`; a voice room's on the community home). `md` is one line high and fully rounded. `lg` has room for two lines and rounded corners like a card.|
|`selected`|true, false|false|The current item: the solid accent pill.|
|`unread`|true, false|false|A bolder main line in the full text colour, and ", unread" in the row's name.|
|`trailingLabel`|text|none|What the trailing slot means, added to the row's name ("2 mentions", "admin"). See below.|
|`muted`|true, false|false|Both lines dimmed.|
|`disabled`|true, false|false|The row is not available.|
|`href`|an address|none|Makes the row a link.|
|`onClick`|a function|none|Makes the row a button.|
|`strong`|true, false|false|The same bold, full-colour primary line as `unread`, for a title row (the call bar's room), with nothing added to the name. Web kit only so far.|
|`label`|text|none|The accessible name of the link or button, when its visible lines do not say what it does: the call bar's room row is "Open call view, Squad Up". The naming rule: `label` replaces the visible lines in the name, then ", unread" and `trailingLabel` are appended, and the `secondary` line becomes the description (`aria-describedby`): a screen reader hears "Open call view, Squad Up, Muted". Without `label` the name is the visible lines with ", unread" and `trailingLabel` after the primary. Ignored on a plain row. Web kit only so far.|
|`chevron`|true, false|false|A chevron (`ChevronRight`, `icon.sm`) at the end of the link or button, before `trailing`: a visible sign, on touch too, that the row goes somewhere. It takes `icon.sm` + `space.sm` from the text. Hidden from screen readers. Ignored on a plain row. Web kit only so far.|
|`busy`|true, false|false|The link or button is working: what it opens is still loading (a tapped channel whose screen is a chunk on its way). It sets `aria-busy`, shows a small Spinner (`icon.sm`) at the end of the link or button in place of the chevron, and stays focusable. A busy button ignores presses. Ignored on a plain or disabled row. Stories: `kit-list-row--busy`, `kit-list-row--busy-light`, `kit-list-row--busy-tinted`. Web kit only so far.|
|`focus`|`rowFocus(id)` from `useListFocus`|none|Joins a keyboard list. See below.|
|`onOpenActions`|a function|none|The row has its own actions (a channel row's). A right-click, a touch long press, the context-menu key and Shift+F10 ask for them instead of the browser's menu. It is told `via` (`pointer`, `touch` or `keyboard`), the point for the first two, and `anchor`, the row's link or button. The screen opens a Menu (at the point, or beside `anchor`), or a Sheet on a touch-first device. A long press does not also open the row, and one on a control in `trailing` is that control's. Ignored on a plain or disabled row. It is not the only way to those actions: the screen also gives a visible button (the chat header's "More"). Stories: `kit-list-row--own-actions`. Web kit; the desktop kit's is `on_menu` (right-click, Menu key, Shift+F10).|
|`onLongClick`, `longClickLabel`|a function; text|none|The Android kit's `onOpenActions`: a touch long press on a button row. `longClickLabel` names it in TalkBack's actions menu ("Channel options").|

`leading` holds an Avatar (a person or a community) or an Icon (a channel, a
setting). The text lines up in the same place whichever you use. `trailing`
holds a Badge for an unread count, a Pill for a short tag, or an IconButton for
a row action such as "More". Put one thing there, or a few small ones. The slot takes at most half
the row: a long tag (a role written out in full) cuts with an ellipsis instead of
squeezing the name (`kit-list-row--long-trailing-pill`). The Android kit has it as
`capTrailing`, for a row whose trailing slot is a tag: on a phone's narrower row the
slot takes at most two fifths of the width beside `leading`, so the name keeps most of
it (`screen-members-long-names`). The desktop native kit has it as
`ListRow::cap_trailing(true)`: the slot takes at most two fifths of the row, cut with an
ellipsis (`kit-list-row-capped-trailing`); the members island uses it for role pills.

`trailing` sits outside the row's link or button, so its meaning is not in the row's
name. Pass it as words in `trailingLabel` ("2 mentions", "admin"): the row adds them
to its accessible name after the main line, and `unread` adds ", unread". A channel
row reads "clips, unread, 2 mentions"; a member row "Samira, admin, keeping the
server warm". Never put a per-screen `aria-label` on a row instead. Web kit only so
far.

### Lines under the row

A row whose subject needs more said, or has a small action of its own, draws that under the
second line, in the same column (`below`). The icon and the trailing button stay beside the first
two lines. Do not use it on a row that is pressed itself. Android only so far.

### The row's own actions

A right-click, the Menu key or Shift+F10 opens a Menu of what can be done with the row, at the
pointer or under the row. Native kit: `ListRow::on_menu` (the channel list's Mark as read and
notification level). The web kit has no counterpart yet; a row with no actions of its own has none.

### A keyboard list

A list the user moves through with the keyboard (a channel list, a member
list, a picker) is built with `useListFocus` and the `focus` prop. The list is
then one Tab stop: Up and Down move between rows, Home and End jump to the
ends, typing a name jumps to it, and Enter or Space (or a click) chooses the
row. Disabled rows are skipped.

```tsx
const list = useListFocus({
  rows: channels.map((c) => ({ id: c.id, label: c.name, disabled: c.locked })), // every row, also unrendered ones
  selected: currentChannelId,           // the route: the pattern follows it, it never moves focus
  onSelect: (id) => markOpened(id),     // optional for links: the link has already navigated
});
<nav aria-label="Channels">
  <div {...list.listProps}>
    {channels.map((c) => (
      <ListRow key={c.id} primary={c.name} href={`/c/${c.id}`} selected={c.id === currentChannelId}
        disabled={c.locked} focus={list.rowFocus(c.id)} />
    ))}
  </div>
</nav>
```

- Rows in a keyboard list are links or buttons; a plain row ignores `focus`.
  Keep `disabled` on the row and in `rows` the same.
- `focus` is opaque: pass what `rowFocus(id)` returns, nothing else. The row's
  own `onClick` still runs; put an action in `onClick` or in `onSelect`, not in
  both.
- Controls in `trailing` leave the Tab order while the row is in a keyboard
  list: Right moves from the row into them and Left back, and Up or Down go on
  to the next row. A row action that matters must also be reachable some other
  way (the row's menu, the opened page).
- `orientation: 'horizontal'` adds Left and Right as movement (as Tabs does);
  `wrap`, `selectionFollowsFocus` and `typeahead` are the pattern's parameters.
- A virtualised list passes the whole list as `rows` and a `reveal(id)` that
  scrolls the row into the rendered window; the host focuses it once it is there.

Stories: `kit-list-focus--channel-list`, `kit-list-focus--channel-list-light`,
`kit-list-focus--channel-list-focused`, `kit-list-focus--channel-list-focused-light`,
`kit-list-focus--button-rows`, `kit-list-focus--selection-from-outside`,
`kit-list-focus--selection-from-outside-light`.

Stories: `kit-list-row--states`, `kit-list-row--channels`,
`kit-list-row--people`, `kit-list-row--long-names`,
`kit-list-row--states-light`, `kit-list-row--states-tinted`,
`kit-list-row--selected-with-trailing`,
`kit-list-row--selected-with-trailing-light`, `kit-list-row--labelled`,
`kit-list-row--labelled-light`.

## PickerGrid

A grid of choices to pick one from: emoji, custom emoji, GIFs.

**Use it when** the reader picks one item out of many that are recognised by
sight (the emoji picker, the GIF picker), usually in a Sheet with a search
field in its `top`.

**Do not use it when** the items have names to read or a second line: use
ListRow. For a few actions, use Buttons.

Sections of cells in rows that fill the width (as many columns as fit, each at
least a control wide for `glyph`, so a cell stays a touch target on a phone).
A section's `title` shows above it and names its group. The grid is one Tab
stop (the last cell focused, else the first); the arrow keys move between cells
in two dimensions and across sections, keeping the column; Home and End go to
the first and last cell; Enter or Space picks. Every cell is a button named by
its `label`. Pictures load lazily without a referrer. Each section is drawn only
near the view (`content-visibility: auto`). With `loadMore`, the end of the
grid coming into view (or focus reaching the last row) asks for more; `footer`
shows under it (a spinner). A third variant, `labelled`, is for choices whose
names must be read: the glyph (or picture) sits above the name on one line, cut
with an ellipsis. The cell is still named by its label, and the arrow keys move
the same way.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the grid: "Emoji", "GIFs".|
|`sections`|`id`, `title`, `items` (`id`, `label`, `glyph` or `src`)|none (required)|The cells, by section.|
|`variant`|`glyph`, `media`, `labelled`|`glyph`|Square cells for emoji, wide cells for GIF previews cropped to fit, or the glyph over a one-line label.|
|`onPick`|function|none (required)|A cell was picked (its item and section id).|
|`loadMore`|function|none|Load more at the end.|
|`footer`|kit pieces|none|Under the last section.|
|`disabled`|true, false|false|Nothing can be picked for now: cells are greyed, marked `aria-disabled` and stay reachable by keyboard. Say why in text beside the grid.|
|`activeCellRef`|ref|none|The cell in the Tab order.|

Stories: `kit-picker-grid--grids`, `kit-picker-grid--grids-light`,
`kit-picker-grid--grids-tinted`, `kit-picker-grid--narrow320`,
`kit-picker-grid--labelled`, `kit-picker-grid--labelled-light`; in the chat:
`channel-chat--emoji-picker`, `channel-chat--gif-picker`.

## Table

Records laid out in rows, with one column for each kind of fact.

**Use it when** the user compares records by column: members and their roles,
invites and their expiry dates.

**Do not use it when** you want to lay out a page. A table is for data only. Do
not use it for a list of channels or people with an icon and a name each. Use
ListRow.

The table has real table structure, so screen readers announce the columns. It
has a thin line between rows, no stripes and no outer border. A cell takes text
or kit components, such as a Pill or an IconButton. A table that is too wide for
its space scrolls sideways inside its own box and not the page. The box can take
keyboard focus, so a keyboard user can scroll it.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the table for screen readers. It is not shown.|
|`columns`|a list of `id`, `header` and optionally `align`|none (required)|The columns. `align` is `start` or `end`; use `end` for numbers.|
|`rows`|a list of `id` and `cells`|none (required)|The records. `cells` holds one entry for each column `id`.|
|`empty`|text|none|Shown across the whole table when there are no rows.|

Stories: `kit-table--basic`, `kit-table--empty`, `kit-table--narrow`,
`kit-table--basic-light`, `kit-table--basic-tinted`.

## CardGrid

Cards in a grid that fills the width it is given.

**Use it when** several cards or tiles sit side by side and wrap.

**Do not use it when** the items are rows of a list (ListRow) or the columns have headings (Table).

|Prop|Values|Default|What it does|
|---|---|---|---|
|`columns`|`wide`|none|Cards with a picture or video: at least a left column wide, one a row on a phone.|
|`minColumn`|a size from the tokens|three small controls' width|The narrowest a cell may be.|

The native kit has no `columns` option yet; its clip library keeps its own 260 px grid.

## Stack

Children one under the other with a fixed space between them.

**Use it when** a few blocks inside an island, a Card or an overlay's body need
the system's vertical rhythm: a heading, a field, then a list.

**Do not use it when** the rows are a list (ListRows sit flush, with no gap),
or you need a whole screen arranged (use a layout template).

It is layout only: no surface and no semantics of its own, and no padding but the
optional `inset`.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`gap`|`xs`, `sm`, `md`, `lg`, `xl`|none (required)|The space between the children: 4, 8, 12, 16 or 24 pixels.|
|`children`|content|none (required)|The blocks.|
|`direction`|`column`, `row`|`column`|`row` puts the children side by side, centred on the cross axis, each keeping its own width (an Avatar, a button), except a Stack with `fill`.|
|`fill`|true, false|false|In a row: this Stack takes the room the others leave, and text in it can cut with an ellipsis (`truncate`). Use it for the name and line beside an avatar. It is for a child of a row only.|
|`align`|`stretch`, `start`|`stretch`|In a column: `start` keeps each child its own width (a Pill under a name), never wider than the Stack.|
|`wrap`|true, false|false|In a row: children that do not fit go to the next line, each no wider than the row (a row of buttons or fields on a phone).|
|`justify`|`start`, `center`|`start`|In a row: `center` puts the children in the middle of the width (a video's controls).|
|`inset`|`xs`, `sm`, `md`, `lg`, `xl`|none|Space at both sides, from the space tokens. Use it to line text or a button up with inset content beside it (the reason and Stop under a soundboard's PickerGrid). Not for padding a whole panel: the Card, Popover or Sheet does that.|

A row is for a few pieces that belong together on one line: an avatar, a name with
its line under it, and a control at the end (a header, the user's card, a voice
room's title). A list of things is still ListRows. A row centres its children on the
cross axis; `justify` `center` puts them in the middle of the width. `wrap` lets a row of controls (two time fields, a
few buttons) break onto more lines on a phone instead of overflowing.

`direction`, `fill`, `align`, `wrap`, `justify` and `inset` are web kit only so far; the native kit has not
caught up (see [Extending the system](extending.md#the-native-kit-is-catching-up)).

Web kit only so far; the native kit has not caught up (see
[Extending the system](extending.md#the-native-kit-is-catching-up)).

Stories: `kit-stack--gaps`, `kit-stack--gaps-light`, `kit-stack--gaps-tinted`, `kit-stack--rows`,
`kit-stack--rows-light`, `kit-stack--rows-tinted`, `kit-stack--inset`.

## CallStack

What the three-islands call slot holds while a call has video: the call's
surface above the call bar.

**Use it when** you fill the `callBar` slot of
[Three islands](layouts.md#three-islands) with a call bar and something above
it that can grow (the call's video, what it offers).

**Do not use it when** there is only the bar: put the bar in the slot as it
is. Do not use it anywhere but the call slot.

The bar never gives up height: it is never shrunk, clipped or scrolled. The
surface takes at most two fifths of the layout's height (the three-islands
grid, a size container: what is left after the banner row, the on-screen
keyboard and the safe areas, as `40cqh`) and scrolls inside itself beyond
that. When the frame is shorter still, the surface gives way further: the call
slot gets only what the fixed rows and the pane's minimum leave, so the bar, its
Leave and the screen's composer keep their room. While the on-screen
keyboard is up the surface is left out and `summary`, one line, stands in for
it. Layout only: no surface colour, no padding, no landmark.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`bar`|content|none (required)|The call bar.|
|`surface`|content|none|The call's video and what it offers, above the bar, bounded and scrolling.|
|`summary`|content|none|One line that stands in for `surface` while the keyboard is up. Without it nothing does.|

Both kits have it. The native `CallStack` goes in `ThreeIslands::call_bar`; it
has no on-screen keyboard, so it takes `summary` and never draws it. Native
stories: `kit-call-stack-bounded`, `kit-call-stack-bounded-light`,
`kit-call-stack-bar-only`.

Stories: `kit-call-stack--bounded`, `kit-call-stack--bounded-light`,
`kit-call-stack--keyboard`, `kit-call-stack--bar-only`.

## CallFooter

The call slot under a screen that has no islands.

**Use it when** a screen on [Single column](layouts.md#single-column), or any
screen with no left column, must keep the call bar during a call. Put it after
the screen, inside the `AppFrame`, and give it what the call slot holds.

**Do not use it when** the template has a `callBar` slot
([Three islands](layouts.md#three-islands), settings): use that slot. Do not put
it inside the screen's own card, and do not use it for anything but the call.

It takes its own height, so the screen above shrinks and scrolls and is never
covered. It is centred and no wider than the `wide` single column. Layout only:
no surface colour, no padding, no landmark.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`children`|content|none (required)|The call slot's content (the call bar, its video, the voice notice).|

Web kit only so far; the native kit has not caught up (see
[Extending the system](extending.md#the-native-kit-is-catching-up)).

Stories: `kit-call-footer--bar`, `kit-call-footer--bar-light`.

## Chat pieces

The pieces a conversation is built from: MessageRow, MessageText,
ListSeparator, ReactionChip, Composer, JumpToLatest and UnreadBar. They hold no chat logic:
the screen brings the data, the message list's scrolling and roving focus,
drafts, mentions and sending.

The native kit (`native/crates/semaphore-ui/src/kit/chat/`) has MessageRow,
ChatPane, MessageText, ListSeparator, ReactionChip, JumpToLatest, MessageQuote,
AttachmentTile, LinkCard, TypingLine, Composer, UnreadBar and SuggestionList, with the
same names, props and words (B7 parts 1 to 3; each piece's **Native** note says
where it differs). The pure
rules are shared Rust: `semaphore_design::chat` (counts, the typing line, the
jump control's words, image boxes, which mention addresses stay in the app, the
composer's caps and button names) and
`semaphore_core::links::check_link` (the link check and its label). A native
story id is the web id with `--` written `-` (`kit-message-text-segments`).

### MessageRow

A `failed` row's buttons: Retry (`onRetry`; `retryLabel` names it otherwise, "Send"),
then `failedActions` (small Buttons for the other ways out), then Delete. The
last two are on the web kit only so far.

One message in a compact list (see [Principles](principles.md) §4): the
author's avatar, name and time on one line, the words under it, no bubble.

**Use it when** you show a message in a channel, a thread or a direct
conversation.

**Do not use it when** you list people, channels or search results. Use
ListRow. Do not wrap a message in a Card or a bubble.

A `continued` row is a follow-on from the same author: no avatar or name line,
and the short time shows in the avatar's gutter on hover and while focus is in
the row. Every row is still an `article` named by its author and time, so a
screen reader hears who wrote a continued row. The name is a button when
`onOpenAuthor` is given; the avatar is a pointer shortcut to the same place and
is not a Tab stop. The row joins the list's roving focus through `focus` (the
list owns which row is the one Tab stop). The actions open on a touch long press
(500 ms, cancelled if the finger moves), a right-click, and Enter, the
context-menu key or Shift+F10 on the row itself, through `onOpenActions`.
Enter is how a keyboard that cannot hover (a tablet with a keyboard, which never
shows the toolbar) reaches the actions; without `onOpenActions` the row leaves
Enter alone. It is told how they were
asked (`touch`, `pointer` or `keyboard`), so the screen can pick a Sheet or a
Menu, and for a right-click or a long press where (`x`, `y` in the viewport), so
a Menu can open at the cursor. A context menu that no pointer made (a screen
reader's "show menu", the Menu key) is a `keyboard` request with no point:
anchor the Menu to the row and return focus to it.

**Tab inside a row.** A message list is one Tab stop: the row that holds the
list's roving focus (`focus.tabStop`). The controls inside a row (links,
mentions, reactions, a quote, attachments, Retry and Delete, a footer button,
the name) are Tab stops only in that row and in a row focus is already in; in
every other row they are `tabIndex -1`, still pressable and still found by a
screen reader's own navigation. So Tab from the focused row walks its own
controls and then leaves the list. A row without `focus` keeps every control a
Tab stop. Kit controls follow this by themselves; a control you put in a slot
that is not a kit piece must read `useRowTabIndex` too. The row carries
`data-row-focus-target`, which the list core's roving focus moves to.

A long press does not start on a link, button or field inside the row: those
keep their own press (a long press on a link is the browser's "copy link").
The click that follows a long press is swallowed, so a reaction under the
finger is not toggled. While a finger is held down the row turns off the iOS
callout and text selection; with a mouse, message text stays selectable. A
field inside the row (an inline editor) keeps its own context menu.

`actions` is a toolbar at the row's top end that shows on hover and while focus
is in the row; Tab from the row reaches its buttons. Hidden, it is not there at
all (`visibility: hidden`): Tab does not walk the hidden toolbars of other rows
and a tap cannot hit one. While a Menu or Popover opened from it is open (its
button is `aria-expanded`), the toolbar stays, so closing it returns focus to
that button. On a device that cannot hover it is never shown: the actions come
from the long press and the context-menu key.
Events from a Menu or picker opened from a slot are not the row's: they reach
the row through React's tree, from outside its DOM, and are ignored.

A `failed` row says why with `failedReason` ("Timed out until 8:40 PM"), or
"Not sent". While `retrying`, Retry is busy (it keeps focus and ignores
presses), so a double tap cannot send twice.

To edit a message in place, the `body` is a Composer with `inline` and
`mode="save"`: it draws no outer padding and does not move the toasts.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`author`|text|none (required)|Who wrote it.|
|`authorColour`|a colour from `useRoleColour`|none|The author's role colour on the name. A mentioned or highlighted row draws the name, and its quote's, in `text`. Web kit only so far. Stories: `kit-message-row--role-colours`, `--role-colours-light`.|
|`avatarSrc`, `avatarColour`|image, `#rrggbb`|none|The author's picture and colour.|
|`time`|text|none (required)|The short time shown.|
|`dateTime`|ISO 8601|none|The machine time of `<time>`.|
|`timeLabel`|text|none|The full date and time: read, and shown as the time's tooltip.|
|`continued`|true, false|false|A follow-on from the same author.|
|`mentioned`|true, false|false|It mentions the reader: an accent rail and tint.|
|`highlighted`|true, false|false|The jump target: a stronger accent tint while set.|
|`state`|`sent`, `pending`, `failed`|`sent`|Pending is dimmed and busy, "Sending…". Failed says "Not sent".|
|`failedReason`|text|none|Why it failed, shown in place of "Not sent".|
|`retrying`|true, false|false|A retry is on its way: Retry is busy and ignores presses.|
|`edited`, `pinned`|true, false|false|"(edited)" and the pin mark after the time.|
|`tag`|text|none|A small neutral pill after the name ("APP"), so a post by an integration is not taken for a person's. It is part of the row's name. A follow-on row draws no header, so no pill.|
|`quote`, `body`, `attachments`, `reactions`, `footer`|kit pieces|none|The slots, in that order. Reactions wrap. `body` is a MessageText, or an inline Composer to edit.|
|`actions`|IconButtons|none|The hover and focus toolbar (compact and wide; never on a device that cannot hover).|
|`onOpenActions`|function of `{ via, x, y }` (`touch`, `pointer`) or `{ via }` (`keyboard`)|none|Long press, right-click or the context-menu key, and where.|
|`onOpenAuthor`|function|none|The name and avatar open the profile.|
|`onRetry`, `onDelete`|function|none|Retry and Delete on a failed row.|
|`focus`|`tabStop`, `onKeyDown`, `onFocus`|none|The list's roving focus.|

Stories: `kit-message-row--states`, `kit-message-row--states-light`,
`kit-message-row--states-tinted`, `kit-message-row--long-content`,
`kit-message-row--long-content-light`, `kit-message-row--actions`,
`kit-message-row--actions-light`, `kit-message-row--editing`,
`kit-message-row--editing-light`, `kit-message-row--toolbar-tab-order`. Native, for the tag: `kit-message-row-tag`,
`kit-message-row-tag-light`.

**Native.** `tag` is a `Pill` at its small size, on the row's surface, drawn in
the header between the name and the time. The name gives way with an ellipsis
before the tag or the time does, so a long name never pushes them off the row.
A continued row has no header, so no tag is drawn; the row's accessible name
still carries it ("Deploy bot, APP, 8:19 PM"), so a reader hears it on every
post. The web gets the same prop in a follow-up.

`focus` is a `RowFocus` (the row's `FocusHandle`, from the list,
and `tab_stop`); the list moves focus between rows. The row's controls read
`RowTabScope`, the native `RowTabScopeContext`: the kit's Button and IconButton
and the chat pieces skip Tab outside the list's Tab stop row and a row focus is
in, and a control in a slot that is not a kit piece reads
`RowTabScope::active(cx)`. The toolbar (and a continued row's gutter time)
shows on hover and while focus is in the row, which includes a Menu opened
from the toolbar. `onOpenActions` gets `OpenActionsRequest::Pointer` with the
window position for a right-click and `Keyboard` for Enter, the Menu key and
Shift+F10 on the row itself; the desktop has no long press, so `Touch` is never
sent.

### MessageText

A message's words, drawn from segments the chat data layer has already parsed.

**Use it when** you show the body of a message, a quote or a search result.

**Do not use it when** you show text you wrote for the interface. Use Text.

The segment kinds are `text` (with `bold`, `italic`, `strike`), `code`,
`codeBlock`, `link` (with the same `bold`, `italic`, `strike`, so a link in a
bold span stays bold), `mention` (`user`, `role`, `channel`, `everyone`; `me`
when it is of the reader, `unavailable` when the reader cannot open it) and
`emoji` (a community's custom emoji, `:name:` when it has no image). It is
`dir="auto"`, keeps line breaks, and wraps an unbroken run instead of
overflowing. Italic is Figtree's own italic face.

Only `http` and `https` links are links; any other address is drawn as text.
A link always shows its own address: there are no masked links, so a label
cannot point somewhere else. What is shown is the parsed address as the parser
writes it, never decoded: a lookalike host reads as punycode
(`xn--pple-43d.com`, not `аpple.com`), and a space, an invisible character or a
bidi control in the path stays `%xx`. An address with a user name or password
(`https://bank.example@evil.example/`) is drawn as text, not a link.

A user mention is a button when `onMention` is given; a channel mention with an
`href` is a link whose plain click calls `onMention`. Only an app-internal
`href` is followed: a hash route (`#/c/clips`) or a path with one leading slash
(`/c/clips`), with no `//` and no `.` or `..` segment in the path. Anything else
(`//host`, `/.//host`, `data:`, `https:`) draws the mention as text that is not
a link. A mention of the reader adds ", mentions you" to its
name. Code uses the platform's monospace font. Emoji-only
messages are drawn at text size, as in the classic chat.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`segments`|a list of segments|none (required)|The words.|
|`onMention`|function of the mention|none|A mention was pressed.|

Stories: `kit-message-text--segments`, `kit-message-text--segments-light`,
`kit-message-text--segments-tinted`.

**Native.** GPUI lays a paragraph out as one run of text, so a link or a
pressable mention is not an element: each gets a hidden focusable node over its
first line, with the link's or the mention's name, so Tab and a screen reader
reach it and Enter or Space follows it; its focus ring is drawn around its
words on every line. A link is pressable only with `on_link`, which gets the
checked address: the screen decides where it goes (a message on this server, or
the browser), and the kit never opens anything itself. A `\` in an address is
written `%5C`. There is no text selection in
the native MessageText yet: the old message list's selection stays until the
chat screen is converted (B13). A channel mention with an internal `href` is
pressable only with `on_mention`: the kit has no router. Inline code is drawn
at the body size (a run cannot change size), the text is laid out left to
right (GPUI has no bidi), and a custom emoji whose picture cannot be drawn is a
quiet square rather than its `:name:`. A custom emoji shows its `:name:` as a
Tooltip on hover, in a message list's rows too: an empty box over it, with no
press of its own, so selecting text and following a link beside it work as
before. A standard emoji has no tooltip.

### ActionArea

A compact custom row or block whose whole area is one button that offers
actions on what it shows.

**Use it when** a row's shape does not fit ListRow (a person listed under a
voice room, with marks at its end) and pressing it only offers actions.

**Do not use it when** the row opens something or has a second line: use
ListRow with `onOpenActions`. Do not put controls inside it.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|required|The button's accessible name: what pressing it offers.|
|`onOpenActions`|a function|required|Called for a click, a right-click, a touch long press, Enter, Space, the context-menu key and Shift+F10, with `via`, the point for a pointer or a finger, and `anchor`, as ListRow's. Open a Popover or Menu there, or a Sheet on a touch-first device.|

It draws only the hover tint and the focus ring. Stories:
`kit-action-area--default`, `kit-action-area--light`. Web kit only; the
desktop kit's rows take a right-click on their own wrapper.

## Divider

A hairline across a sheet, between two groups of its rows (Android kit only so far).

**Use it when** a sheet's next group of rows is about something else.

**Do not use it when** a section heading alone says it, or in a message list (use
ListSeparator).

## ListSeparator

A break in a list of messages.

**Use it when** a new day starts (`day`: "Today") or the unread messages start
(`unread`: "New").

**Do not use it when** you head a group in a list of channels or people. Use a
section heading.

It is a `separator` named by its label. A long label is cut with an ellipsis.
Both variants are one text line with a hairline through it, 20 px tall in all:
the line the list reserves is the line drawn. The day's rule is the hairline
ink with its name centred on it in the secondary ink, the background behind
the name only so the rule breaks around it; the unread's rule runs to its name
at the end, both in the accent ink. No pill, no fill.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`variant`|`day`, `unread`|none (required)|A hairline with the day's name centred on it, or an accent line with its name at the end.|
|`label`|text|none (required)|The name, and the separator's name.|

Stories: `kit-list-separator--variants`, `kit-list-separator--variants-light`,
`kit-list-separator--variants-tinted`.

### ReactionChip

One reaction under a message: the emoji and how many reacted with it.

**Use it when** you show a reaction the reader can add or take back.

**Do not use it when** you show a status or a role. Use Pill. The quick
reactions and the picker are the screen's.

A toggle button, pressed when it is the reader's (an accent ring and tint, so
not by colour alone). Its name is "Laugh reaction, 4". Counts up to 999 are
drawn in full, above that in a compact form ("1.3K"); the name keeps the exact
count. Pill was not made a toggle: it is a static tag and has no pressed state.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`emoji`|text|none (required)|The emoji, or a custom emoji's `:name:` as its fallback.|
|`src`|image|none|A custom emoji's image.|
|`label`|text|none (required)|What it is, in words, for its name.|
|`count`|number|none (required)|How many reacted.|
|`mine`|true, false|false|The reader reacted with it.|
|`onToggle`|function|none (required)|Adds or removes the reader's reaction.|
|`aria-disabled`|true, false|false|The reader may not react: focusable, named, a press does not toggle.|
|`onUnavailablePress`|function|none|An unavailable chip was pressed: say why (`useAnnounce`).|
|`onShowPeople`|function|none|Shows who reacted (the screen's list): a touch long press, a right-click, or the context-menu key or Shift+F10 on the chip. A plain press still toggles; the row's actions do not open. Works on an unavailable or busy chip.|
|`busy`|true, false|false|The toggle is on its way: `aria-busy` and `aria-disabled`, presses ignored.|

Stories: `kit-reaction-chip--states`, `kit-reaction-chip--states-light`,
`kit-reaction-chip--states-tinted`.

**Native.** `aria-disabled` is `unavailable(true)`. Who reacted is asked for by
a right-click, the Menu key or Shift+F10: the desktop has no long press.

### Composer

The chrome of a message composer.

**Use it when** the reader writes a message, a reply or an edit.

**Do not use it when** you need a form field. Use TextField.

A field that grows to a cap and then scrolls (`keyboard` 2 lines, `phone` 4,
`desktop` 10), a leading attach button, a trailing `emoji` slot and Send. Enter
sends and Shift+Enter starts a line (off on touch with `submitOnEnter`); text
being composed with an input method never sends, including the Enter that
picks a candidate in Safari (`isComposing` or `keyCode` 229). While an input
method composes no key reaches the screen's `onKeyDown` either (Escape closes
the candidate list, it never cancels a reply or an edit). Otherwise the
screen's `onKeyDown` runs first and can take a key with `preventDefault`. Send is never
disabled: with nothing to send it reads as unavailable (`onSendUnavailablePress`
can say why), and while `sending` it is busy, while the field stays editable.
An unavailable attach button is focusable and `aria-disabled`, and
`onAttachUnavailablePress` says why. A `banner` strip says it is a reply or an
edit and has a cancel button. A `notice` takes the place of the field when the
reader cannot write. It keeps toasts clear of itself.

In a narrow box (a side panel, a 320 px phone: under 252 px inside the field
box, measured on the box itself, not the window) the text takes a row of its own
above the buttons. Without any button it stays one row. The placeholder is one
line, cut with an ellipsis. Both kits do this.

`mode="save"` is for editing a message: the button is "Save changes" with a
check. `inline` draws it inside a message row (the row's `body`): no outer
padding, and it does not keep toasts clear of itself, so an editor mid-list or
scrolled out of view does not move the toasts. Inline in save mode there is no
Save button: a small line under the field says "escape to cancel • enter to
save" (Discord's), and its words "cancel" and "save" are text buttons
("Cancel editing", "Save changes"); without `submitOnEnter` (touch) it reads
"Cancel • Save". `onCancel` is its cancel.

`counter` is the characters left before the server's message limit, drawn in
the meta type beside Send (inline in save mode, at the end of the hint line),
with its words for a screen reader ("212 characters left", "27 characters over
the limit"). The screen passes it only in the last tenth of the limit (Discord's
rule) and counts the way the server does (`messageTextLength` in
`shared/src/messageLimits.ts`, over the spans the draft sends); a negative count
is over the limit, in the danger colour, and the screen passes
`canSend={false}` with it.

`onPasteFiles` gets the files among what was pasted into the field (a picture, a
copied file); plain text pastes as usual. `dropTarget` draws the composer as
where dragged files go (a dashed accent outline over it with the label); the
drag events belong to the conversation (ChatPane's `dropZone`).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|The field's name and placeholder: "Message #general".|
|`placeholder`|text|`label`|A different placeholder.|
|`value`, `onChange`|text, function|none (required)|The draft.|
|`onSubmit`|function|none (required)|Send, or save.|
|`mode`|`send`, `save`|`send`|"Send message" with the Send icon, or "Save changes" with a check.|
|`inline`|true, false|false|Inside a message row: no padding, no toast clearance.|
|`canSend`|true, false|text not blank|Whether there is something to send.|
|`onSendUnavailablePress`|function|none|Send was pressed with nothing to send: say why.|
|`sending`|true, false|false|Send is busy.|
|`counter`|a number|none (hidden)|Characters left near the limit; negative is over it, in danger.|
|`submitOnEnter`|true, false|true|Enter sends.|
|`onKeyDown`|function|none|The screen's keys, first.|
|`onCaretMove`|function|none|The caret or selection moved (typing, keys, a tap): a suggestion list follows it.|
|`cap`|`keyboard`, `phone`, `desktop`|`desktop`|How far the field grows.|
|`onAttach`|function|none|Shows the attach button.|
|`attachUnavailable`|true, false|false|The attach button is `aria-disabled` and does not call `onAttach`.|
|`onAttachUnavailablePress`|function|none|The unavailable attach button was pressed: say why.|
|`emoji`|IconButtons|none|The emoji (and GIF) buttons. On Android it is one emoji button: its panel has Emoji and GIFs tabs (segmented Tabs, GIFs only when the server offers GIF search and not while editing), as Discord's phone app does.|
|`onCancel`|function|none|Inline save mode: the hint's "cancel".|
|`onPasteFiles`|function|none|Files pasted into the field.|
|`dropTarget`|`active`, `label`|none|Files are dragged over the conversation: the drop look.|
|`banner`|`kind` (`reply`, `editing`), `title`, `detail`, `cancelLabel`, `onCancel`|none|The reply or editing strip.|
|`notice`|`text`, `icon`, `action` (`label`, `onClick`, `busy`)|none|Replaces the field. `action` is a way out, a small soft Button at the end of the notice (Unblock in a 1:1 DM with someone the reader blocked); `busy` shows its spinner.|
|`attachments`|kit pieces|none|The tray of queued files.|
|`popup`|`listId`, `activeId`|none|A suggestion list is open: the field is its combobox input.|
|`suggestions`|a SuggestionList|none|The open list, drawn over the conversation just above the composer, across its width. Not under a `notice`.|

Stories: `kit-composer--states`, `kit-composer--states-light`,
`kit-composer--states-tinted`, `kit-composer--at-cap`,
`kit-composer--at-phone-cap`, `kit-composer--at-keyboard-cap`,
`kit-composer--mention-list`, `kit-composer--mention-list-light`,
`kit-composer--mention-list-tinted`, `kit-composer--mention-list-loading`,
`kit-composer--counter`, `kit-composer--counter-light`; inline
editing in a row: `kit-message-row--editing`.

Inside a MessageRow (inline editing) the field owns its keys: ↑, ↓, Home, End
and Escape move its caret or cancel the edit and never reach the list's roving
focus.

**Native.** `Composer::new(id, label, state)` takes the screen's
`Entity<TextareaState>`: the draft, caret, undo and input method stay with the
screen, and the composer sets how far the field grows (`cap`, from
`semaphore_design::chat::cap_rows`). `value`/`onChange` are that state, and
`onKeyDown` is `on_key`: it gets a `ComposerKey` (↑, ↓, Enter with or without
Shift, Tab, Escape), taken with `capture_action` before the field's own
handlers, and returns true to claim the key. While the field has marked text
(an input method composing) neither `on_key` nor a submit runs. `onCaretMove`
is `on_caret_move`, called when the field's text or selection changes.
`dropTarget` is `drop_target(label)`, given while files are over the
conversation (ChatPane's `on_files_over`); `emoji`, `attachments` and
`suggestions` take elements. `attach_unavailable` and Send with nothing to send
read as unavailable, but `onSendUnavailablePress`, `onAttachUnavailablePress`
and `onPasteFiles` are web kit only so far, and so is `popup` (the field's
`aria-activedescendant`; the native list marks its active option selected).
Toasts stay clear of it through the layout templates (the `ToastRegion` sits
above what is pinned to the pane's foot), so it has no clearance of its own. Stories: `kit-composer-states`, `kit-composer-states-light`,
`kit-composer-states-tinted`, `kit-composer-mention-list`,
`kit-composer-mention-list-light`, `kit-composer-mention-list-tinted`,
`kit-composer-mention-list-loading`, `kit-composer-at-cap`,
`kit-composer-at-phone-cap`, `kit-composer-at-keyboard-cap`.

### JumpToLatest

The floating control that takes the reader back to the newest message.

**Use it when** the reader has scrolled away from the bottom of a message list.

**Do not use it when** you need a button in the page. Use Button.

It places itself centred, `lg` above the bottom edge of its positioned
container (the list region), over the rows. With `newCount` it reads "3 new"
in the accent (above 99, "99+ new"); its name is "Jump to latest, 3 new
messages".

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`onJump`|function|none (required)|Go to the newest message.|
|`newCount`|number|none|Messages that arrived while away.|
|`busy`|true, false|false|Loading the latest: `aria-busy` and `aria-disabled`, presses ignored.|

Stories: `kit-jump-to-latest--states`, `kit-jump-to-latest--states-light`,
`kit-jump-to-latest--states-tinted`.

### UnreadBar

The bar across the top of a message list that says how much is new since the
reader last read it.

**Use it when** a conversation opened with unread messages and the first of
them is above the screen (Discord's "new messages since" bar).

**Do not use it when** the reader has scrolled away from the newest message.
Use JumpToLatest.

The list places it across its top edge, a small gap in from the sides, over the
rows. It is one line on the accent fill in the ink that reads on the accent,
with a `sm` Soft Button "Mark as read" at the end. A long label is cut with an
ellipsis. A tap anywhere else on it goes to the first unread message: its name
is the label, and its action "Jump to the first unread message". It shows while
the unread divider (ListSeparator `unread`) is above the screen or not loaded,
until the reader has been at the newest message or marks the conversation
read: reading on below the divider, it takes them back to it. On the web,
where a conversation opens at its newest message, it goes for good once the
divider has been on screen; Escape takes the divider away too, whether or not
the bar is showing. The label is "1 new message since 3:42 PM", "12
new messages since yesterday", or "40 new messages" when the time of the first
unread message is not known, with the time as a list writes it ("Yesterday" in
lower case here). The GPUI list remembers that time once it has had the
message's place, so it shows the bar only while the message is above the rows on
screen, also after the last one read is deleted or unloaded.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|How many are new, and since when.|
|`onJump`|function|none (required)|Go to the first unread message.|
|`onMarkRead`|function|none (required)|Mark the conversation read to its newest message; the divider goes.|

Stories: `kit-unread-bar` (Android: dark, light and tinted, short and long
labels); web `kit-unread-bar--states`, `--states-light`, `--states-tinted`;
native `kit-unread-bar-states` (dark, light and tinted), `messages-unread-bar`
and `messages-unread-bar-unloaded`.

### SeenLine

"Seen by" under the reader's own newest message in a direct message: who has
read it.

**Use it when** a DM's newest sent message of the reader's has been read by
someone in it.

**Do not use it when** nobody has read it yet, the message is still sending,
the list is away from the newest messages, or the conversation is a channel or
a thread: draw nothing.

One line in the message's column, under its reactions and thread link: an
`xs` Eye icon, then "Seen by" and the first two readers' names ("Seen by Ava,
Ben"), then "+N" for everyone else, all in `small` secondary text. The names
are cut with an ellipsis when they don't fit; "+N" never is. Its accessible
name is the whole line in words ("Seen by Ava, Ben and 3 more"). Readers are
listed earliest first. The full list (up to 15 names, then "+N more") shows on
hover on desktop and in a Sheet on a tap on Android, where the line is a button
only when more than one person has read the message.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`names`|text|none (required)|"Seen by" and the first two names.|
|`more`|text|none|"+N": the readers not named.|
|`label`|text|`names` and `more`|What a screen reader says.|
|`onShow`|function|none|Show everyone who read it (Android's Sheet); without it the line is not a button.|

Both native clients draw it the same way. Desktop draws it in its message list
(`semaphore-ui/src/messages/seen.rs`, `SeenLine`, and `row.rs`'s
`render_seen`, with the full list in a tooltip); Android has it in the Compose
kit (`kit/chat/ChatBits.kt`). The web marks each read message of the
reader's with an eye and a tooltip (`SeenByTooltip`), outside the kit. Who has
read it is core's `seen_by`.

Stories: `kit-seen-line` (Android), and the screens' `screen-chat-dm-seen*`.

### PanelPane

A screen's right panel that fills its region and is not a conversation (the
chat's search): a header (its heading and Close) and an optional fixed `top`
(a search field, a scope switch), then a body that is the only part that
scrolls, so the heading and the field stay in view over a long list. It goes in
the right region in `rightFill` mode (an island with no padding at wide, a
filling Sheet below wide) and brings the padding itself, lined up with
ChatPane's header.

**Use it when** a right panel has a header and controls above a long list. **Do
not use it** for a conversation (ChatPane) or for a short panel that can scroll
whole in a padded island (the pinned messages).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`header`|kit pieces|none (required)|The panel's header: its heading and Close.|
|`top`|kit pieces|none|Fixed under the header: a field, Tabs.|
|`children`|kit pieces|none (required)|The body. Only it scrolls.|

Stories: `kit-panel-pane--scrolling`, `kit-panel-pane--scrolling-light`,
`kit-panel-pane--short`.

**Native.** `PanelPane::new(id, header)` with `.top(...)`, `.child(...)` and
`.track_scroll(&handle)` (for bringing a focused row into view), and
`.list_label(...)` to make the body a named list. `ThreeIslands::right_fill`
is `rightFill`. The native pinned messages use it too: below wide the side panel
is a Drawer whose body needs the panel to bring its own scrolling region.

### ChatPane

A conversation inside the centre island: its header at the top, the message list
filling what is left, and the composer under it. The list region is the
positioned container the floating parts place themselves in: the typing line at
its bottom (over the room the list core keeps under its last row) and
JumpToLatest. It also holds the polite live region that says new messages the
reader cannot see. A screen never positions these itself.

**Use it when** you build a channel, DM or thread conversation. **Do not use it**
for a list that is not messages.

A split call never gets less height than its content needs (its header and
controls), however short the window: the list gives up room first (web only so
far).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`header`|kit pieces|none|The conversation's header (Back, its name, buttons).|
|`list`|a message list|none|The list. Only it scrolls.|
|`state`|kit pieces|none|In the list's place, centred: skeleton rows, empty, no access, an error with Try again.|
|`typing`|a TypingLine|none|Floats at the bottom of the list region.|
|`jump`|a JumpToLatest|none|Floats over the bottom of the list region.|
|`announcement`|text|none|Said politely, never shown ("2 new messages from aiko").|
|`composer`|a Composer|none|Under the list.|
|`cover`|a ChatPane|none|A second conversation over this one, filling the pane (a thread over its channel). This one stays mounted underneath (its scroll and draft kept) but hidden and inert, and says nothing, until the cover goes.|
|`dropZone`|`onDragEnter`, `onDragOver`, `onDragLeave`, `onDrop`|none|Files dropped anywhere on the conversation (the shared drop zone's handlers); not while covered.|

Stories: `kit-chat-pane--conversation`, `kit-chat-pane--conversation-light`,
`kit-chat-pane--conversation-tinted`, `kit-chat-pane--with-composer`,
`kit-chat-pane--covered`, `kit-chat-pane--covered-light`,
`kit-chat-pane--long-history` (2,000 rows on the list core: the performance check).

**Native.** The drop zone is `on_drop_files` (the paths) and `on_files_over`
(true while files are over the conversation, false when they leave or drop).
Under a `cover` the conversation is still rendered and laid out but not
prepainted or painted, so it is not drawn, focusable, pressable or in the
accessibility tree; a list that must keep its scroll under the cover keeps its
`ListState` or `ScrollHandle` in the screen. A covered conversation still lays
out, so the screen should not leave animated states (spinners, progress) under
a cover. `announcement` is a polite live
node, silent under a cover. `kit-chat-pane-long-history` draws its 2,000 rows in GPUI's `list`
with roving focus (the last row is the Tab stop; the arrows move it).

### MessageQuote

The message a reply answers, above the reply's words (MessageRow's `quote`): the
author and one line that gives way with an ellipsis. With `onOpen` it is a
button named "Reply to aiko: …" that shows the original (a jump in the list).
A deleted original reads "Original message was deleted" and opens nothing.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`author`|text|none|Who wrote the original. Without one (the app can't know it) the line stands alone; web kit only so far.|
|`app`|true, false|false|The original is a webhook's post: "(APP)" follows the name, and a long name is cut before it, never with it. Desktop takes the word itself (`mark`), Android `MessageQuoteItem.mark`, both from core's `author_mark`.|
|`authorColour`|a colour from `useRoleColour`|none|The author's role colour on the name. Not drawn inside a mentioned or highlighted row. Web kit only so far.|
|`line`|text|none (required)|One line of it.|
|`deleted`|true, false|false|The original is gone.|
|`onOpen`|function|none|Shows the original.|

Stories: `kit-message-quote--states`, `kit-message-quote--states-light`,
`kit-message-quote--states-tinted`.

### AttachmentTile

A file sent with a message (MessageRow's `attachments`). An `image` is drawn in
a box sized from its known width and height, shrunk to fit 320 by 240 (240 by
160 when the size is unknown), so a picture that arrives late never moves the
list; the picture loads lazily and pressing it opens the image (the screen's
MediaViewer). A `video` gets the same box with its still (`poster`) and Play
("Play video clip.mp4, 12 MB"); an `audio` file is a row with Play ("Play audio
voice-note.ogg, 420 KB"). Nothing plays, and nothing is fetched, until it is
pressed: `onOpen` asks the screen for the address, and once the screen gives it
as `src` the tile becomes the browser's own player in the same place and
starts; when Play had focus, focus moves to the player. Any other `file` is a row with its name and size; pressing it
downloads the file. While `busy` presses are ignored (the control stays
focusable). A picture from another site (a GIF someone linked) is `remote`: it
loads without a Referer, though the site still sees the reader's address.

A file on its way uses the same tile. Queued in the composer's tray it has no
`onOpen` (nothing to press: a group named "notes.txt, 2 KB"), a thumbnail in
the paperclip's place when it is a picture (`src` on a `file`), and a Remove
button (`onRemove`, "Remove notes.txt"). Uploading under a pending message it
has a bar (`progress`, "Uploading notes.txt") and, when the upload failed, the
reason in the danger tone with Retry (`error`, `onRetry`, "Retry uploading
notes.txt"). A name too long for the row is cut, so that Remove and Retry stay
on screen.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`kind`|`image`, `video`, `audio`, `file`|none (required)|A picture, a video, an audio file, or a file row.|
|`name`|text|none (required)|The file's name.|
|`detail`|text|none|Its size, written for people ("2.4 MB").|
|`src`|image or media address|none|The picture (a preview); a quiet fill until it is known. On a `video` or `audio`, the address to play: given, the tile is the player.|
|`poster`|image|none|A video's still, under Play.|
|`remote`|true, false|false|The picture comes from another site: no Referer.|
|`onLoadError`|function|none|The picture could not be drawn: the screen may draw something else (a GIF falls back to its link).|
|`width`, `height`|pixels|none|The image's own size: the box is sized from them.|
|`onOpen`|function|none|Opens the image or downloads the file. Without it the tile is not pressable (a queued file).|
|`fill`|true, false|false|A `video` takes the whole width of its container at 16:9 instead of the 320 by 240 box. Use it in a card that is the video's own (a clip library). Do not use it in a message row. Web kit only so far.|
|`busy`|true, false|false|The open or download is on its way.|
|`onRemove`|function|none|A Remove button beside the tile.|
|`progress`|0 to 100|none|An upload bar under the tile.|
|`error`|text|none|The upload failed: shown in place of `detail`, in the danger tone.|
|`onRetry`|function|none|With `error`: Retry.|

Stories: `kit-attachment-tile--states`, `kit-attachment-tile--states-light`,
`kit-attachment-tile--states-tinted`, `kit-attachment-tile--queued`,
`kit-attachment-tile--queued-light`, `kit-attachment-tile--media-states`,
`kit-attachment-tile--media-states-light`,
`kit-attachment-tile--video-fill`,
`kit-attachment-tile--failed-long-name`. Native, for the queued file:
`kit-attachment-tile-queued-thumbnail`, `kit-attachment-tile-queued-thumbnail-light`.

**Native.** A queued file's thumbnail that cannot be drawn gives way to the
paperclip, the same icon a file without one has, so the row never shows an empty
square. Until the screen has the picture decoded it gives no `src`, and the
paperclip shows.

A video or audio file plays through `player`, a builder that gets a
`PlayerSlot` (the box and its corner radius), the pattern of MediaTile's
`video`: the screen brings the player (`semaphore-player`) once the reader has
pressed Play, in place of the web's `src`. `width` and `height` are `size(w,
h)`. `remote` changes nothing (a native request sends no Referer). Queued and
uploading tiles are `on_remove`, `progress`, `error` and `on_retry`. Moving
focus from Play to the player is web kit only so far. Native also has
`kit-attachment-tile-press-to-play`.

With `note` the tile says that in place of what it would show, for a file the
screen has to fetch itself: it has to be asked for, it is loading, or it failed.
`action` names what pressing does ("Tap to load", "Try again", "Save"). A picture
or video keeps its box and a row keeps its height (the note takes at most two
lines), so the list never moves. A box too small for words shows an icon only. Without `onOpen` nothing can be pressed (a file
that is gone).

|Prop|Values|Default|What it does|
|---|---|---|---|
|`note`|text|none|Said in place of the picture, player or size.|
|`action`|text|none|With `note`: what a press does.|

- **Native:** not built yet (web only); the native tile has no `note` or `action`.


### LinkCard

A link's preview under a message (MessageRow's `attachments`): the site with
its icon, the page's title and summary (two lines each at most), and its
picture.

**Use it when** the server has a preview of a link in a message.

**Do not use it when** you show a file (AttachmentTile) or a reply's original
(MessageQuote). Do not use Card for it: Card is a surface for controls, not one
link with a picture.

The whole card is one link that opens in a new tab ("The ridge loop, Trailheads,
opens in a new tab"; natively the card is a link only with `on_link`, which gets
the checked address, and is named "The ridge loop, Trailheads", since the
screen decides where it opens), with no opener and no Referer. Only an http or https
address without a user name is a link (the same check as MessageText); anything
else is drawn as a plain group. The picture sits in a box of fixed shape
(1.91:1, the shape preview pictures are made for), so it never changes the
card's height when it arrives; one that fails leaves the box empty. Both
pictures come from other sites: they load without a Referer, the banner lazily,
and only an address that passes the same check as the link is drawn.
A card that arrives after the message (the server fetches previews later) grows
its row; the message list follows the growth when the reader is at the bottom.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`href`|address|none (required)|The page.|
|`site`|text|none (required)|The site's name or host, with the author when known.|
|`title`|text|none|The page's title.|
|`description`|text|none|The page's summary.|
|`imageSrc`|image address|none|The page's picture.|
|`iconSrc`|image address|none|The site's icon; the link icon without it.|

Stories: `kit-link-card--states`, `kit-link-card--states-light`,
`kit-link-card--states-tinted`.

**Native.** `imageSrc` and `iconSrc` are `image` and `icon`, an image source:
one given by address must pass the link's check (and is drawn at its parsed
address); a picture the screen already decoded is drawn as it is.

### SeenLine

"Seen by" under the reader's own newest message of a direct message: an eye,
who has read it ("Seen by Ava, Ben"), and how many more ("+3").

**Use it when** the server says who has read the reader's newest message in a
DM or group DM.

**Do not use it when** the conversation is a channel, or for another person's
message.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`names`|text|required|"Seen by Ava, Ben". Cut with an ellipsis when it does not fit.|
|`more`|text|none|"+3". Never cut.|
|`tip`|text|none|Everyone, in a tooltip on hover and keyboard focus (with `onShow`).|
|`onShow`|a function|none|A press lists everyone. Without it the line is plain text (one reader: the line says it all).|

Stories: `kit-seen-line--states`, `kit-seen-line--states-light`,
`kit-seen-line--states-tinted`. The desktop client draws it in its message list
and the Android kit has `SeenLine`.

### ChatLine

Something that happened to a conversation, between its messages: a centred
title, sometimes a sentence under it.

**Use it when** the conversation itself has something to say: encryption was
turned on or off, or something waits before it can be read.
**Do not use it when** the break is only a day or the unread mark
(ListSeparator), or the message is about the whole screen (Alert).

| Option | Values |
|---|---|
| `tone` | `accent` (default), `warning`, `neutral`; the words always say it too |
| `variant` | `line` (default): the title between two rules. `card`: a filled block that can hold buttons: side by side where they fit on one line, else stacked, each as wide as the block |

Web kit only so far. Stories: `kit-chat-line--states`, `kit-chat-line--states-light`.

## TypingLine

Who is typing, one quiet line at the bottom of the message list (ChatPane's
`typing`): "aiko is typing…", "aiko and dropbear are typing…", "aiko and 3
others are typing…". It is 32 px tall, the room the list core keeps under its
last row, so it never covers a message. A long name gives way; nothing is drawn
while nobody types.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`names`|list of names|none (required)|Who is typing, first to start first.|

Stories: `kit-typing-line--states`, `kit-typing-line--states-light`,
`kit-typing-line--states-tinted`.

**Native.** The line is a status node named by its words.

### SuggestionList

The suggestions a composer offers while the reader types a mention
(Composer's `suggestions`, with `popup`): a listbox the field drives as a
combobox. Focus never leaves the field: ↑ and ↓ move the highlight (read
through the field's `aria-activedescendant`), Enter or Tab picks and Escape
closes, all in the screen's keys. A press on an option picks it without taking
focus from the field, so the on-screen keyboard stays up. A person shows their
avatar, anything else (`@here`, a mention group) an icon; a long name gives way.
About six rows show, then it scrolls.

**Use it when** a field offers completions as the reader types. **Do not use
it** for a list of actions (use Menu) or a choice in a form (use SelectField).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`id`|text|none (required)|The listbox's id: the composer's `popup.listId`.|
|`label`|text|none (required)|Names the list: "Mention suggestions".|
|`options`|`key`, `label`, `detail`, `avatar` or `icon`|none (required)|The suggestions.|
|`activeIndex`|number|none (required)|The highlighted option, or -1.|
|`optionId`|function|none (required)|Each option's element id (the composer's `popup.activeId`).|
|`onPick`|function|none (required)|An option was pressed.|
|`loading`|true, false|false|Nothing to show yet: a "Loading…" row, `aria-busy`.|

Stories: `kit-composer--mention-list`, `kit-composer--mention-list-light`,
`kit-composer--mention-list-tinted`, `kit-composer--mention-list-loading`.

**Native.** `SuggestionList::new(id, label, options, active_index)` with
`active_index` an `Option<usize>` (the web's -1 is `None`); a `Suggestion` is
`Suggestion::new(key, label)` with `detail`, `avatar(src, colour)` or `icon`.
There is no `optionId`: the field does not point at the active option, which is
marked selected and kept in view as it moves. `loading` gives the list the
description "busy".

## Which overlay

Six components float above the page. Choose by what the thing holds and by
how much it should stop the user. For a message about something that happened,
use Toast or Alert instead.

|Overlay|What it holds|Blocks the rest of the page?|How it closes|
|---|---|---|---|
|Tooltip|A few words of text|No|It closes on its own when the pointer or focus leaves, or on Escape.|
|Menu|A list of actions on one thing|Yes, until it closes|Choosing an item, Escape, a press outside, or Tab.|
|Popover|A small piece of interface: a short form, a picker, a few controls|No|Escape or a press outside.|
|Dialog|A decision that needs an answer|Yes|A button in it, Escape, or a press on the dimmed page.|
|Sheet|Browsing many things, or a longer task|Yes|Its Close button, a button in it, Escape, or a press on the dimmed page.|
|MediaViewer|Pictures, one at a time, filling the screen|Yes|Its Close button, Escape, or a press beside the picture.|

Overlays stack in the order they were opened, and a tooltip sits above all of
them. A Menu, a select list or a Popover that opens from inside a Dialog is on
top of the Dialog, and Escape closes the innermost layer first. A layer opened
from inside another closes with it: when the Dialog closes, the Popover open in
it closes too, and its `onClose` is called. Nothing in a screen sets a layer
number, and no screen handles Escape or a press outside for an overlay: the
overlay stack does (see [Overlay stack](behaviour.md#overlay-stack)).

Inside a Dialog, a Popover, Tooltip, Menu or select list is drawn within the
Dialog, so its focus trap lets focus into them. The other way round, a Dialog
opened from a Popover works too (and the Popover stays open under it).
## Menu

A short list of actions that opens from a control, such as a "More" button.

**Use it when** the user picks one action to do to a thing: rename, copy a link,
delete.

**Do not use it when** the user picks a value for a field (use SelectField), or
when the panel needs controls other than actions (use Popover). A Menu closes
after one choice.

The menu opens from an `anchor`, which is the element that opened it. Each item
has a label and does one thing when chosen. An item may have an icon, keyboard
shortcut keys shown as KeyCaps, a `danger` tone for a destructive action, and a
disabled state. A divider groups items. Put the destructive item last, apart
from the rest.

A **row** entry is a line of small square items side by side, such as the quick
reactions on top of a message's menu. It has an `id`, a `label` that names the
group ("Quick reactions") and a list of items; each item shows a `glyph` (an
emoji) and keeps its `label` as its name ("React with thumbs up"). An item in a
row may be `selected` ("Remove your thumbs up reaction"): it is drawn with the
accent border and tint and announced as on, and choosing it does what its
`onSelect` says. The row is one stop in the Up and Down order, Left and Right
move inside it (and wrap at its ends, skipping an item that is disabled), and
Enter chooses and closes. **A menu never opens with focus in a row**: on the
web focus starts on the first ordinary item that is not disabled (Reply in the
message menu), so a row on top is one Up away, and Home goes to it. A row's
items act at once, and the Enter that follows a right-click, or a held Enter
that opened the menu, must not post a reaction. With no ordinary item to start
on, focus goes to the menu itself and the arrows lead into it. A held Enter or
Space chooses nothing anywhere in the menu. The native kit does the same; it
knows a held key only where GPUI marks repeats (Wayland and Windows, not X11).
A row never wraps: when it is wider than the menu would be, the menu grows. A row with
no items draws nothing and is not a stop. On a touch screen the web's squares
are `layout.touchTarget`. The message menu (a pointer's; a phone's Sheet has
its own) puts the quick reactions in a row on top.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`open`|true, false|none (required)|Whether the menu is showing.|
|`anchor`|the element it opens from|none (required)|Where the menu sits.|
|`onClose`|a function|none (required)|Called when the menu should close.|
|`label`|text|none (required)|Names the menu for screen readers.|
|`items`|a list of entries|none (required)|Each entry is an item or a divider. See below.|
|`placement`|`bottom-start`, `bottom-end`, `top-start`, `top-end`|`bottom-start`|Which side of the anchor, and which edge it lines up with.|

An item has an `id`, a `label` and an `onSelect` function, and optionally an
`icon`, a `shortcut` (a list of keys, one KeyCap each), a `tone` (`default` or
`danger`) and `disabled`. A divider is an entry with an `id` and `divider` set
to true.

Stories: `kit-menu--open`, `kit-menu--placements`, `kit-menu--open-light`,
`kit-menu--open-tinted`, `kit-menu--reaction-row`, `kit-menu--reaction-row-light`,
`kit-menu--reaction-row-unavailable`, `kit-menu--reaction-row-empty`,
`kit-menu--reaction-row-others-unavailable`. Native, for
the row: `kit-menu-reaction-row`,
`kit-menu-reaction-row-light`, `kit-menu-reaction-row-narrow`,
`kit-menu-reaction-row-unavailable`, `kit-menu-reaction-row-empty`,
`kit-menu-reaction-row-opened-focused`, `kit-menu-reaction-row-only`,
`kit-menu-reaction-row-selected-focused`,
`kit-menu-reaction-row-selected-focused-light`.

## Popover

A small floating panel tied to a control. It holds a little interface of its
own.

**Use it when** the user needs a few controls close to the thing they act on:
an emoji picker, a short form, a set of filters.

**Do not use it when** the content is a list of actions (use Menu), a few
words of explanation (use Tooltip), or a decision the user must answer before
going on (use Dialog). A Popover may open from a control inside a Dialog: it is
drawn within the Dialog and takes focus there.

A Popover does not block the page. It has no dimmed backdrop, and the page
behind it can still scroll. It is opened from an `anchor`, the element that
opened it. It must always have a `label`, which names the panel for screen
readers. The panel flips to the other side of the anchor when there is no room.
Give `point` and it opens at that viewport point instead, as a right-click at
the cursor does; the anchor is still the opener, and focus returns to it. The
panel follows the anchor's scroll parents, so it moves with the page as they
scroll, and a press on the anchor then counts as a press outside and closes it,
as it does for a Menu at a point.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`open`|true, false|none (required)|Whether the popover is showing.|
|`anchor`|the element it opens from|none (required)|Where the popover sits. Focus returns to it on close.|
|`point`|`{ x, y }`, in viewport pixels|none|Opens at this point instead of beside the anchor (a right-click at the cursor). The anchor is still the opener, and the panel follows its scroll parents.|
|`onClose`|a function|none (required)|Called on Escape and on a press outside.|
|`label`|text|none (required)|Names the panel for screen readers.|
|`placement`|`bottom-start`, `bottom-end`, `top-start`, `top-end`|`bottom-start`|Which side of the anchor, and which edge it lines up with.|
|`padding`|`none`, `md`, `lg`|`md`|The space inside the panel. Use `none` when the content brings its own, such as a list of rows.|

Other overlays can open from inside a Popover: a select list, a Menu or a
Dialog. A press or an Escape in them belongs to them. The Popover closes only
when the press or the key is outside all of them. A tall Popover has no maximum
height; keep its content short.

Stories: `kit-popover--open`, `kit-popover--open-compact`,
`kit-popover--open-light`, `kit-popover--inside-dialog`,
`kit-popover--at-point`.

## Tooltip

A few words of text that name or explain a control.

**Use it when** a control shows only an icon and a short name helps, or when a
control needs one line of explanation. An IconButton brings its own. In the
native kit so do an icon-only PillButton and a row's icon-only menu items; an
icon that alone carries meaning (muted, pinned, private) takes one through
`tipped_mark`. On the web so do a Button given `tip` (one that shows only an
icon or emoji) and an Icon with a `label`, or with a `tip` when it alone
carries meaning that is named elsewhere (pinned, private).

**Do not use it when** the text is long, holds a link or a button, or is the
only place a piece of information lives. A Tooltip holds text only. Make it a
few words. People on touch screens never see tooltips. So a tooltip repeats or
explains what the control is called. It never carries something the user must
know. Put that on the page, or in a Popover.

A Tooltip wraps one control. The control keeps its own name for screen readers.
The tooltip adds its text as a description while it is showing. It is added to
the element that takes focus (the input of a field, the button of a Switch) and
sits beside any description the control already has, such as helper text.

A wrapping Tooltip on a disabled control will not show: a disabled control
takes no focus, and some browsers send it no pointer events. Put that text
beside the control instead. (An IconButton's own tooltip does show on hover
while disabled.) The panel cannot be hovered, so it closes as soon as the
pointer leaves the control. That is fine for a few words; it is one more reason
not to put more in it. A tap on a text field never opens it.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|The text. Never anything clickable.|
|`placement`|`top`, `bottom`, `left`, `right`|`top`|Which side of the control. It moves to the other side when there is no room.|

Stories: `kit-tooltip--shown`, `kit-tooltip--long-label`,
`kit-tooltip--shown-light`.

## Dialog

A box that interrupts the screen to ask for a decision.

**Use it when** the user must answer before going on: confirm a deletion, give a
name, accept a choice. It is the modal for a decision. It dims the page and
nothing behind it can be used until it closes.

**Do not use it when** the information can sit on the page (use Alert), when it
is a passing notice (use Toast), or when the user can carry on without
answering (use Popover).

Rules for the actions:

- Put the safe action first, such as "Cancel". Focus starts on the first action,
  so a stray Enter does the safe thing (unless `initialFocus` names a field). On a phone the buttons stack in the same
  order, with the safe action on top.
- A destructive confirmation names what will be lost, in its title or its
  description: "Delete #general?", "This removes 214 messages for everyone."
  A bare "Are you sure?" is not enough.
- Use a Button with the `danger` variant for the destructive action.

The parent decides whether the dialog closes. `onClose` is called on Escape and
on a press on the dimmed page, and the dialog stays open until `open` is false.
`onClose` says why: `'escape'` or `'scrim'`, which the parent may refuse (unsaved
changes), or `'parentClosed'`. A dialog opened from inside another layer (a
Popover, say) closes when that layer closes; then `onClose('parentClosed')` is a
notice, not a request: the dialog is already closed whatever `open` says, so set
`open` to false, even when there are unsaved changes.

A select list, a Menu, a Popover or a Tooltip may open from inside a Dialog.
Escape closes that layer first and the Dialog on the next press. The dialog has
the role `dialog`, not `alertdialog`, so a scrim press closes a destructive
confirmation too; keep the safe action first.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`open`|true, false|none (required)|Whether the dialog is showing.|
|`onClose`|a function, given `'escape'`, `'scrim'` or `'parentClosed'`|none (required)|Called on Escape, on a press on the dimmed page, and when the layer it was opened from closes.|
|`title`|text|none (required)|Names the dialog. It is the heading.|
|`description`|text|none|A line under the title that says more.|
|`children`|content|none|The body, such as a field. It sits between the description and the actions.|
|`actions`|Buttons|none (required)|The buttons, safe action first.|
|`initialFocus`|a ref|none|Where focus starts instead of the first action, for a dialog whose first step is in its body (a field to type in). GPUI: `focus_body()`, and `aria_note` adds a body line to what describes the dialog.|
|`size`|`sm`, `md`, `lg`|`sm`|The width. `sm` is 400 pixels, `md` is 560 and `lg` is 1000 (a dialog built around a video or a timeline; web kit only so far). On a narrow screen the dialog keeps the page gutter on both sides.|
|`scroll`|`dialog`, `body`|`dialog`|What scrolls when the content is taller than the screen: the whole box, or (`body`) only the content, so the title and the actions stay in view. Use `body` for a long form with a Save. Web only so far; Android's `scroll` is `body`, and the whole box scrolls where the screen is too low for the content to keep a readable height.|

Stories: `kit-dialog--confirm`, `kit-dialog--with-content`,
`kit-dialog--phone`, `kit-dialog--confirm-light`,
`kit-dialog--confirm-tinted`, `kit-dialog--with-select`,
`kit-dialog--from-card`, `kit-dialog--long-content`, `kit-dialog--large`.

## ConfirmDialog

The dialog that asks before something cannot be undone, runs the action, and
stays open with the error if it fails.

**Use it when** the user asks for an irreversible action (delete a channel, leave
a community). Get it from `useConfirmDestructive`, which owns the phases (see
[Behaviour](behaviour.md#confirm-destructive)); the hook's `dialog` is this
component.

**Do not use it when** the action can be undone (offer Undo in a Toast), or when
the dialog asks for more than a yes (use Dialog).

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`phase`|`idle`, `confirming`, `working`, `failed`|none (required)|`idle` is closed.|
|`error`|text or null|none (required)|The failure shown while `phase` is `failed`.|
|`title`|text|none (required)|Names what is lost: "Delete #general?".|
|`description`|text|none (required)|What goes with it: "This removes 214 messages for everyone."|
|`confirmLabel`|text|none (required)|The danger button, and the retry button after a failure: "Delete channel".|
|`onConfirm`|a function|none (required)|The confirm button.|
|`onCancel`|a function, given `'button'`, `'escape'` or `'scrim'`|none (required)|Cancel, Escape or a press on the dimmed page.|
|`onPresence`|a function, given `true` or `false`|none (required)|`false`: the dialog went away without an answer (the layer it was opened from closed, or it left the page). `true`: it is on the page again.|
|`phrase`|`{ phrase, typed, onTyped, label }` or none|none|A typed confirmation, for a loss too large for one tap (delete a community): a line "Type “Lumen Studio” to confirm." and a field labelled `label` sit above the buttons, and the danger button works only once `typed` is `phrase`. The caller holds `typed` and clears it when the dialog closes; `useConfirmDestructive` takes `{ phrase, label }` and holds the text itself.|

- Cancel comes first and takes focus (with `phrase`, web and GPUI focus the field instead); the danger button is second.
- While working, the danger button is busy (it keeps focus and its name) and
  Cancel is `aria-disabled`: unavailable, but still focusable, so focus that
  sits on it does not fall to the page. Escape and a press on the dimmed page
  do nothing.
- After a failure the error shows as a `danger` Alert in the body, Cancel works
  again, and the same button retries.
- Rendered inside a Popover, Sheet or other layer that can close while the
  action works, a failure after that close shows only as a danger toast: the
  screen must render the toast region (`AppFrame` always does; a story or test
  outside it renders `<ToastRegion />`).
- With `phrase`, the typed text matches when it is the same text, case and
  accents included; spaces around either do not count (Unicode White_Space and
  U+FEFF), and an empty phrase never matches (`confirmsPhrase` on the web and
  Android, `confirms_phrase` in the GPUI kit). Spaces inside the name show as
  they are. On the web and in GPUI, focus starts in the field, not on Cancel,
  and the field's description (GPUI: the dialog's) is the line that says what to
  type; the Android kit neither focuses the field nor links the line to it. The
  field is disabled while working, and Enter (Done on a phone's keyboard)
  confirms once it matches; the Enter that accepts an IME candidate does not. A
  failure keeps the text; on the web, if the name has changed by then, focus
  goes back to the field. Use it only where the loss is the whole of something
  many people share; a channel or a message is one tap.
- Words: [Writing](writing.md#confirm-a-destructive-action-by-naming-what-is-lost).

Stories: `kit-confirm-dialog--confirming`, `kit-confirm-dialog--confirming-light`,
`kit-confirm-dialog--working`, `kit-confirm-dialog--working-light`,
`kit-confirm-dialog--failed`, `kit-confirm-dialog--failed-light`,
`kit-confirm-dialog--timed-out`, `kit-confirm-dialog--failed-long-text`,
`kit-confirm-dialog--from-menu`,
`kit-confirm-dialog--from-menu-never-ends`, `kit-confirm-dialog--parent-closes-then-fails`.
`kit-confirm-dialog--typed`, `kit-confirm-dialog--typed-light`,
`kit-confirm-dialog--matched`, `kit-confirm-dialog--matched-light`,
`kit-confirm-dialog--busy`, `kit-confirm-dialog--typed-failed`,
`kit-confirm-dialog--typed-long`.
GPUI: `kit-dialog-confirm-typed`, `kit-dialog-confirm-typed-light`,
`kit-dialog-confirm-typed-matched`, `kit-dialog-confirm-typed-matched-light`,
`kit-dialog-confirm-typed-busy`, `kit-dialog-confirm-typed-failed`,
`kit-dialog-confirm-typed-long`. In Rust the dialog is `ConfirmView` (with
`ConfirmPhrase`), and `ConfirmOptions::phrase` for `confirm_destructive`.
`ConfirmView::unavailable` holds the danger button while something else is in
the way (a save on its way).
Android: `kit-dialog-confirm-typed`, `kit-dialog-confirm-typed-wrong`,
`kit-dialog-confirm-typed-matched`, `kit-dialog-confirm-typed-busy`,
`kit-dialog-confirm-typed-failed`, `kit-dialog-confirm-typed-long`.

## MediaViewer

A message's pictures, one at a time, filling the screen.

**Use it when** the reader opens a picture from a message to see it full size.

**Do not use it when** you ask a question (Dialog) or show a list (Sheet). It
is not a gallery of a whole channel.

The name of the picture is the heading, with "2 of 5" beside it when there are
several, and Download (when the screen gives `onDownload`) and Close at the top.
The picture is as large as fits, never enlarged past the screen. Previous and
Next sit at its sides when there are several; at either end the button stays,
unavailable, so focus on it is never dropped. ← and → step too (reversed in a
right-to-left page), and so does a sideways swipe; pinch zoom stays the
browser's. Until the picture is known a spinner shows ("Loading sunset.png");
one that fails says "Couldn't load the picture". It is a modal layer like
Dialog: the page behind is inert, focus starts on Close and is held inside,
Escape, Close and a press beside the picture call `onClose` (`'escape'`,
`'button'`, `'scrim'`), and focus returns to what opened it. The background is
the ground colour of the palette, in light and dark.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`open`|true, false|none (required)|Whether it shows.|
|`onClose`|function, given `'escape'`, `'scrim'`, `'button'` or `'parentClosed'`|none (required)|Asked to close.|
|`items`|list of `{ src?, name, alt?, failed? }`|none (required)|The pictures, in order.|
|`index`|number|none (required)|The one showing.|
|`onIndexChange`|function|none (required)|Another one was asked for.|
|`onDownload`|function|none|A Download button for the one showing.|
|`downloading`|true, false|false|The download is on its way.|

Stories: `kit-media-viewer--single`, `kit-media-viewer--single-light`,
`kit-media-viewer--several`, `kit-media-viewer--several-light`,
`kit-media-viewer--several-tinted`, `kit-media-viewer--tall`,
`kit-media-viewer--loading`, `kit-media-viewer--long-name`,
`kit-media-viewer--failed`.

**Native.** `MediaViewer::new(id, items, index)` with `.on_index_change`,
`.on_close(reason)` (the sheet's reasons), `.on_download(index)` and
`.downloading`; an item is `MediaViewerItem { name, src, failed }`, and `src`
`None` without `failed` is the spinner. It is built on the modal core with
`ModalAlign::Fill` (the whole window in the ground colour), so the focus trap,
Escape and focus return are Dialog's. Escape, Close and a press beside the
picture close it; a press on the picture does not. Left and Right step, with
no wrap and no-ops at an end, and a bidi control in a name is not drawn.
Stories: `kit-media-viewer--{first,middle,last,single,loading,failed,long-name,narrow}`,
each with a `-light` twin.

**Touch variant (Android).** The Android kit has it as `MediaViewer`
(`native/android/kit`, `kit/chat/MediaViewer.kt`), shaped for a phone as
Discord's is:

- There are no Previous and Next buttons. A sideways swipe steps, and so do
  the accessibility actions "Next picture" and "Previous picture", so a screen
  reader never needs the gesture.
- A pinch zooms a picture, up to four times its fitted size, about the
  fingers. A double tap zooms in at the point tapped, and another goes back to
  fitted. A drag pans a zoomed picture, and while it is zoomed the swipe
  doesn't step.
- A drag up or down on a fitted picture moves it and lets the chat show
  through. Let go far enough, or flung, it closes. The system Back and Close
  close it too.
- A tap hides the bar and shows it again. It stays while a screen reader
  explores by touch.
- Share (the system share sheet) and Save sit beside Close, in place of
  Download. Save puts the file in the gallery (`Pictures/Semaphore Chat`,
  `Movies/Semaphore Chat`) on Android 10 and later, and asks where on 8 and 9.
  Neither asks for a storage permission.
- While the full picture loads, the tile's copy shows under the spinner. A
  GIF or an animated WebP plays (Android 9 and later, with animations on).
- A video plays in the viewer, by itself when its page shows, with Play or
  Pause, the position (a Slider), the times and Mute along the bottom. While
  it plays aloud it holds the sound (transient audio focus). It pauses when
  another app or a call takes the sound, when headphones come out, or when a
  call starts. One opened during a call starts muted. It stops (its player
  released) when the page, the viewer or the app is left. The viewer, its
  page and a save in progress survive a rotation.

Stories: `kit-media-viewer`, `kit-media-viewer-several`,
`kit-media-viewer-loading`, `kit-media-viewer-loading-bare`,
`kit-media-viewer-failed`, `kit-media-viewer-failed-over-tile`,
`kit-media-viewer-very-tall`, `kit-media-viewer-very-wide`,
`kit-media-viewer-long-name`, `kit-media-viewer-video`,
`kit-media-viewer-video-playing-muted`, `kit-media-viewer-video-loading`,
`kit-media-viewer-video-failed`, `kit-media-viewer-video-still`.

The desktop native kit has not caught up (see
[Extending the system](extending.md#the-native-kit-is-catching-up)).

## Island

The large surface of the app: a rounded panel that floats on the ground and
holds a part of the screen.

**Use it when** you group a part of a screen: a list of channels, the messages,
a member list. Every part of a screen sits on an island.

**Do not use it when** you want a block inside an island. Use Card. Do not put
an island inside an island.

An island is lifted by a shadow. It has no border, except in a high contrast
theme, where the web draws its `edge` outline. It does not set the gap to
the next island. The layout does. In a row of islands, give each one its width
from the layout, because an island is only as wide as its content.

### Which label and element

An island is a page region only when it has a `label`. Give it one when the
part is something people jump to, and then pick the element with `as`:

- `nav`: places to go, such as the list of channels. It must have a `label`:
  several unnamed navigation landmarks cannot be told apart.
- `aside`: supporting content beside the main content, such as a member list.
  It must have a `label`.
- `main`: the main content of the page. Use it once per page.
- `section`: any other named part. This is the default. Without a `label` it is
  only a box, not a region.
- `div`: a plain box, with no meaning for screen readers. It cannot have a
  `label`, because a name on a box with no role is not allowed.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`children`|content|none (required)|What the island holds.|
|`as`|`section`, `aside`, `nav`, `main`, `div`|`section`|The page element. See above.|
|`label`|text|none|Names the region for screen readers. Required for `nav` and `aside`, not allowed for `div`.|
|`padding`|`none`, `md`, `lg`|`md`|The space inside. Use `none` when the content brings its own, such as a list of rows.|
|`scroll`|true, false|false|The island fills the height its parent gives it, and its content scrolls inside it, never the page.|
|`footer`|content|none|A block that stays at the island's foot while the content above it scrolls (the user's own card in the left island). It sits inside the island's padding, a small gap below the content. Pass `null` while there is nothing to show: the island keeps its structure, so its content is never rebuilt. A footer taller than the island is cut off (the body shrinks to nothing first), and it adds no safe-area inset of its own. Both kits have it (native: `Island::footer`).|
|`id`|text|none|The id of the element.|

Without `scroll`, whatever is wider or taller than the island is cut off. With
`scroll`, the parent must give the island a height. An island is the `surface`
layer for everything inside it.

Stories: `kit-island--layout`, `kit-island--scrolling`, `kit-island--with-footer`,
`kit-island--with-footer-light`, `kit-island--with-footer-tinted`, `kit-island--paddings`,
`kit-island--layout-light`, `kit-island--layout-tinted`.

## Card

A soft-filled block inside an island. It is plain, or it is one button or one
link that covers the whole card.

**Use it when** you show a self-contained thing in an island with its own
content: a voice room with the people in it, a block of settings.

**Do not use it when** the thing is one row in a list. Use ListRow. Do not put
a Card on the ground, or inside another Card.

A card that is a button or a link is one control, named by its text. If the
text is not enough, give it a `label`. Because the whole card is the control, a
clickable Card holds no other controls: a button inside a button is invalid and
its clicks would reach the card. Types cannot see inside `children`, so in
development the Card logs one error that names it when it finds a button, link,
input, select, textarea or element with a `tabindex` inside it. Use a plain Card
with the controls inside, or a ListRow with a trailing control. A plain card may
hold any kit components.

Kit pieces adapt on their own when they sit on a Card, which is the `fill`
layer. A soft Button, a neutral Pill, a field, a segmented Tabs track, a KeyCap,
a Skeleton, an Alert, an AvatarStack "+N", the initials of an Avatar and the rail
of a Slider or LinearProgress draw on the surface colour instead of the fill, so
they stay visible; hover tints on ghost and text buttons, tabs, checks and rows
are mixed over the Card's fill. A Card inside a Card is `surface`, not fill on
fill (but avoid it: see above). A Dialog, Sheet, Menu or Popover opened from
inside a Card is its own `surface` layer and draws normally. You do not do
anything for this.

### A backdrop picture

A plain Card may have a picture behind its content, under a veil of the card's own fill so the
text reads in both themes: the community header's banner. Native kit only so far:
`Card::backdrop(file_id)`.

### Two signs for "this one"

The Card and the ListRow each have a sign for the current thing, and they mean
different things. Never swap them.

|Sign|Where|What it means|
|---|---|---|
|Accent outline|`selected` on a Card|You are in this (a voice room you joined), or this is the current item.|
|Solid accent pill|`selected` on a ListRow|The selected row in a list, such as the channel you are in.|

The outline is drawn as a border that is always there and is clear when the
card is not selected, so selecting never changes the size of the card. A
selected card is announced as current.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`children`|content|none (required)|What the card holds.|
|`selected`|true, false|false|The accent outline.|
|`padding`|`md`, `lg`|`md`|The space inside.|
|`onClick`|a function|none|Makes the card a button.|
|`href`|an address|none|Makes the card a link. Do not pass both `onClick` and `href`.|
|`label`|text|none|The accessible name of a button or link card, when its text is not enough.|
|`id`|text|none|The id of the element.|

Stories: `kit-card--voice-rooms`, `kit-card--clickable`, `kit-card--paddings`, `kit-card--nested`, `kit-card--nested-light`,
`kit-card--voice-rooms-light`, `kit-card--voice-rooms-tinted`.

## Server mark and server heading

Native only: the web shows one server per page. The server mark (`ServerDot`) is a
small circle with the server's initial in one of three palette colors, so it never
says which server by color alone. The server heading (`ServerHeading`) is the mark,
the server's name, "as <username>" and its state ("Reconnecting", "Signed out")
over that server's group of communities.

**Use it when** the app has two or more servers and something on screen could belong
to any of them: a Dock item (bottom left, with the server in its name and tooltip),
a group in "All communities", on the friends page and in the settings list, and a row
of the inbox (the mark on the avatar's corner, and the server's name leading the second
line).

**Do not use it when** there is one server (nothing about servers is drawn), or as
the only way to say a server's name: whatever carries the mark says the name too.

Stories: `shell-dock-servers-two`, `shell-dock-servers-five-offline`,
`all-communities-sheet-servers-two`,
`all-communities-sheet-servers-offline-signed-out`, `shell-inbox-servers-two`,
`friends-page-servers-two`, `settings-servers-two`.

## Dock

The bar where the user moves between communities and goes to the inbox. It is a
pill-shaped bar of DockItems, icon buttons and dividers.

**Use it when** you build the community switcher of a screen.

**Do not use it when** you need tabs for views of a page (use Tabs) or a list
of places with names (use ListRow in an island).

A Dock must have a `label`. It names the navigation for screen readers.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`label`|text|none (required)|Names the navigation.|
|`children`|DockItems, IconButtons and DockDividers|none (required)|What is on the bar.|
|`bottomBar`|true, false|false|The bar is the bottom edge of a phone screen. It adds the home-indicator inset (`env(safe-area-inset-bottom)`) as a bottom margin, so it does not sit under the indicator. Leave it off when the bar is mid-layout.|
|`start`|IconButtons and DockDividers|none|Items fixed at the start of the bar, such as the Inbox: they never scroll out of sight.|
|`end`|IconButtons and DockDividers|none|Items fixed at the end of the bar, such as "All communities": they never scroll out of sight.|

Only the `children` scroll, between `start` and `end`. The scrolling region keeps
`space.sm` inside each edge, so a count or a dot at the edge item is never cut
off, and an edge with more beyond it fades out (`space.xl` wide), which says
there is more to scroll to. Use `start` and `end` for the items a user must
always reach (the inbox, "All communities") whenever the communities may not
fit. Web kit only so far for `start`, `end`, the inset and the fade.

Put an IconButton on the bar for a thing that is not a community, such as the
inbox. Use a DockDivider between groups: it is a thin vertical line, and it has
no options and is hidden from screen readers. A bar that holds more than fits
scrolls sideways, and keeps the current item in view, again when the bar changes
size (a rotation). See "What the browser does for us". Its items draw on the
`surface` layer. Where the bar sits on screen, and keeping page content clear of
it, belong to the app shell.

**A keyboard Dock.** With many communities the bar is one list, not one Tab stop
per item. Build it like [a keyboard list](#a-keyboard-list), with
`orientation: 'horizontal'`: pass `useListFocus(...).bar` as the Dock's `focus`,
and `rowFocus(id)` as the `focus` of every DockItem and IconButton on the bar.
Tab then enters on the selected (current) item, Left, Right, Home and End move
along the bar, typing a name jumps to it, and the next Tab leaves the bar. The
focused item scrolls into view inside the bar, never the page. The bar itself is
then `tabindex="-1"`, because Firefox would otherwise make a scrolling bar a Tab
stop of its own. The same on a phone's bottom bar (`bottomBar`).

```tsx
// rows: every item on the bar, in the order they are drawn: Inbox, each community, All.
// Each id is the id the item gets from rowFocus(id); label is what typeahead matches.
const rows = [
  { id: 'inbox', label: 'Inbox', disabled: false },
  ...communities.map((c) => ({ id: c.id, label: c.name, disabled: false })),
  { id: 'all', label: 'All communities', disabled: false },
];
const list = useListFocus({
  rows,
  selected: currentId,                  // the current community's id, or null
  orientation: 'horizontal',
  onSelect: (id) => id === 'all' && openAllSheet(),   // see below
});
<Dock
  label="Communities"
  focus={list.bar}
  start={<IconButton icon="Inbox" label="Inbox" badge={9} focus={list.rowFocus('inbox')} />}
  end={<IconButton icon="LayoutGrid" label="All communities" focus={list.rowFocus('all')} />}
>
  {communities.map((c) => (
    <DockItem key={c.id} name={c.name} href={`#/community/${c.id}`} current={c.id === currentId}
      unread={c.mentions} unreadLabel="mentions" focus={list.rowFocus(c.id)} />
  ))}
</Dock>
```

- `rows` must hold the Inbox and All items as well as the communities. An item
  whose id is not in `rows` gets `tabindex="-1"` and is skipped by every key: it
  cannot be reached with the keyboard.
- A disabled IconButton ignores `focus`, so its row must say `disabled: true` as
  well, or an arrow lands on a button that cannot take focus and the next arrow
  counts from the wrong place. Keep `disabled` on the item and in `rows` the same.
- `onSelect(id)` is called with the id of the item that was chosen (Enter, Space
  or a click), and it is called for the Inbox and All items too. A link has
  already navigated; a button (All) does its work in its own `onClick`, so put an
  action in the `onClick` or in `onSelect`, not in both.
- There is no helper to build `rows`: the ids and labels are the app's own, and
  a helper would only be the `map` above. The mistakes are in leaving items out,
  and the guide and the tests say so.
- Clicking in the gap between two items of the scrolling middle focuses that
  region; the arrows then scroll it sideways like any scroller until the next Tab
  or click puts focus on an item. A click in the gap beside a `start` or `end`
  item focuses nothing.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`focus`|`useListFocus(...).bar`|none|Makes the bar one keyboard list. Opaque: pass what `bar` returns, nothing else. Without it the items keep their own Tab stops.|

Stories: `kit-dock--communities`, `kit-dock--overflow`, `kit-dock--phone-bar`,
`kit-dock--communities-light`, `kit-dock--communities-tinted`,
`kit-dock--focus-twelve`, `kit-dock--focus-twelve-light`, `kit-dock--focus-sixty`,
`kit-dock--focus-sixty-phone`, `kit-dock--fixed-ends`, `kit-dock--fixed-ends-light`,
`kit-dock--fixed-ends-phone`, `kit-dock--fixed-ends-tinted`.

Web kit only so far; the native kit has not caught up (see
[Extending the system](extending.md#the-native-kit-is-catching-up)).

## DockItem

One community on the Dock: a round button, or a link, that holds its picture.

**Use it when** the item is a community in a Dock.

**Do not use it when** you show a community in a list or a row. Use ListRow
with an Avatar. Do not use it outside a Dock.

What the picture shows is also in the name, so a screen reader hears all of it.
The name is the community's name, then ", current", then ", 3 unread" or ", new
messages", then ", reconnecting", for each that applies. The name also shows in a tooltip on
hover and on keyboard focus; the tooltip only repeats the name, so it is not
added to the item's description. A count that is not a finite number shows
nothing.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`name`|text|none (required)|The community. It is the accessible name, the tooltip and the source of the initials.|
|`src`|an image address|none|The picture.|
|`colour`|a colour as `#rrggbb`|none|The community's own colour, as for Avatar.|
|`current`|true, false|false|The community you are in: an accent ring.|
|`unread`|a number|0|A count on the item. 0 shows nothing.|
|`unreadLabel`|`unread`, `mentions`|`unread`|What the count means, in the name and the badge's label: ", 3 unread", or ", 1 mention" / ", 2 mentions". Use `mentions` when the number counts mentions. Web kit only so far.|
|`newMessages`|true, false|false|There are new messages that do not mention you: a small accent dot at the top right, and ", new messages" in the name. With an `unread` count the badge is shown instead and the dot is not.|
|`status`|`reconnecting`|none|A warning dot, and the picture dimmed.|
|`onClick`|a function|none|Makes the item a button.|
|`href`|an address|none|Makes the item a link.|
|`id`|text|none|The id of the element.|
|`focus`|`rowFocus(id)` from `useListFocus`|none|Joins the Dock's keyboard list. See [Dock](#dock).|
|`onOpenActions`|a function|none|The item's own actions, asked for as a ListRow's are: a right-click, a touch long press, the context-menu key or Shift+F10. It gets how they were asked for, the point, and the item to anchor a Menu to. The browser's menu stays away and a long press does not activate the item. Open a Menu at the point, or a Sheet on a touch-first device. Web kit only so far.|

The ring is always there and is clear when the item is not current, so
becoming current moves nothing. The count is a danger Badge and a warning dot is
the dot of a reconnecting community; both are drawn only, and the name carries
the same facts. The Dock stories show every state.

The dot says "something new, nobody asked for you" and the count says "someone
did": a count wins over the dot. The dot is a shape that is there or not (and the
name says it), never a colour change.

Stories: `kit-dock--communities`, `kit-dock--overflow`, `kit-dock--new-messages`,
`kit-dock--new-messages-light`, `kit-dock--new-messages-tinted`.

Web kit only so far; the native kit has not caught up (see
[Extending the system](extending.md#the-native-kit-is-catching-up)).

## Sheet

A large modal panel for browsing or a longer task, such as a list of all
communities or a settings pane.

**Use it when** the user looks through many things or does a task with several
steps, and it needs more room than a question.

**Do not use it when** the user only answers a question. Use Dialog. Do not use
it for a few controls beside the thing they act on. Use Popover.

Use Dialog for a decision and Sheet for browsing or a longer task. A Sheet works
like a Dialog: it dims the page and nothing behind it can be used until it
closes. The title and a Close button stay at the top. The `actions`, if any,
stay in a row at the bottom. Only the body scrolls. Above the phone width the
Sheet is a panel in the middle of the page. On a phone it rises from the bottom
as a bottom sheet: full width, rounded at the top, and it leaves room for the
Dock. The last row of the bottom sheet (the actions, or the body when there are
none) is padded by the home-indicator inset (`env(safe-area-inset-bottom)`) on
top of its normal padding. On phones the app shell keeps the sheet above the
on-screen keyboard (the viewport setting and the keyboard inset are the shell
plan's job, not the kit's).

The parent decides whether the sheet closes. `onClose` is called on Escape, on a
press on the dimmed page and on the Close button, and says which: `'escape'`,
`'scrim'` or `'button'`. Like a Dialog, a sheet opened from inside another layer
closes with it, and `onClose` is then called with `'parentClosed'`: a notice, not
a request.

|Prop|Values|Default|Meaning|
|---|---|---|---|
|`open`|true, false|none (required)|Whether the sheet is showing.|
|`onClose`|a function, given `'escape'`, `'scrim'`, `'button'` or `'parentClosed'`|none (required)|Called on Escape, on a press on the dimmed page, on Close, and when the layer it was opened from closes.|
|`title`|text|none (required)|Names the sheet. It is the heading.|
|`children`|content|none (required)|The body. It scrolls.|
|`actions`|Buttons|none|The buttons, in a row pinned to the bottom. On a phone they stack.|
|`inlineActions`|true, false|false|The actions keep their row on a phone too. For a few short words, where the body needs the height. Web kit only so far.|
|`top`|content|none|Content fixed under the title, above the scrolling body, such as a heading and a search field that filters the body. It never scrolls out of view. Web kit only so far.|
|`size`|`md`, `lg`|`md`|The width. `md` is 560 pixels and `lg` is 800.|
|`opener`|element|what had focus|Where focus returns when it closes. For a sheet opened from a layer that closes at the same moment (a "See reactions" row in another sheet), so focus does not return into the gone layer. Web kit only so far.|
|`onBack`|a function|none|The sheet is on a second page (the channel sheet's Notifications levels): a Back arrow (`ArrowLeft`, "Back") before the title, and the system Back, return to the first page. Close and a press on the dimmed page still close the whole sheet. Android kit only so far.|

When there are no `actions`, focus starts on the Close button (the panel is not
a control). With actions, focus lands on the sheet itself, so Close is the first
Tab stop. A select list, a Menu, a Popover or a Tooltip may open from inside a
Sheet, as in a Dialog.

Stories: `kit-sheet--all-communities`, `kit-sheet--with-actions`, `kit-sheet--with-top`,
`kit-sheet--long-content`, `kit-sheet--phone`, `kit-sheet--all-communities-light`,
`kit-sheet--all-communities-tinted`.

## What the browser does for us

The web kit gets a lot of behaviour for free from the browser and from MUI, and
none of it is written down in the components. The native client draws every
control itself, so it has to implement each behaviour below on its own. Some of
it is now in the shared behaviour tables (see [Behaviour](behaviour.md)), which
both clients are tested against. For the rest, this list is the spec for the
native side.

When an overlay closes, and where focus goes after, is no longer MUI's to
decide. It is the overlay stack's (see [Overlay stack](behaviour.md#overlay-stack)):
Escape, Tab, a press outside, a closing parent and focus return. The kit turns
off MUI's own Escape handling, its focus restore and its close reasons. The
lists below say what each overlay still gets from MUI and the browser.

### Select menu

- The list opens when the pointer is pressed on the field, not when it is
  released. Enter, Space, ArrowDown and ArrowUp open it from the keyboard.
- When it opens, focus goes to the selected item, or to the first item when
  there is none.
- Typing letters jumps to the next item whose text starts with them. Home and
  End jump to the first and last item. Disabled items are skipped. The list does
  not wrap.
- Tab closes the list and puts focus back on the field; the next Tab moves on.
  Escape and a click outside close it and put focus back on the field. The list
  is a menu layer of the overlay stack, which decides all three; MUI only closes
  it when an option is chosen.
- While the list is open the page behind it does not scroll, and the page is
  hidden from assistive technology. Focus cannot leave the list.
- The list is at least as wide as the field and sits just below it. When there is
  no room it is moved to stay 16 px inside the window; it does not flip above the
  field.
- The list fades in over the fast timing.
- Clicking the label focuses the field and does not open the list.

### Text input

- A multiline field grows with its text. It measures the text with a hidden copy
  of itself.
- The focus ring shows on any focus, with the mouse too, not only the keyboard.
- `maxLength` is enforced by the input itself: typing and pasting stop at the limit.
- A browser autofill is detected and the field is treated as filled.

### Slider

- A press on the rail jumps the thumb to that point, and dragging moves it from
  there. The thumb travels the width of the rail minus its own width, so at both
  ends it sits fully inside.
- Values snap to the step grid counted from `min`. Arrows move one step; Home
  and End jump to the ends; PageUp and PageDown move a larger step.

### Radio group

- Tab enters the group at the selected radio, or at the first enabled radio when
  none is selected (Shift+Tab enters at the last). Only one radio of the group is
  a Tab stop.
- Arrows move focus and selection together, skip disabled radios and wrap.

### Label rows

- A press anywhere on the row of a checkbox, switch or radio, the text included,
  activates the control. A disabled row does nothing.

### Avatar

- The initials: split the name on whitespace and keep, in each word, only the
  graphemes that start with a letter, a number or a pictograph. Two or more
  words give the first grapheme of the first two words; one word gives its first
  two. Each is upper-cased for the locale, but kept as written if upper-casing
  would make it longer (`ß` stays `ß`). Nothing left gives the User icon, and the
  accessible name is "Unknown user" for a blank name.
- The colour search: take the two inks (page and text colours) and call the one
  with less contrast on black the darker. If the darker ink reads better on the
  colour, move the colour lighter, otherwise darker, in steps of 0.002 of
  lightness (Oklch) up to 500 steps. At each step take the better ink and stop at
  the first that reaches 4.5:1. Keep hue and chroma; chroma drops only where the
  lightness leaves the colour range. Stop at black or white. A colour that
  already passes is used as given. If none passes, use the neutral look. Cache
  the answer per colour and inks.
- The dot is `space.sm` across for `xs` and `space.md` for the others, and sits
  `border.hairline` outside the bottom right corner, with a `border.selected`
  ring in the page colour around it. Offline has a `border.selected` border in
  the dim text colour around a page-coloured centre. Away has a bar across the
  middle, `border.selected` high and the dot's width less two borders wide.
- The speaking ring is drawn outside the avatar's box: a page-coloured gap
  `border.selected` wide, then a ring of the same width in green. It can be
  clipped by a parent that hides overflow and overlaps its neighbours.
- A loaded picture hides the initials (they keep their place); a failed one
  shows them; a new `src` starts again.

### Avatar stack

- Each avatar sits in a ring of `border.selected` in the page colour and
  overlaps the one before by `space.sm`.
- The name: one name is itself, two are "A and B", three or more are "A, B and
  C", with "and" explicit and not found by looking for a comma in the text. When
  some are hidden, the shown names are joined by commas and followed by "and N
  more", or "N people" when none is shown. Blank names read "Unknown user".

### Badge

- The number is floored. Zero, a negative or NaN shows nothing, unless it is a
  dot. A `max` below 1 or NaN means 99. Above `max` it reads "max+".

### Progress and loading

- LinearProgress clamps the value to 0 to 100, with NaN as 0. The bar is full
  width and moved left by what is missing, so the right end stays round. The
  indeterminate bar is 40 percent wide and travels from just off the left edge to
  just past the right, in a straight line, over four times the slow timing. Under
  reduced motion it is a full bar at the disabled opacity, still.
- Skeleton pulses its opacity from 1 to the disabled opacity and back over four
  times the slow timing, easing in and out, and is still under reduced motion.
  Text lines are one body line high each, with the bar inset by `space.xs`
  above and below.
- Spinner is a fixed arc turning at a constant rate. Its stroke is 5/44 of
  its size (5 of the 44 units MUI draws the circle in).

### Alert and Toast

- The role: `danger` and `warning` alerts (a `danger` toast) are `alert`; the
  rest are `status`. With `announce` off, all are `note`.
- Alert's actions share one row that wraps: with two long labels the second goes
  to a second line. A single label too long for the row is cut with an ellipsis.
- Alert's text button is pulled back by the button's side padding, so its label
  lines up with the text above. The close button is pulled up so its centre
  meets the first line of text, and right by the space around its icon, so the
  icon sits on the padding edge.

### Buttons

- Focus is drawn only for keyboard focus, never after a mouse press.
- Space activates a button when the key is released; Enter activates it when
  the key goes down.
- A busy button stays focusable and ignores both keys and clicks.

### Menu

- When it opens, focus goes to the first item that is not disabled. Focus stays
  inside the menu.
- ArrowDown and ArrowUp move between items and wrap at the ends. Home and End
  jump to the first and last item. Typing letters jumps to the next item whose
  text starts with them; the shortcut keys count as part of an item's text.
  Disabled items and dividers are skipped.
- Enter and Space on an item choose it. Choosing calls the item's action, then
  closes the menu. A disabled item does nothing when clicked.
- Tab, Escape and a press on the page outside it close it (the overlay stack's
  rules), and focus goes back to whatever had it before the menu opened, not to
  the next control. What MUI still gives: the invisible layer that swallows the
  press, so the control under it is not activated, and `preventDefault` on the
  Tab key. A right or middle press outside does not close it.
- An item that opens a Dialog: the menu closes under the dialog without moving
  focus, and the dialog returns focus to the menu's button when it closes.
- Where a click does not focus the button (Safari), focus still returns to the
  menu's anchor.
- Typing letters collects into a prefix; the same letter again steps through the
  matches. Matching is not case sensitive. MUI resets the prefix after about half
  a second; the shared rule is one second (the typeahead timing, see
  [List focus](behaviour.md#list-focus)).
- While the menu is open the page behind it does not scroll, and the page is
  hidden from assistive technology.
- The menu sits just below the anchor, or just above it for the `top` placements.
  When there is no room it is moved to stay one gutter inside the window; it does
  not flip, so a menu near the bottom moves up and can cover its anchor.
- The menu is at most the window height less a margin tall and scrolls inside.
  It follows a window resize.
- It fades in over the fast timing.

### Popover

- When it opens, focus goes to the first control inside it, or to the panel
  itself when there is none.
- Escape closes it, wherever focus is. So does a press anywhere outside the
  panel and its anchor, and the press carries on to what is under it. A press on
  the anchor is left to the anchor. Both are the overlay stack's rules; the kit
  has no code of its own for them.
- Nothing traps focus, and the page keeps its scroll. Outside a Dialog the panel
  is placed at the end of the page, so Tab from its last control carries on
  after the page. Inside a Dialog it is drawn in the Dialog.
- A press inside a layer that opened from the Popover (a select list, a Menu, a
  Dialog) is not a press outside it, and Escape closes that layer first. The
  Escape is ignored while an input method is composing text, and when the
  focused control uses it.
- When it closes with focus inside it, or with focus lost, focus goes back to
  the anchor. When the user moved focus elsewhere (a press on another control),
  focus stays there.
- It sits just below or above the anchor. When there is no room it flips to the
  other side, then shifts along the anchor to stay one gutter inside the window.
- It follows the anchor when the window or any scrolling box around it scrolls
  or resizes, but it does not hide when the anchor scrolls out of view. It has
  no maximum height, so a tall panel can run off the bottom.

### Tooltip

- A mouse or pen pointer opens it after a short delay. Keyboard focus opens it
  at once, but only when the focus is keyboard focus, not after a mouse press.
- A touch never opens it.
- The control losing focus closes it, and so does moving the pointer away. The
  tooltip handles both itself.
- Escape closes it wherever focus is, and goes no further: a dialog under it
  stays open and the screen does not get the key. It then stays hidden until
  the pointer or focus leaves the control and comes back. That is the overlay
  stack's rule. It is for the Tooltip component: the tooltip a control brings
  itself lets the key carry on.
- While it is open, the control is linked to it as a description, merged with any
  description the control has. The control keeps its own name.
- A tap on a text field, and a touch press on any control, never open it.
- The panel cannot be hovered. Escape ignores an input method that is composing
  text, and a focused control still receives the key before the tooltip closes.
  A press never closes it.
- It sits on the chosen side of the control. When there is no room it flips to
  the other side, then shifts to stay one gutter inside the window. It appears
  with no fade, and it is not in the page while closed.

### Dialog

- When it opens, focus goes to the first control in the actions row.
- Tab and Shift+Tab wrap inside the dialog. Focus cannot leave it.
- Escape and a press on the dimmed page call `onClose`. The parent decides
  whether to close. Both are the overlay stack's rules: MUI's own Escape
  handling and close reasons are off.
- When it closes, focus goes back to the element that was focused just before
  it opened. If that has gone, focus goes to the layer it was in, or to the
  screen's focus target. This is the stack's rule too: MUI's focus restore is off.
- A press on the dimmed page closes it only when the press starts and ends there:
  a drag that starts in the panel and ends on the dimmed page does not. Only the
  main button counts: a right or middle press does nothing.
- A layer opened from inside (a select list, a Menu, a Popover, a Tooltip) is
  drawn within the dialog and takes the key first. The page behind is hidden from
  assistive technology when the dialog opens, so a layer drawn elsewhere would
  be hidden too.
- Long content scrolls inside the panel, which is never taller than the window
  less the page gutter. Escape is ignored while an input method is composing,
  and when the focused control uses it.
- While it is open the page behind it does not scroll, and the page is hidden
  from assistive technology. The dialog is announced as a dialog, named by its
  title and described by its description.
- The dimmed page fades in. The dialog is centred, and keeps the page gutter on
  each side of a narrow screen. On a phone the action buttons stack, one to a
  row, safe action on top.
- Every layer opened from inside is stacked in the order it was opened, and
  Escape closes the innermost one first. The panel is the `surface` layer for
  what it holds, whatever it was opened from (a Card, a selected row).
- A fade in and out with a duration; reduced motion turns it off.

### Dock

- A bar that holds more than fits scrolls sideways inside itself. The scrollbar
  is not drawn, and the scroll does not pass on to the page. While everything
  fits, the items are centred. Once it overflows they start at the start edge,
  so nothing is cut off at the left.
- It keeps the current item (the one marked as the current page) in view when it
  first shows and whenever the current item changes: it scrolls only as far as
  needed, leaving the edge fade's width (`space.xl`) beside the item. A scroll the user made is left
  alone otherwise. It scrolls the bar, never the page.
- An item is a button or a link with its own name and a tooltip. The ring of the
  current item is a border that is always there, so nothing moves when it
  changes.
- Scrolling sideways keeps momentum on touch and takes a trackpad's horizontal
  scroll. Items are centred while they fit and start at the start edge once they
  overflow (`safe center`; an old engine that lacks it starts at the start edge,
  which is acceptable). The bar re-centres the current item when its own size
  changes.
- With `bottomBar` the bar keeps `env(safe-area-inset-bottom)` as a bottom margin.
- As a keyboard list (`focus`) the bar is one Tab stop; the focused item is
  scrolled into view inside the scrolling region, leaving the fade's width beside
  it. Firefox makes a scrolling element a Tab stop of its own, so the scrolling
  region is `tabindex="-1"`.
- `start` and `end` items sit outside the scrolling region. The fade at an edge
  is a CSS mask that follows the scroll position.
- A mouse wheel turns vertically: while the middle overflows, a vertical wheel
  with no sideways part scrolls it sideways, as far as it can go. At the end it is
  moving to, or when nothing overflows, the wheel goes on to the page. A
  trackpad's sideways scroll and Ctrl + wheel (zoom) are the browser's.

### Sheet

- It behaves like a Dialog: the page behind does not scroll and is hidden from
  assistive technology, focus moves in and cannot leave, Escape and a press on
  the dimmed page call `onClose` (the overlay stack decides both), and focus goes
  back to where it was. A layer opened from inside is drawn within the sheet.
  Focus goes to the sheet itself.
- The header and the actions stay put and the body scrolls.
- Above the phone width it is centred and keeps the page gutter. At the phone
  width or below it is full width, sits at the bottom with rounded top corners,
  and is never taller than the window less the height of the Dock. It slides up
  when it opens, unless the user asks for reduced motion. It fades out when it
  closes. The actions stack, one to a row.
- The bottom sheet is a flex column: a fixed header, a body that scrolls with its
  overscroll kept inside, and the optional fixed actions. Its largest height is
  relative to the window. The last row clears the home indicator through
  `env(safe-area-inset-bottom)`. The keyboard inset is not handled here: the app
  shell keeps the sheet above the on-screen keyboard.
- With no actions, Close takes focus when it opens.

### Island and Card

- An island is a landmark with a role and a name (`nav` and `aside` are always
  named). It clips its content to its rounded corners and scrolls its own content
  with the overscroll kept inside, with `min-height: 0` flex semantics so the
  scroll area can shrink.
- A card that is a button or a link activates with Enter (both) and Space
  (buttons), shows hover only on a pointer that hovers, shows the pressed state
  while pressed, and draws a `:focus-visible` ring (keyboard-only) as an outline
  outside its shape. A selected card is announced as current. The clickable form
  holds no other controls.
- A tooltip on an item has its delay and is tied to the item with
  `aria-describedby`; an item whose name the tooltip repeats is not tied to it.
- An Avatar loads its image and shows initials until it has, and a Badge caps its
  count (`99+`).

### Chat pieces

- MessageText: the browser wraps mixed inline runs (formatting, mentions, links,
  inline images) across lines, breaks an unbroken run anywhere when it must
  (`overflow-wrap: anywhere`), keeps line breaks (`pre-wrap`) and picks the
  direction from the first strong letter (`dir="auto"`). Links open in a new
  tab; a modified click on an in-app link is left to the browser.
- MessageRow: hover only on a pointer that hovers; the toolbar and a continued
  row's time show with `:focus-within`, and at rest are `visibility: hidden`,
  which takes them out of the Tab order and the accessibility tree; a
  `(hover: none)` media query hides the toolbar on touch devices;
  `:has([aria-expanded="true"])` keeps it while its popup is open. The native
  context menu is suppressed when the row has actions (not on a field, and not
  for a long press on a link). `-webkit-touch-callout` and `user-select` are
  turned off only while a finger is down. Whether a context menu came from a
  pointer is read from the pointer that went down first (and the event's
  `pointerType` where the browser gives one).
- Composer: MUI's autosizing textarea measures a hidden twin to grow line by
  line up to the cap, then scrolls; input-method composition (`isComposing`, or
  `keyCode` 229 for Safari's commit Enter) holds Enter back.

### Shared by these pieces

- Outer box shadows (the island and overlay elevations).
- Borders that do not change a box's size (`box-sizing: border-box`).
- The surface layer: a kit piece reads the layer it sits on and an overlay panel
  resets it (context crossing a portal is a web detail; the rule is "an overlay
  is its own `surface`"). The native client passes the layer down when it draws.
