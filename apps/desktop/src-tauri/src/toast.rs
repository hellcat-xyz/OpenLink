//! Native Windows toasts through the WinRT `ToastNotificationManager` (no extra dependency: the
//! `windows` crate is already part of Tauri). Text is XML-escaped and shown as plain text.
//!
//! Windows shows toasts only for an app with a registered AppUserModelID: the installer's Start
//! menu shortcut carries the bundle identifier. Development builds use the identifier of Windows
//! PowerShell, the documented fallback for unpackaged apps during development. Whether a toast
//! appears on the lock screen and during Do not disturb is decided by Windows settings.

use tauri::AppHandle;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::core::{HSTRING, IInspectable};

/// The identifier of the installed app (its Start menu shortcut).
const APP_ID: &str = "io.github.hellcatxyz.openlink";
/// Windows PowerShell's AppUserModelID, used by development builds that have no shortcut.
const DEV_APP_ID: &str =
    "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe";

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 forbids most control characters.
            c if c.is_control() && c != '\n' && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn shorten(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let short: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", short.trim_end())
    } else {
        short
    }
}

/// One toast.
pub struct Toast {
    /// First line.
    pub title: String,
    /// Second line, may be empty.
    pub body: String,
    /// Replaces an earlier toast with the same tag (notification key or clipboard transfer).
    pub tag: String,
    /// What the UI opens when the toast is clicked.
    pub open: String,
}

fn show_now(app: &AppHandle, toast: &Toast) -> windows::core::Result<()> {
    let body = if toast.body.is_empty() {
        String::new()
    } else {
        format!("<text>{}</text>", escape(&shorten(&toast.body, 240)))
    };
    let xml = format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text>{body}</binding></visual></toast>",
        escape(&shorten(&toast.title, 120)),
    );
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(xml))?;
    let notification = ToastNotification::CreateToastNotification(&document)?;
    // Tags are limited to 64 characters by Windows; ours are opaque ids.
    notification.SetTag(&HSTRING::from(shorten(&toast.tag, 60)))?;
    notification.SetGroup(&HSTRING::from("openlink"))?;
    let handle = app.clone();
    let open = toast.open.clone();
    notification.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_, _| {
            crate::open_view(&handle, &open);
            Ok(())
        },
    ))?;
    let id = if cfg!(debug_assertions) {
        DEV_APP_ID
    } else {
        APP_ID
    };
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id))?.Show(&notification)
}

/// Shows a toast on the main thread (WinRT needs an initialized apartment). Failures, for example
/// a portable copy without a Start menu shortcut, are logged without content.
pub fn show(app: &AppHandle, toast: Toast) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(error) = show_now(&handle, &toast) {
            tracing::warn!(code = error.code().0, "toast not shown");
        }
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_escaped_and_text_shortened() {
        assert_eq!(
            escape("<b>&\"x'</b>\u{7}"),
            "&lt;b&gt;&amp;&quot;x&apos;&lt;/b&gt; "
        );
        assert_eq!(shorten("abcdef", 3), "abc…");
        assert_eq!(shorten("ab", 3), "ab");
        assert_eq!(shorten("😀😀😀😀", 2), "😀😀…");
    }
}
