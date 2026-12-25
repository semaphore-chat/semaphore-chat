//! The app's GDBus connection to the session bus, which libwebrtc asks the ScreenCast portal over.
//!
//! - **Kept open:** GDBus shares one connection per process and closes it with its last user.
//!   libwebrtc's is a proxy that goes with the share, and the portal forgets a transient restore
//!   token when the connection it was given to closes. So this keeps one reference until the app
//!   exits.
//! - **Listened to:** libwebrtc doesn't say whether the portal's answer had a restore token (with
//!   none, it files the one it sent again), nor whether a failed share had been picked. Both are in
//!   the portal's signal, so this looks for them there. The token itself is not read.

use super::screen_loop::Picked;
use gio_sys::{
    G_BUS_TYPE_SESSION, G_DBUS_SIGNAL_FLAGS_NONE, GDBusConnection, g_bus_get_sync,
    g_dbus_connection_is_closed, g_dbus_connection_set_exit_on_close,
    g_dbus_connection_signal_subscribe, g_dbus_connection_signal_unsubscribe,
};
use glib::ffi::{GVariant, gpointer};
use glib::gobject_ffi::{g_object_ref, g_object_unref};
use glib::translate::from_glib_none;
use glib::{Variant, VariantDict};
use std::ffi::{c_char, c_uint};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, OnceLock};

struct Held(*mut GDBusConnection);

// SAFETY: a GDBusConnection may be used from any thread.
unsafe impl Send for Held {}

static HELD: Mutex<Held> = Mutex::new(Held(null_mut()));

/// A reference to the shared connection, kept in `HELD` too. A closed one (the bus went away) is
/// replaced, or every later share would be handed it.
fn connection() -> Option<Held> {
    let mut held = HELD.lock().unwrap_or_else(|p| p.into_inner());
    // SAFETY: `held` is null or our own reference to a live object.
    unsafe {
        if !held.0.is_null() && g_dbus_connection_is_closed(held.0) != 0 {
            g_object_unref(held.0.cast());
            held.0 = null_mut();
        }
        if held.0.is_null() {
            held.0 = g_bus_get_sync(G_BUS_TYPE_SESSION, null_mut(), null_mut());
            if held.0.is_null() {
                log::warn!("screen share: no session bus, so the portal can't be asked");
                return None;
            }
            // GDBus ends the process when a shared connection is lost, unless told not to.
            g_dbus_connection_set_exit_on_close(held.0, 0);
        }
        Some(Held(g_object_ref(held.0.cast()).cast()))
    }
}

type Answer = Arc<OnceLock<Picked>>;

/// Listens for the portal's answer to one share, until dropped.
pub(super) struct PortalAnswer {
    connection: Held,
    subscription: c_uint,
    answer: Answer,
}

impl PortalAnswer {
    /// To be called before the share asks the portal. `None` without a session bus.
    pub(super) fn listen() -> Option<Self> {
        let connection = connection()?;
        let answer = Answer::default();
        // SAFETY: the strings are static and nul-terminated; `on_response`'s data is a boxed
        // `Answer`, which `drop_answer` frees once GDBus no longer uses it. The callback runs on
        // the default main context, which libwebrtc's wrapper runs while it captures.
        let subscription = unsafe {
            g_dbus_connection_signal_subscribe(
                connection.0,
                c"org.freedesktop.portal.Desktop".as_ptr(),
                c"org.freedesktop.portal.Request".as_ptr(),
                c"Response".as_ptr(),
                null(),
                null(),
                G_DBUS_SIGNAL_FLAGS_NONE,
                Some(on_response),
                Box::into_raw(Box::new(answer.clone())).cast(),
                Some(drop_answer),
            )
        };
        Some(Self {
            connection,
            subscription,
            answer,
        })
    }

    pub(super) fn picked(&self) -> Option<Picked> {
        self.answer.get().copied()
    }
}

impl Drop for PortalAnswer {
    fn drop(&mut self) {
        // SAFETY: our own subscription on our own reference, each given up once.
        unsafe {
            g_dbus_connection_signal_unsubscribe(self.connection.0, self.subscription);
            g_object_unref(self.connection.0.cast());
        }
    }
}

unsafe extern "C" fn on_response(
    _connection: *mut GDBusConnection,
    _sender: *const c_char,
    _path: *const c_char,
    _interface: *const c_char,
    _signal: *const c_char,
    parameters: *mut GVariant,
    data: gpointer,
) {
    // SAFETY: `listen` made `data`, and GDBus lends us `parameters` for the call.
    let (answer, parameters) = unsafe {
        let parameters: Variant = from_glib_none(parameters);
        (&*data.cast::<Answer>(), parameters)
    };
    if let Some(picked) = picked(&parameters) {
        let _ = answer.set(picked);
    }
}

unsafe extern "C" fn drop_answer(data: gpointer) {
    // SAFETY: `listen` boxed it, and GDBus calls this once.
    drop(unsafe { Box::from_raw(data.cast::<Answer>()) });
}

/// What a `Response` says was picked. Only a successful answer to ScreenCast's `Start` has streams;
/// the session's other requests are answered with the same signal.
fn picked(parameters: &Variant) -> Option<Picked> {
    if parameters.type_() != "(ua{sv})" || parameters.child_value(0).get::<u32>() != Some(0) {
        return None;
    }
    let results = VariantDict::new(Some(&parameters.child_value(1)));
    results.contains("streams").then(|| Picked {
        restorable: results.contains("restore_token"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use glib::prelude::*;

    fn response(code: u32, keys: &[&str]) -> Option<Picked> {
        let results = VariantDict::new(None);
        for key in keys {
            results.insert(key, "value");
        }
        picked(&Variant::tuple_from_iter([
            code.to_variant(),
            results.end(),
        ]))
    }

    #[test]
    fn only_a_successful_start_is_a_pick_and_only_a_token_makes_it_restorable() {
        let restorable = |restorable| Some(Picked { restorable });
        assert_eq!(response(0, &["streams", "restore_token"]), restorable(true));
        assert_eq!(response(0, &["streams"]), restorable(false));
        assert_eq!(response(0, &["session_handle"]), None);
        assert_eq!(response(0, &[]), None);
        assert_eq!(response(1, &[]), None, "cancelled");
        assert_eq!(response(2, &["streams", "restore_token"]), None);
        assert_eq!(picked(&"something else".to_variant()), None);
    }
}
