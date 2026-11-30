//! "Safely Remove": runs the privileged `nvtray-eject` helper through pkexec
//! and reports the outcome as a desktop notification.

use std::collections::HashMap;

use zbus::zvariant::Value;
use zbus::Connection;

/// Installed by the package; the polkit policy grants it to the active user.
const HELPER: &str = "/usr/lib/nvtray/nvtray-eject";

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Value<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;
}

async fn notify(icon: &str, summary: &str, body: &str) {
    let Ok(conn) = Connection::session().await else {
        return;
    };
    let Ok(proxy) = NotificationsProxy::new(&conn).await else {
        return;
    };
    let _ = proxy
        .notify("nvtray", 0, icon, summary, body, &[], HashMap::new(), -1)
        .await;
}

/// Prepares the GPU for unplugging. The caller must have released its own
/// NVML handle first. Returns true once the GPU is off the bus.
pub async fn run() -> bool {
    let out = match tokio::process::Command::new("pkexec").arg(HELPER).output().await {
        Ok(out) => out,
        Err(e) => {
            notify("dialog-error", "Cannot remove the GPU", &format!("pkexec: {e}")).await;
            return false;
        }
    };
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    match out.status.code() {
        Some(0) => {
            notify(
                "media-eject",
                "NVIDIA GPU can be unplugged",
                "The GPU was removed from the system; it is safe to disconnect it now.",
            )
            .await;
            true
        }
        Some(2) => {
            // "PID NAME" lines, or a message when the driver itself is busy.
            let users: Vec<String> = stdout
                .lines()
                .map(|l| match l.split_once(' ') {
                    Some((pid, name)) if pid.parse::<u32>().is_ok() => format!("{name} ({pid})"),
                    _ => l.to_string(),
                })
                .collect();
            notify(
                "dialog-warning",
                "NVIDIA GPU is in use",
                &format!("Close these programs and try again:\n{}", users.join("\n")),
            )
            .await;
            false
        }
        // 126: the authentication dialog was dismissed.
        Some(126) => false,
        _ => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let msg = if stdout.is_empty() { stderr.trim() } else { &stdout };
            notify("dialog-error", "Cannot remove the GPU", msg).await;
            false
        }
    }
}
