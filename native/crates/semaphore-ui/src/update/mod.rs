//! The update notice: the card the shell shows at the foot of the left island (above your own
//! card; a strip over the layout on a phone), in the states
//! electron-updater's events put the Electron app in (`components/Electron/AutoUpdater.tsx`), and
//! the wording the settings row uses.
//!
//! The card is not the whole feature and holds no logic: it draws a [`UpdateStatus`] the app maps
//! from the updater, and emits [`UpdateBannerEvent`] for the app to act on. Nothing here reads the
//! environment, downloads, or knows what a manifest is.
//!
//! | State | The card |
//! |---|---|
//! | available | "Version X is available." with Release notes, Dismiss and, on an install that downloads, Download (seen when automatic checks went off mid-check) |
//! | downloading | "Downloading update... N%" and a progress bar |
//! | ready, AppImage | "Update downloaded! Version X is ready to install." with Restart to update |
//! | ready, package | "Version X is downloaded." and the install command, with Copy command and Show in folder |
//! | failed | the message, with Retry when asking again could work, and Release page when the app couldn't start an update it had (the installer) |
//! | up to date, checking | nothing (the settings row says so) |
//!
//! Dismissing is per version: the app remembers the version and stops showing the card for it.

use crate::kit::{Button, ButtonSize, Icon, LinearProgress, Severity, Variant, text};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{ICON_MD, RADIUS_MD, RADIUS_SM, SPACE_MD, SPACE_SM, SPACE_XS};

/// Where a downloaded update goes next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadyHow {
    /// The AppImage was replaced: restarting runs the new version.
    Restart,
    /// A package is in the cache: the user installs it with `command`. `None` when there is no
    /// command to give, and the card points at the folder instead.
    Package { command: Option<String> },
}

/// What the app maps the updater's state to. `Unknown` is a build that doesn't check (no feed, or
/// an install kind that can't update), which the settings row explains with its note.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateStatus {
    #[default]
    Unknown,
    Checking,
    UpToDate,
    Available {
        version: String,
        notes_url: Option<String>,
    },
    Downloading {
        received: u64,
        total: u64,
    },
    Ready {
        version: String,
        how: ReadyHow,
    },
    Failed {
        message: String,
        retryable: bool,
        /// The release's page, when the user can finish the update by hand from there.
        release_url: Option<String>,
    },
}

impl UpdateStatus {
    /// 0-100 while downloading, `None` otherwise (or when the total isn't known).
    pub fn percent(&self) -> Option<u8> {
        match self {
            Self::Downloading { received, total } if *total > 0 => {
                Some((received.saturating_mul(100) / total).min(100) as u8)
            }
            Self::Downloading { .. } => Some(0),
            _ => None,
        }
    }

    /// What the settings row says, and how loud it is.
    pub fn summary(&self) -> (Severity, String) {
        match self {
            Self::Unknown => (
                Severity::Info,
                "Updates aren't checked in this build.".into(),
            ),
            Self::Checking => (Severity::Info, "Checking for updates...".into()),
            Self::UpToDate => (Severity::Success, "You're up to date.".into()),
            Self::Available { version, .. } => {
                (Severity::Info, format!("Version {version} is available."))
            }
            Self::Downloading { .. } => (
                Severity::Info,
                format!("Downloading update... {}%", self.percent().unwrap_or(0)),
            ),
            Self::Ready {
                version,
                how: ReadyHow::Restart,
            } => (
                Severity::Success,
                format!("Version {version} is ready: restart to update."),
            ),
            Self::Ready {
                version,
                how:
                    ReadyHow::Package {
                        command: Some(command),
                    },
            } => (
                Severity::Success,
                format!("Version {version} was downloaded. Install it with: {command}"),
            ),
            Self::Ready {
                version,
                how: ReadyHow::Package { command: None },
            } => (
                Severity::Success,
                format!(
                    "Version {version} was downloaded. Open the download folder and install it with your package manager."
                ),
            ),
            Self::Failed { message, .. } => (Severity::Danger, message.clone()),
        }
    }

    /// Whether a check is in flight, so the settings button can wait.
    pub fn busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading { .. })
    }
}

/// What the card asks the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateBannerEvent {
    /// Restart into the update that was installed.
    Restart,
    /// Open the folder that holds the downloaded package.
    ShowPackage,
    /// Ask again (a failure worth retrying).
    Retry,
    /// Fetch the available release.
    Download,
    /// Hide the card for this version.
    Dismiss,
    /// Open the release's notes (or its page).
    ReleaseNotes,
}

/// The card. `set_status(None)` draws nothing.
/// The label of the button that puts the install command on the clipboard, before and after.
pub(crate) fn copy_label(copied: bool) -> (LoungeIcon, &'static str) {
    if copied {
        (LoungeIcon::Check, "Copied!")
    } else {
        (LoungeIcon::Copy, "Copy command")
    }
}

pub struct UpdateBanner {
    /// The command last copied: its button says so while it is still the one shown.
    copied: Option<String>,
    status: Option<UpdateStatus>,
    /// The install won't download by itself (a Windows portable build): the available state
    /// points at the release page instead of promising a download.
    manual: bool,
    /// The release the notes button opens.
    notes_url: Option<SharedString>,
}

impl EventEmitter<UpdateBannerEvent> for UpdateBanner {}

impl UpdateBanner {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self {
            copied: None,
            status: None,
            manual: false,
            notes_url: None,
        }
    }

    /// `None` for no card at all (up to date, checking, or dismissed).
    pub fn set_status(&mut self, status: Option<UpdateStatus>, cx: &mut Context<Self>) {
        self.notes_url = match &status {
            Some(UpdateStatus::Available { notes_url, .. }) => {
                notes_url.clone().map(SharedString::from)
            }
            Some(UpdateStatus::Failed { release_url, .. }) => {
                release_url.clone().map(SharedString::from)
            }
            _ => None,
        };
        self.status = status;
        cx.notify();
    }

    pub fn set_manual(&mut self, manual: bool, cx: &mut Context<Self>) {
        self.manual = manual;
        cx.notify();
    }

    /// The Copy button already pressed, for stories.
    #[cfg(feature = "stories")]
    pub(crate) fn mark_copied(&mut self, command: &str) {
        self.copied = Some(command.to_owned());
    }

    pub fn status(&self) -> Option<&UpdateStatus> {
        self.status.as_ref()
    }

    fn button(
        id: &'static str,
        label: &'static str,
        contained: bool,
        event: UpdateBannerEvent,
        cx: &mut Context<Self>,
    ) -> Button {
        let view = cx.entity().downgrade();
        let button =
            Button::new(id, label)
                .text()
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| {
                    view.update(cx, |_, cx| cx.emit(event)).ok();
                });
        if contained { button.primary() } else { button }
    }
}

/// What the card says in a state: its mark, a short title and a one-line detail.
struct Words {
    severity: Severity,
    icon: LoungeIcon,
    title: &'static str,
    detail: String,
}

impl UpdateBanner {
    fn words(&self, status: &UpdateStatus) -> Option<Words> {
        let words = match status {
            UpdateStatus::Available { version, .. } => Words {
                severity: Severity::Info,
                icon: LoungeIcon::Download,
                title: "Update available",
                detail: if self.manual {
                    format!("Version {version} is on the release page.")
                } else {
                    format!("Version {version} is available.")
                },
            },
            UpdateStatus::Downloading { .. } => Words {
                severity: Severity::Info,
                icon: LoungeIcon::Download,
                title: "Downloading update",
                detail: format!("{}% done", status.percent().unwrap_or(0)),
            },
            UpdateStatus::Ready {
                version,
                how: ReadyHow::Restart,
            } => Words {
                severity: Severity::Success,
                icon: LoungeIcon::CircleCheck,
                title: "Update ready",
                detail: format!("Restart to install version {version}."),
            },
            UpdateStatus::Ready {
                version,
                how: ReadyHow::Package { command: None },
            } => Words {
                severity: Severity::Success,
                icon: LoungeIcon::CircleCheck,
                title: "Update downloaded",
                detail: format!(
                    "Open the folder and install version {version} with your package manager."
                ),
            },
            UpdateStatus::Ready {
                version,
                how: ReadyHow::Package { .. },
            } => Words {
                severity: Severity::Success,
                icon: LoungeIcon::CircleCheck,
                title: "Update downloaded",
                detail: format!("Install version {version} with your package manager:"),
            },
            UpdateStatus::Failed { message, .. } => Words {
                severity: Severity::Danger,
                icon: LoungeIcon::CircleAlert,
                title: "Update failed",
                detail: message.clone(),
            },
            UpdateStatus::Unknown | UpdateStatus::Checking | UpdateStatus::UpToDate => {
                return None;
            }
        };
        Some(words)
    }
}

impl Render for UpdateBanner {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(status) = self.status.clone() else {
            // Drawn, but with nothing in it: the shell's notice corner keeps its layout either
            // way.
            return div().id("update-banner-empty").into_any_element();
        };
        let Some(words) = self.words(&status) else {
            return div().id("update-banner-empty").into_any_element();
        };
        let sem = cx.sem().clone();
        let mark = match words.severity {
            Severity::Success => sem.role.positive,
            Severity::Danger => sem.role.danger,
            Severity::Warning => sem.role.warning,
            Severity::Info => sem.role.accent_text,
        };
        let name = format!("{}. {}", words.title, words.detail);
        // One surface: the mark beside a title and a one-line detail, then what the state needs
        // (progress, the install command), then the buttons, right-aligned.
        let head = div()
            .flex()
            .items_start()
            .gap(px(SPACE_SM))
            .child(
                div()
                    .flex_shrink_0()
                    .pt(px(2.))
                    .child(Icon::new(words.icon).size(ICON_MD).color(mark)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(text(Variant::Subtitle2, words.title).text_color(sem.role.text))
                    .child(text(Variant::Body2, words.detail).text_color(sem.role.text_secondary)),
            );
        let mut card = div()
            .id("update-banner")
            .test_support()
            .role(if words.severity == Severity::Danger {
                Role::Alert
            } else {
                Role::Status
            })
            .aria_label(name)
            .w_full()
            .p(px(SPACE_MD))
            .rounded(px(RADIUS_MD))
            .bg(sem.role.surface)
            .border_1()
            .border_color(sem.role.hairline)
            .shadow_md()
            .flex()
            .flex_col()
            .gap(px(SPACE_SM))
            .child(head);
        match &status {
            UpdateStatus::Downloading { .. } => {
                card = card.child(LinearProgress::new(
                    "update-progress",
                    Some(f32::from(status.percent().unwrap_or(0))),
                    "Update download progress",
                ));
            }
            UpdateStatus::Ready {
                how:
                    ReadyHow::Package {
                        command: Some(command),
                    },
                ..
            } => {
                card = card.child(
                    div()
                        .id("update-command")
                        .test_support()
                        .role(Role::Note)
                        .aria_label(SharedString::from(command.clone()))
                        .w_full()
                        .px(px(SPACE_SM))
                        .py(px(SPACE_XS))
                        .rounded(px(RADIUS_SM))
                        .bg(sem.role.ground)
                        .child(
                            text(Variant::Body2, command.clone())
                                .font_family("monospace")
                                .text_color(sem.role.text),
                        ),
                );
            }
            _ => {}
        }
        // A download has nothing to press: no empty row under the bar.
        if !matches!(status, UpdateStatus::Downloading { .. }) {
            card = card.child(self.buttons(&status, cx));
        }
        card.into_any_element()
    }
}

impl UpdateBanner {
    /// Copies the install command; the label says so afterwards.
    fn copy_button(&self, command: String, cx: &mut Context<Self>) -> Button {
        let (icon, label) = copy_label(self.copied.as_deref() == Some(command.as_str()));
        let view = cx.entity().downgrade();
        Button::new("update-copy-command", label)
            .primary()
            .size(ButtonSize::Sm)
            .start_icon(icon)
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                let command = command.clone();
                view.update(cx, |banner, cx| {
                    banner.copied = Some(command);
                    cx.notify();
                })
                .ok();
            })
    }

    fn buttons(&self, status: &UpdateStatus, cx: &mut Context<Self>) -> Div {
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(SPACE_XS));
        // Nothing to dismiss while a transfer runs (it would hide the progress without stopping
        // it); everywhere else the card can be put away until the next version. Dismiss first,
        // so the state's own action ends the row.
        if !matches!(status, UpdateStatus::Downloading { .. }) {
            row = row.child(Self::button(
                "update-dismiss",
                "Dismiss",
                false,
                UpdateBannerEvent::Dismiss,
                cx,
            ));
        }
        match status {
            UpdateStatus::Available { .. } => {
                if self.notes_url.is_some() {
                    row = row.child(Self::button(
                        "update-release-notes",
                        if self.manual {
                            "Release page"
                        } else {
                            "Release notes"
                        },
                        false,
                        UpdateBannerEvent::ReleaseNotes,
                        cx,
                    ));
                }
                if !self.manual {
                    row = row.child(Self::button(
                        "update-download",
                        "Download",
                        true,
                        UpdateBannerEvent::Download,
                        cx,
                    ));
                }
            }
            UpdateStatus::Downloading { .. } => {}
            UpdateStatus::Ready {
                how: ReadyHow::Restart,
                ..
            } => {
                row = row.child(Self::button(
                    "update-restart",
                    "Restart to update",
                    true,
                    UpdateBannerEvent::Restart,
                    cx,
                ));
            }
            UpdateStatus::Ready {
                how: ReadyHow::Package { command },
                ..
            } => {
                row = row.child(Self::button(
                    "update-show-package",
                    "Show in folder",
                    false,
                    UpdateBannerEvent::ShowPackage,
                    cx,
                ));
                if let Some(command) = command {
                    row = row.child(self.copy_button(command.clone(), cx));
                }
            }
            UpdateStatus::Failed { retryable, .. } => {
                if self.notes_url.is_some() {
                    row = row.child(Self::button(
                        "update-release-notes",
                        "Release page",
                        false,
                        UpdateBannerEvent::ReleaseNotes,
                        cx,
                    ));
                }
                if *retryable {
                    row = row.child(Self::button(
                        "update-retry",
                        "Retry",
                        true,
                        UpdateBannerEvent::Retry,
                        cx,
                    ));
                }
            }
            UpdateStatus::Unknown | UpdateStatus::Checking | UpdateStatus::UpToDate => {}
        }
        row
    }
}

#[cfg(test)]
mod card_tests;

#[cfg(test)]
mod tests {
    use super::{ReadyHow, UpdateStatus};

    fn summary(status: &UpdateStatus) -> String {
        status.summary().1
    }

    #[test]
    fn percent_reports_whole_numbers() {
        let download = |received: u64, total: u64| UpdateStatus::Downloading { received, total };
        assert_eq!(download(0, 0).percent(), Some(0));
        assert_eq!(download(12_138_288, 30_345_720).percent(), Some(40));
        assert_eq!(download(7, 2).percent(), Some(100));
        assert_eq!(UpdateStatus::UpToDate.percent(), None);
    }

    #[test]
    fn the_settings_row_says_what_is_happening() {
        assert_eq!(summary(&UpdateStatus::Checking), "Checking for updates...");
        assert_eq!(summary(&UpdateStatus::UpToDate), "You're up to date.");
        assert_eq!(
            summary(&UpdateStatus::Available {
                version: "1.4.0".into(),
                notes_url: None,
            }),
            "Version 1.4.0 is available."
        );
        assert_eq!(
            summary(&UpdateStatus::Downloading {
                received: 40,
                total: 100,
            }),
            "Downloading update... 40%"
        );
        assert_eq!(
            summary(&UpdateStatus::Ready {
                version: "1.4.0".into(),
                how: ReadyHow::Restart,
            }),
            "Version 1.4.0 is ready: restart to update."
        );
        assert_eq!(
            summary(&UpdateStatus::Ready {
                version: "1.4.0".into(),
                how: ReadyHow::Package {
                    command: Some("sudo apt install '/tmp/a.deb'".into()),
                },
            }),
            "Version 1.4.0 was downloaded. Install it with: sudo apt install '/tmp/a.deb'"
        );
        assert_eq!(
            summary(&UpdateStatus::Ready {
                version: "1.4.0".into(),
                how: ReadyHow::Package { command: None },
            }),
            "Version 1.4.0 was downloaded. Open the download folder and install it with your package manager."
        );
        assert_eq!(
            summary(&UpdateStatus::Failed {
                message: "The download stopped after 3 of 4 bytes.".into(),
                retryable: true,
                release_url: None,
            }),
            "The download stopped after 3 of 4 bytes."
        );
        assert_eq!(
            UpdateStatus::Failed {
                message: "x".into(),
                retryable: false,
                release_url: None,
            }
            .summary()
            .0,
            crate::kit::Severity::Danger
        );
    }

    #[test]
    fn a_check_in_flight_makes_the_button_wait() {
        assert!(UpdateStatus::Checking.busy());
        assert!(
            UpdateStatus::Downloading {
                received: 1,
                total: 2,
            }
            .busy()
        );
        assert!(!UpdateStatus::UpToDate.busy());
        assert!(!UpdateStatus::Unknown.busy());
    }
}
