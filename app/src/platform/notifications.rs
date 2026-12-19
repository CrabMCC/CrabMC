use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    Info,
    Success,
    Error,
}

static LAST_NOTIFICATION: Mutex<Option<(String, String, Instant)>> = Mutex::new(None);
const DEDUP_WINDOW: Duration = Duration::from_secs(2);

/// Sends a native desktop notification (Linux `notify-send` / Windows WinRT Toast)
/// without blocking the UI thread, requiring a system tray, or introducing GTK3.
pub fn send_system_notification(enabled: bool, title: &str, body: &str, kind: NotificationKind) {
    if !enabled {
        return;
    }
    let title = title.trim();
    let body = body.trim();
    if title.is_empty() && body.is_empty() {
        return;
    }

    // Deduplicate identical notifications within a short window.
    if let Ok(mut last) = LAST_NOTIFICATION.lock() {
        let now = Instant::now();
        if let Some((prev_title, prev_body, prev_at)) = last.as_ref()
            && prev_title == title
            && prev_body == body
            && now.duration_since(*prev_at) < DEDUP_WINDOW
        {
            return;
        }
        *last = Some((title.to_string(), body.to_string(), now));
    }

    dispatch_platform_notification(title, body, kind);
}

#[cfg(target_os = "linux")]
fn dispatch_platform_notification(title: &str, body: &str, kind: NotificationKind) {
    use std::process::{Command, Stdio};

    let urgency = match kind {
        NotificationKind::Error => "critical",
        NotificationKind::Info | NotificationKind::Success => "normal",
    };
    let _ = Command::new("notify-send")
        .args([
            "--app-name=CrabMC",
            "--icon=org.crablauncher.Crab",
            &format!("--urgency={urgency}"),
            "--",
            title,
            body,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(target_os = "windows")]
fn dispatch_platform_notification(title: &str, body: &str, _kind: NotificationKind) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let esc_title = xml_escape(title).replace('\'', "''");
    let esc_body = xml_escape(body).replace('\'', "''");

    let script = format!(
        "$aumid = 'CrabMC'; \
         $regPath = 'HKCU:\\Software\\Classes\\AppUserModelId\\' + $aumid; \
         if (-not (Test-Path $regPath)) {{ New-Item -Path $regPath -Force | Out-Null }}; \
         Set-ItemProperty -Path $regPath -Name 'DisplayName' -Value 'CrabMC' -Force; \
         [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null; \
         [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] > $null; \
         $xml = New-Object Windows.Data.Xml.Dom.XmlDocument; \
         $xml.LoadXml('<toast><visual><binding template=\"ToastGeneric\"><text>{esc_title}</text><text>{esc_body}</text></binding></visual></toast>'); \
         $toast = [Windows.UI.Notifications.ToastNotification]::new($xml); \
         [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($aumid).Show($toast)"
    );

    let _ = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn dispatch_platform_notification(_title: &str, _body: &str, _kind: NotificationKind) {}

#[cfg(target_os = "windows")]
fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}
