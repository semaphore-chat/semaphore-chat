//! The storage section: the usage filter and the count, the per-user table (username, used of
//! quota with a bar, the percentage, the file count, quota and recalculate), its states and the
//! "Load more" foot, after `AdminStoragePage.tsx`. The table is the kit's; on a phone its columns
//! become one stacked row per user.

use super::{COLUMNS, StorageEvent, StoragePage, quota_action, recalc_action};
use crate::community_settings::common::{
    empty_line, list, loading_rows, settings_group, settings_row,
};
use crate::community_settings::rules::{failure, running};
use crate::format::file_size;
use crate::kit::{
    Alert, Align, Button, ButtonSize, IconButton, IconButtonVariant, Pill, SelectField, Severity,
    Table, TableColumn, TableRow, Variant, spacing, text,
};
use crate::theme::{Sem, SemTheme};
use gpui_kit::component::progress::Progress as KitProgress;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{LoadState, StorageRow};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::RADIUS_FULL;

/// The percentage's text and bar colour: the accent to 75, the warning to 90, then the error.
fn usage_color(percent: f64, sem: &Sem) -> Hsla {
    if percent >= 90. {
        sem.role.danger
    } else if percent >= 75. {
        sem.role.warning
    } else {
        sem.role.accent
    }
}

/// A user's use: `percent` of the bar, in the severity's colour on a 20% track of it (the kit's
/// `LinearProgress` paints only the accent, which would hide the warning and error states).
fn usage_bar(id: SharedString, label: String, percent: f64, color: Hsla) -> impl IntoElement {
    div().child(
        KitProgress::new(id)
            .accessibility_label(label)
            .color(color)
            .value(percent.clamp(0., 100.) as f32)
            .loading(false)
            .h(px(6.))
            .rounded(px(RADIUS_FULL))
            .bg(color.opacity(0.2)),
    )
}

impl StoragePage {
    pub(super) fn storage_card(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let title = match self.view.state {
            LoadState::Ready => format!("Users ({})", self.view.total),
            _ => "Storage".to_owned(),
        };
        let filters = self.filters(narrow, cx);
        let table: AnyElement = match &self.view.state {
            LoadState::Loading => loading_rows("admin-storage-loading", "Loading storage", 6),
            LoadState::Failed { error } => div()
                .flex()
                .flex_col()
                .items_start()
                .gap(spacing(1.5))
                .child(Alert::new(
                    "admin-storage-rows-alert-1",
                    Severity::Danger,
                    format!("Failed to load user storage data: {}", error.line()),
                ))
                .child(
                    Button::new("admin-storage-retry", "Try again")
                        .soft()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(StorageEvent::Retry))),
                )
                .into_any_element(),
            LoadState::Ready if self.view.rows.is_empty() => empty_line(
                if self.view.min_percent > 0 {
                    format!(
                        "No users found with \u{2265}{}% storage usage",
                        self.view.min_percent
                    )
                } else {
                    "No users found".to_owned()
                },
                cx,
            )
            .into_any_element(),
            LoadState::Ready if narrow => {
                let rows: Vec<AnyElement> = self
                    .view
                    .rows
                    .iter()
                    .map(|row| self.phone_row(row, cx))
                    .collect();
                list("admin-storage-list", "User storage")
                    .children(rows)
                    .into_any_element()
            }
            LoadState::Ready => self.table(cx),
        };
        let more = (self.view.state == LoadState::Ready && self.view.more).then(|| {
            div().flex().justify_center().pt(spacing(1.)).child(
                Button::new("admin-storage-more", "Load more")
                    .soft()
                    .loading(self.view.loading_more)
                    .disabled(self.view.loading_more)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(StorageEvent::LoadMore))),
            )
        });
        settings_group(
            title,
            div()
                .flex()
                .flex_col()
                .gap(spacing(1.5))
                .child(filters)
                .child(table)
                .children(more),
            cx,
        )
        .into_any_element()
    }

    fn filters(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let sem = cx.sem();
        let filter = div()
            .when(narrow, |field| field.w_full())
            .when(!narrow, |field| field.w(px(220.)))
            .child(SelectField::new(
                "admin-storage-filter",
                &self.filter,
                "Usage",
            ));
        let showing = (self.view.min_percent > 0)
            .then(|| Pill::new(format!("Showing users \u{2265}{}%", self.view.min_percent)));
        let mut row = div().w_full().flex().gap(spacing(2.));
        if narrow {
            row = row.flex_col().items_start();
        } else {
            row = row.items_center().flex_wrap();
        }
        row.child(filter)
            .children(showing)
            .when(!narrow, |row| row.child(div().flex_1()))
            .children((self.view.state == LoadState::Ready).then(|| {
                text(Variant::Body2, format!("{} users", self.view.total))
                    .whitespace_nowrap()
                    .text_color(sem.role.text_secondary)
            }))
    }

    /// The kit table: the columns' headings over one row per user.
    fn table(&self, cx: &mut Context<Self>) -> AnyElement {
        let columns = vec![
            TableColumn::new("user", COLUMNS[0]),
            TableColumn::new("used", COLUMNS[1]),
            TableColumn::new("percent", COLUMNS[2]).align(Align::End),
            TableColumn::new("files", COLUMNS[3]).align(Align::End),
            TableColumn::new("actions", COLUMNS[4]),
        ];
        let rows: Vec<TableRow> = self
            .view
            .rows
            .iter()
            .map(|row| {
                TableRow::new(row.user_id.clone())
                    .cell(
                        "user",
                        text(Variant::Body2, row.username.clone())
                            .font_weight(FontWeight(500.))
                            .text_color(cx.sem().role.text),
                    )
                    .cell("used", self.usage_cell(row, cx))
                    .cell("percent", self.percent_text(row, cx))
                    .cell(
                        "files",
                        text(Variant::Body2, row.file_count.to_string())
                            .whitespace_nowrap()
                            .text_color(cx.sem().role.text),
                    )
                    .cell(
                        "actions",
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(self.actions(row, true, cx)),
                    )
            })
            .collect();
        // A refusal goes under the table as an Alert, not in the (truncating) actions cell:
        // full width, and announced.
        let errors: Vec<AnyElement> = self
            .view
            .rows
            .iter()
            .filter_map(|row| {
                self.row_error(row).map(|message| {
                    Alert::new(
                        SharedString::from(format!("admin-storage-error-{}", row.user_id)),
                        Severity::Danger,
                        format!("{}: {message}", row.username),
                    )
                    .into_any_element()
                })
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(spacing(1.))
            .child(
                Table::new("User storage", columns, rows)
                    .id("admin-storage-table")
                    .min_width(px(760.)),
            )
            .children(errors)
            .into_any_element()
    }

    /// One user's use on a phone: who, used of quota with a bar, the percentage and files, the
    /// actions, and a refusal under the row it belongs to.
    fn phone_row(&self, row: &StorageRow, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let color = usage_color(row.percent_used, &sem);
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(1.))
            .child(
                text(Variant::Body2, row.username.clone())
                    .font_weight(FontWeight(500.))
                    .truncate()
                    .min_w_0()
                    .text_color(sem.role.text),
            )
            .child(
                text(
                    Variant::Caption,
                    format!(
                        "{} of {}",
                        file_size(row.used_bytes),
                        file_size(row.quota_bytes)
                    ),
                )
                .truncate()
                .text_color(sem.role.text_secondary),
            )
            .child(self.usage_bar(row, color))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(spacing(1.))
                    .child(self.percent_text(row, cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(spacing(1.))
                            .child(
                                text(Variant::Body2, row.file_count.to_string())
                                    .whitespace_nowrap()
                                    .text_color(sem.role.text),
                            )
                            .child(
                                text(
                                    Variant::Caption,
                                    if row.file_count == 1 { "file" } else { "files" },
                                )
                                .text_color(sem.role.text_secondary),
                            ),
                    ),
            )
            .child(self.actions(row, false, cx));
        let error = self.row_error(row).map(|message| {
            div().w_full().pb(spacing(1.)).child(Alert::new(
                "admin-storage-rows-alert-2",
                Severity::Danger,
                message,
            ))
        });
        settings_row(
            SharedString::from(format!("admin-storage-row-{}", row.user_id)),
            row.username.clone(),
            cx,
        )
        .flex_col()
        .items_start()
        .children(error)
        .child(body)
        .into_any_element()
    }

    fn usage_cell(&self, row: &StorageRow, cx: &Context<Self>) -> Div {
        let sem = cx.sem();
        let color = usage_color(row.percent_used, sem);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(spacing(1.))
                    .child(
                        text(Variant::Caption, file_size(row.used_bytes))
                            .whitespace_nowrap()
                            .text_color(sem.role.text_secondary),
                    )
                    .child(
                        text(Variant::Caption, file_size(row.quota_bytes))
                            .whitespace_nowrap()
                            .text_color(sem.role.text_secondary),
                    ),
            )
            .child(self.usage_bar(row, color))
    }

    fn usage_bar(&self, row: &StorageRow, color: Hsla) -> impl IntoElement {
        usage_bar(
            SharedString::from(format!("admin-storage-bar-{}", row.user_id)),
            format!("{} storage used", row.username),
            row.percent_used,
            color,
        )
    }

    fn percent_text(&self, row: &StorageRow, cx: &Context<Self>) -> impl IntoElement {
        let sem = cx.sem();
        text(Variant::Body2, format!("{:.1}%", row.percent_used))
            .font_weight(FontWeight::BOLD)
            .whitespace_nowrap()
            .text_color(usage_color(row.percent_used, sem))
    }

    /// A user's two actions: labelled buttons on a phone, compact icon buttons in the table.
    fn actions(&self, row: &StorageRow, compact: bool, cx: &mut Context<Self>) -> Div {
        let id = row.user_id.clone();
        let recalc = recalc_action(&row.user_id);
        let quota = quota_action(&row.user_id);
        let recalc_busy = running(&self.view.op, &recalc);
        let quota_busy = self.busy(&quota);
        let row_label = row.username.clone();
        let (quota_button, recalc_button): (AnyElement, AnyElement) = if compact {
            (
                IconButton::new(
                    SharedString::from(format!("admin-storage-quota-{}", row.user_id)),
                    LoungeIcon::HardDrive,
                    format!("Storage quota for {row_label}"),
                )
                .small()
                .variant(IconButtonVariant::Soft)
                .disabled(quota_busy)
                .on_click(cx.listener({
                    let id = id.clone();
                    move |page, _, window, cx| page.open_quota(&id, window, cx)
                }))
                .into_any_element(),
                IconButton::new(
                    SharedString::from(format!("admin-storage-recalc-{}", row.user_id)),
                    LoungeIcon::RefreshCw,
                    format!("Recalculate storage for {row_label}"),
                )
                .small()
                .variant(IconButtonVariant::Soft)
                .loading(recalc_busy)
                .disabled(recalc_busy)
                .on_click(cx.listener({
                    let id = id.clone();
                    move |page, _, _, cx| page.recalculate(&id, cx)
                }))
                .into_any_element(),
            )
        } else {
            (
                Button::new(
                    SharedString::from(format!("admin-storage-quota-{}", row.user_id)),
                    "Quota",
                )
                .soft()
                .size(ButtonSize::Sm)
                .start_icon(LoungeIcon::HardDrive)
                .disabled(quota_busy)
                .on_click(cx.listener({
                    let id = id.clone();
                    move |page, _, window, cx| page.open_quota(&id, window, cx)
                }))
                .into_any_element(),
                Button::new(
                    SharedString::from(format!("admin-storage-recalc-{}", row.user_id)),
                    "Recalculate",
                )
                .soft()
                .size(ButtonSize::Sm)
                .start_icon(LoungeIcon::RefreshCw)
                .loading(recalc_busy)
                .disabled(recalc_busy)
                .on_click(cx.listener({
                    let id = id.clone();
                    move |page, _, _, cx| page.recalculate(&id, cx)
                }))
                .into_any_element(),
            )
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(spacing(1.))
            .child(quota_button)
            .child(recalc_button)
    }

    /// Why the last change on this row was refused, if it was.
    fn row_error(&self, row: &StorageRow) -> Option<String> {
        let recalc = recalc_action(&row.user_id);
        let quota = quota_action(&row.user_id);
        failure(&self.view.op, &recalc)
            .or_else(|| failure(&self.view.op, &quota))
            .map(|error| error.line().to_owned())
    }
}
