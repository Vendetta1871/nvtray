// nvtray - NVIDIA GPU activity tray icon for Linux (StatusNotifierItem).
// Copyright (C) 2026 Vendetta1871
//
// This program is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General
// Public License for more details.
//
// You should have received a copy of the GNU General Public License along
// with this program. If not, see <https://www.gnu.org/licenses/>.

//! Follows the desktop's light/dark preference, so the icon stays readable
//! on both a dark and a light panel.
//!
//! The preference comes from the XDG desktop portal
//! (`org.freedesktop.appearance` / `color-scheme`), which KDE, GNOME and
//! others keep in sync with their color scheme and which pushes changes at
//! us over D-Bus. Without a portal we fall back to reading KDE's
//! `kdeglobals` on a timer. `NVTRAY_THEME=light|dark` pins the icon.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

/// How often the color scheme is re-read when no portal pushes changes.
const RECHECK_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
}

static IS_LIGHT: AtomicBool = AtomicBool::new(false);

/// The theme detected so far; cheap enough to call on every icon repaint.
pub fn current() -> Theme {
    if IS_LIGHT.load(Ordering::Relaxed) {
        Theme::Light
    } else {
        Theme::Dark
    }
}

fn store(theme: Theme) {
    IS_LIGHT.store(theme == Theme::Light, Ordering::Relaxed);
}

/// Detects the theme once; call before showing the icon for the first time.
pub async fn init() {
    if let Some(theme) = forced() {
        store(theme);
        return;
    }
    let portal = portal().await;
    store(detect(portal.as_ref()).await);
}

/// Keeps [`current`] in sync with the desktop for the rest of the run.
pub async fn watch() {
    if forced().is_some() {
        return;
    }
    let portal = portal().await;
    store(detect(portal.as_ref()).await);

    // Live updates whenever the portal answers; otherwise poll kdeglobals.
    let mut changes = match &portal {
        Some(p) if portal_theme(p).await.is_some() => p.receive_setting_changed().await.ok(),
        _ => None,
    };
    loop {
        match changes.as_mut() {
            // A closed stream means the portal went away: back to polling.
            Some(stream) => {
                if stream.next().await.is_none() {
                    changes = None;
                }
            }
            None => tokio::time::sleep(RECHECK_INTERVAL).await,
        }
        store(detect(portal.as_ref()).await);
    }
}

fn forced() -> Option<Theme> {
    match std::env::var("NVTRAY_THEME").ok()?.trim().to_ascii_lowercase().as_str() {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    }
}

async fn detect(portal: Option<&PortalSettingsProxy<'_>>) -> Theme {
    if let Some(portal) = portal {
        if let Some(theme) = portal_theme(portal).await {
            return theme;
        }
    }
    kde_theme().unwrap_or(Theme::Dark)
}

#[zbus::proxy(
    interface = "org.freedesktop.portal.Settings",
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop"
)]
trait PortalSettings {
    fn read_one(&self, namespace: &str, key: &str) -> zbus::Result<OwnedValue>;

    /// Predecessor of `ReadOne`, still the only one older portals have.
    fn read(&self, namespace: &str, key: &str) -> zbus::Result<OwnedValue>;

    #[zbus(signal)]
    fn setting_changed(
        &self,
        namespace: String,
        key: String,
        value: OwnedValue,
    ) -> zbus::Result<()>;
}

async fn portal() -> Option<PortalSettingsProxy<'static>> {
    let conn = Connection::session().await.ok()?;
    PortalSettingsProxy::new(&conn).await.ok()
}

/// `color-scheme`: 1 = prefer dark, 2 = prefer light, 0 = no preference.
async fn portal_theme(portal: &PortalSettingsProxy<'_>) -> Option<Theme> {
    const NAMESPACE: &str = "org.freedesktop.appearance";
    const KEY: &str = "color-scheme";

    let value = match portal.read_one(NAMESPACE, KEY).await {
        Ok(v) => v,
        Err(_) => portal.read(NAMESPACE, KEY).await.ok()?,
    };
    match as_u32(&value)? {
        1 => Some(Theme::Dark),
        2 => Some(Theme::Light),
        _ => None,
    }
}

/// Unwraps the variant, which some portals nest one level deeper.
fn as_u32(value: &Value<'_>) -> Option<u32> {
    match value {
        Value::U32(n) => Some(*n),
        Value::Value(inner) => as_u32(inner),
        _ => None,
    }
}

/// KDE stores the active color scheme in `kdeglobals`; its window background
/// says whether the panel around our icon is light or dark.
fn kde_theme() -> Option<Theme> {
    for path in kdeglobals_paths() {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some((r, g, b)) = color_of(&text, "[Colors:Window]", "BackgroundNormal") {
            let luma = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
            return Some(if luma > 128.0 { Theme::Light } else { Theme::Dark });
        }
    }
    None
}

fn kdeglobals_paths() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(home) = std::env::var("XDG_CONFIG_HOME") {
        dirs.push(std::path::PathBuf::from(home));
    } else if let Ok(home) = std::env::var("HOME") {
        dirs.push(std::path::Path::new(&home).join(".config"));
    }
    let system = std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".into());
    dirs.extend(system.split(':').filter(|d| !d.is_empty()).map(Into::into));
    dirs.iter().map(|d| d.join("kdeglobals")).collect()
}

/// Reads an `r,g,b` key out of one INI section.
fn color_of(text: &str, section: &str, key: &str) -> Option<(u8, u8, u8)> {
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == section;
        } else if inside {
            let Some(rest) = line.strip_prefix(key) else {
                continue;
            };
            let Some(value) = rest.trim_start().strip_prefix('=') else {
                continue;
            };
            let mut channels = value.split(',').map(|c| c.trim().parse::<u8>().ok());
            return Some((channels.next()??, channels.next()??, channels.next()??));
        }
    }
    None
}
