//! What the dock and "All" show while the app has two or more servers (#1575): the owner puts
//! the servers together (`semaphore_core::servers::merge`) and each server's shell draws it.

use super::lounge::{DockPin, DockRest, SheetGroup};
use crate::kit::{SelectField, select_state};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::*;
use semaphore_core::servers::ServerId;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ServersView {
    /// The dock's pins, in their order.
    pub pins: Vec<DockPin>,
    pub rest: DockRest,
    /// Every server's unread together, on the dock's Inbox.
    pub inbox_count: u32,
    /// "All", one group per server.
    pub groups: Vec<SheetGroup>,
}

/// The choices' labels: the servers' names, told apart where two are called the same.
pub fn server_labels<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<SharedString> {
    let mut labels: Vec<SharedString> = Vec::new();
    for name in names {
        let mut label = SharedString::from(name.to_owned());
        let mut number = 1;
        while labels.contains(&label) {
            number += 1;
            label = format!("{name} ({number})").into();
        }
        labels.push(label);
    }
    labels
}

/// Which server something new goes to (a message, a friend request), while there are several.
/// What is typed goes to the chosen one only.
pub(crate) struct ServerChooser {
    select: Entity<SelectState<Vec<SharedString>>>,
    labels: Vec<SharedString>,
    ids: Vec<ServerId>,
}

impl ServerChooser {
    pub(crate) fn new(
        choices: &[(ServerId, String)],
        chosen: &ServerId,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let labels = server_labels(choices.iter().map(|(_, name)| name.as_str()));
        let ids: Vec<ServerId> = choices.iter().map(|(id, _)| id.clone()).collect();
        let row = ids.iter().position(|id| id == chosen);
        Self {
            select: select_state(labels.clone(), row, window, cx),
            labels,
            ids,
        }
    }

    /// `picked` hears the server the person chooses.
    pub(crate) fn subscribe<T: 'static>(
        &self,
        cx: &mut Context<T>,
        mut picked: impl FnMut(&mut T, ServerId, &mut Context<T>) + 'static,
    ) -> Subscription {
        let (labels, ids) = (self.labels.clone(), self.ids.clone());
        cx.subscribe(
            &self.select,
            move |this, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                if let Some(id) = labels
                    .iter()
                    .position(|known| known == label)
                    .and_then(|row| ids.get(row))
                {
                    picked(this, id.clone(), cx);
                }
            },
        )
    }

    pub(crate) fn field(&self, id: &'static str) -> SelectField {
        SelectField::new(id, &self.select, "Server")
    }
}
