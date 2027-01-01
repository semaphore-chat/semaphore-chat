//! Our primitives over gpui-kit: the look the web client's MUI gives it.
//!
//! Behaviour comes from gpui-kit's unstyled `base` layer wherever it has one (focus, keyboard,
//! accessibility roles and disabled handling), and the paint comes from [`crate::theme::Sem`], so a
//! control here looks like its MUI counterpart in any of the 72 themes.

mod assets;
mod behaviour;
mod bus;
pub(crate) mod chat;
pub(crate) mod clipboard_keys;
mod colour;
#[cfg(test)]
mod colour_tests;
mod controls;
mod display;
#[cfg(feature = "stories")]
mod display_stories;
#[cfg(test)]
mod display_tests;
mod fields;
#[cfg(test)]
mod keyboard_tests;
mod layout;
mod list_separator;
mod lists;
mod live;
mod look;
mod lounge;
mod media;
#[cfg(feature = "stories")]
mod media_stories;
#[cfg(test)]
mod media_tests;
mod media_viewer;
mod modal;
pub(crate) mod overlays;
#[cfg(test)]
mod password_field_tests;
mod qr_code;
#[cfg(test)]
mod qr_code_tests;
mod sheet;
mod split;
#[cfg(feature = "stories")]
mod stories;
#[cfg(feature = "stories")]
mod stories_colour;
#[cfg(feature = "stories")]
mod stories_controls;
#[cfg(feature = "stories")]
mod stories_layout;
#[cfg(feature = "stories")]
mod stories_lists_overlays;
#[cfg(feature = "stories")]
mod stories_lounge;
pub(crate) mod surface;
mod tabs;
#[cfg(test)]
mod tests_layout;
#[cfg(test)]
mod tests_lists_overlays;
#[cfg(test)]
mod tests_lounge;
mod theme_grid;
mod transfers;
mod tri_state;
mod typography;
#[cfg(test)]
mod zoom_tests;

pub use assets::{UiAssets, icon_path};
pub(crate) use behaviour::list_focus;
pub use behaviour::{
    Announcer, BehaviourHost, BehaviourRoot, CloseReason, ConfirmDestructive, ConfirmDialog,
    ConfirmOptions, ConfirmPhrase, ConfirmView, LayerKind, LoadResult, LoadState, LoadStateView,
    Politeness, ToastRegion, ToastRequest, Toasts, announce, close_dropdowns, confirm_destructive,
    confirms_phrase, escape_open_layer, layer_open, other_layer_open, screen_escape,
    screen_focus_target, use_load_state,
};
pub use bus::{emit_core_event, on_core_event, story_server};
pub use chat::{
    AttachmentKind, AttachmentTile, BannerKind, ChatPane, Composer, ComposerBanner, ComposerCap,
    ComposerCounter, ComposerKey, ComposerMode, ComposerNotice, JumpToLatest,
    LINK_CARD_BANNER_RATIO, LinkCard, MentionKind, MentionSegment, MessageQuote, MessageRow,
    MessageSegment, MessageState, MessageText, OpenActionsRequest, PastedFile, PlayerSlot,
    ReactionChip, RowFocus, RowTabScope, SegmentStyle, Suggestion, SuggestionList, TypingLine,
    UnreadBar,
};
pub use colour::{
    COLOUR_INVALID, ColourDot, ColourField, ColourFieldEvent, ColourSwatch, NameColourPreview,
    parse_hex, people_swatches,
};
pub(crate) use controls::beside_label;
pub use controls::{
    Button, ButtonSize, CheckState, Checkbox, IconButton, IconButtonVariant, KeyCap, Orientation,
    PillButton, Radio, RadioGroup, RadioOption, Slider, Switch, icon_button_name,
};
pub use display::{
    Alert, Avatar, AvatarImages, AvatarShape, AvatarSize, AvatarStack, Badge, BadgeTone,
    ControlHeight, CountMeaning, EmptyState, Icon, IconSize, LinearProgress, MediaLoading, Pill,
    PillSize, PillTone, Presence, ProgressTone, Severity, Skeleton, SkeletonLine, Spinner,
    StackPerson, Toast, ToastTone, count_words, reduced_motion, set_reduced_motion,
};
pub use fields::{
    FieldShape, PasswordField, SelectField, TextField, select_state, submit_on_enter, text_state,
};
pub(crate) use fields::{label_row as field_label_row, message as field_message};
pub use layout::{
    AppFrame, CallSlot, CallStack, PANE_MIN, PanelPane, PhonePane, SettingsLayout, SettingsPane,
    StageLayout, ThreeIslands, ToastAnchor, WidthRange, WithoutToastAnchor,
};
pub use list_separator::{ListSeparator, ListSeparatorVariant};
pub use lists::{Align, ListRow, RowSize, Table, TableColumn, TableRow};
pub use live::{HIDDEN_SIZE, LiveElement, Said, Speaker, live_node};
pub(crate) use look::ButtonLook;
pub use look::{ButtonVariant, ControlSize};
pub(crate) use look::{
    button_look, c as token, focus_handle, focus_ring, outer_focus_ring, shows_focus,
};
pub use lounge::{
    Card, DOCK_FADE, Dock, DockDivider, DockEntry, DockItem, Island, Landmark, Padding, ReorderAct,
    ServerDot, ServerHeading, ServerMark, card_name, dock_fades, dock_item_name, reveal_scroll,
    server_heading_name,
};
pub use media::{
    MediaKind, MediaStatus, MediaStep, MediaTile, VideoFit, VideoSlot, WatchStep, media_step,
    media_tile_breakpoints, media_tile_label, media_tile_status_label, watch_step,
    watch_tile_breakpoints,
};
pub use media_viewer::{MediaViewer, MediaViewerCloseReason, MediaViewerItem};
pub use overlays::{
    ANCHOR_GAP, Dialog, DialogCloseReason, DialogSize, Menu, MenuCloseReason, MenuEntry, MenuItem,
    MenuTone, Paper, Placement, Popover, PopoverPadding, PopoverPanel, SecondaryTone, Tip,
    tipped_mark, with_tip,
};
pub(crate) use overlays::{ignore_held_activation, type_text};
pub use qr_code::{QrCode, QrCodeSize};
pub use sheet::{Drawer, Sheet, SheetCloseReason, SheetSize, sheet_is_bottom};
pub use split::{SplitHandle, split_key};
pub use surface::{Surface, SurfaceScope};
pub use tabs::{TabItem, Tabs, TabsVariant};
pub use theme_grid::{ThemeGrid, ThemeTile};
pub use transfers::{
    RowAction, RowControls, SHOWN_TRANSFERS, TransferRow, TransferStack, TransferWords,
};
pub use tri_state::{SegmentPaint, TriState, TriStateValue, segment_paint};
pub use typography::{Variant, link, text};

/// An action with no payload.
pub(crate) type Action = std::rc::Rc<dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)>;
/// An action carrying the new value.
pub(crate) type ValueAction<T> = std::rc::Rc<dyn Fn(T, &mut gpui_kit::Window, &mut gpui_kit::App)>;

/// `theme.spacing(n)`: MUI's 8px unit.
pub fn spacing(n: f32) -> gpui_kit::Pixels {
    gpui_kit::px(8. * n)
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    let mut all = stories::stories();
    all.extend(display_stories::stories());
    all.extend(stories_lists_overlays::stories());
    all.extend(stories_controls::stories());
    all.extend(stories_colour::stories());
    all.extend(stories_lounge::stories());
    all.extend(media_stories::stories());
    all.extend(behaviour::stories::stories());
    all.extend(chat::stories::stories());
    all.extend(chat::stories_row::stories());
    all.extend(chat::stories_composer::stories());
    all.extend(stories_layout::stories());
    all.extend(split::stories());
    all
}
