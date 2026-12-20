//! The desktop's light or dark setting on Linux, read from the XDG desktop
//! portal. winit reports the system theme on Windows and macOS only.

use eframe::egui::Theme;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";

/// How long the first frame may wait for the portal, so a light desktop does
/// not see a dark window flash. A slower answer is picked up when it arrives.
const FIRST_ANSWER: Duration = Duration::from_millis(200);

/// Follows the desktop's setting from a background thread.
pub(crate) struct SystemTheme {
    updates: Receiver<Theme>,
    current: Option<Theme>,
}

impl SystemTheme {
    /// Starts following the setting. `on_change` runs after every update.
    pub(crate) fn watch(on_change: impl Fn() + Send + 'static) -> Self {
        let (tx, updates) = channel();
        std::thread::spawn(move || {
            // No session bus or no portal: the theme stays unknown.
            let _ = follow(&tx, on_change);
        });
        let current = updates.recv_timeout(FIRST_ANSWER).ok();
        Self { updates, current }
    }

    /// A setting that never changes, for tests.
    #[cfg(test)]
    pub(crate) fn fixed(theme: Theme) -> Self {
        Self {
            updates: channel().1,
            current: Some(theme),
        }
    }

    /// The latest known setting, `None` when the desktop does not report one.
    pub(crate) fn current(&mut self) -> Option<Theme> {
        if let Some(theme) = self.updates.try_iter().last() {
            self.current = Some(theme);
        }
        self.current
    }
}

/// Sends the setting now and on every change, until the bus or the app goes
/// away.
fn follow(tx: &Sender<Theme>, on_change: impl Fn()) -> zbus::Result<()> {
    let connection = Connection::session()?;
    let portal = Proxy::new(
        &connection,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    )?;
    // Subscribed before the first read, so a change in between is not missed.
    let changes = portal.receive_signal_with_args("SettingChanged", &[(0, NAMESPACE), (1, KEY)])?;

    // `ReadOne` is missing from version 1 of the interface, which has `Read`.
    let value: zbus::Result<OwnedValue> = portal
        .call("ReadOne", &(NAMESPACE, KEY))
        .or_else(|_| portal.call("Read", &(NAMESPACE, KEY)));
    if let Some(theme) = value.ok().and_then(|v| theme_of(&v)) {
        if tx.send(theme).is_err() {
            return Ok(());
        }
        on_change();
    }

    for change in changes {
        let body = change.body();
        let Ok((_, _, value)) = body.deserialize::<(&str, &str, Value)>() else {
            continue;
        };
        if let Some(theme) = theme_of(&value) {
            if tx.send(theme).is_err() {
                return Ok(());
            }
            on_change();
        }
    }
    Ok(())
}

/// Reads a `color-scheme` value: 1 is dark and 2 is light. 0 means no
/// preference, which is what GNOME reports in light mode, so it is light too.
/// The portal says to treat unknown numbers as 0. `Read` wraps the number in a
/// second variant.
fn theme_of(value: &Value) -> Option<Theme> {
    match value {
        Value::U32(1) => Some(Theme::Dark),
        Value::U32(_) => Some(Theme::Light),
        Value::Value(inner) => theme_of(inner),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_scheme_values_map_to_themes() {
        assert_eq!(theme_of(&Value::U32(1)), Some(Theme::Dark));
        assert_eq!(theme_of(&Value::U32(2)), Some(Theme::Light));
        assert_eq!(theme_of(&Value::U32(0)), Some(Theme::Light));
        let wrapped = Value::Value(Box::new(Value::U32(1)));
        assert_eq!(theme_of(&wrapped), Some(Theme::Dark));
        assert_eq!(theme_of(&Value::from("dark")), None);
    }

    #[test]
    fn current_keeps_the_latest_update() {
        let (tx, updates) = channel();
        let mut system = SystemTheme {
            updates,
            current: None,
        };
        assert_eq!(system.current(), None);
        tx.send(Theme::Dark).unwrap();
        tx.send(Theme::Light).unwrap();
        assert_eq!(system.current(), Some(Theme::Light));
        assert_eq!(system.current(), Some(Theme::Light));
    }
}
