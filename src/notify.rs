//! Notifications for business workspaces: Windows toasts and, optionally, a push to the
//! user's phone (ntfy.sh or a Telegram bot, with the topic or token kept in the vault).
//! Only a one-line summary is ever sent, redacted, never a payload. Text and secrets reach
//! PowerShell as environment variables, never on its command line.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// The fake notifier (design §6.4, R11): set in a test instance (ORCH_HOME that isn't the
/// default data dir). Toasts and pushes are then recorded, never sent: appended to this file
/// and kept in memory. Tests always use the fake.
static FAKE_LOG: Mutex<Option<PathBuf>> = Mutex::new(None);
static RECORDED: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());
/// How many real notifications were started (always 0 under test).
static SENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Record notifications instead of sending them, appending each to `log`.
pub fn use_fake(log: PathBuf) {
    *FAKE_LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some(log);
}

fn is_fake() -> bool {
    cfg!(test) || FAKE_LOG.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// (kind, title, body) of the notifications the fake recorded (the last 200).
#[allow(dead_code)]
pub fn recorded() -> Vec<(String, String, String)> {
    RECORDED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The fake: keep it, and log it in a test instance. Returns whether it was faked.
fn fake(kind: &str, title: &str, body: &str) -> bool {
    if !is_fake() {
        return false;
    }
    let mut r = RECORDED.lock().unwrap_or_else(|e| e.into_inner());
    if r.len() >= 200 {
        r.remove(0);
    }
    r.push((kind.to_string(), title.to_string(), body.to_string()));
    drop(r);
    if let Some(log) = FAKE_LOG.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        fake_log(&log, kind, title, body);
    }
    true
}

/// One line of the fake notification log (tab-separated), through the scrubber.
fn fake_log(log: &std::path::Path, kind: &str, title: &str, body: &str) {
    let text = format!("{}\t{kind}\t{title}\t{body}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    let _ = crate::scrub::append_text(log, &text);
}

/// (id, label) of the events the user can choose to be notified about.
pub const EVENTS: [(&str, &str); 6] = [
    ("urgent", "Urgent queue items"),
    ("schedule", "Finished scheduled runs"),
    ("budget", "Budget alerts"),
    ("deadline", "Orders at risk of missing their deadline"),
    ("usage", "Usage gates"),
    ("pipeline_review", "Pipeline items ready for your review"),
];

/// Phone channels and the vault secrets each one needs.
pub fn phone_secrets(channel: &str) -> &'static [&'static str] {
    match channel {
        "ntfy" => &["NTFY_TOPIC"],
        "telegram" => &["TELEGRAM_BOT_TOKEN", "TELEGRAM_CHAT_ID"],
        _ => &[],
    }
}

/// One line, redacted and short: what a notification may carry.
pub fn summary_line(title: &str, body: &str) -> (String, String) {
    use crate::vault::{redact_line, Shape};
    (redact_line(title, Shape::OneLine, 80), redact_line(body, Shape::OneLine, 200))
}

fn powershell(script: &str, env: &[(&str, String)]) {
    // Tests and test instances never pop real toasts or push to a phone.
    if is_fake() {
        return;
    }
    SENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut c = Command::new("powershell.exe");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in env {
        c.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let _ = c.spawn();
}

const TOAST: &str = r#"
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null
$x = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02)
$t = $x.GetElementsByTagName('text')
$t.Item(0).AppendChild($x.CreateTextNode($env:ORCH_TITLE)) > $null
$t.Item(1).AppendChild($x.CreateTextNode($env:ORCH_BODY)) > $null
$n = New-Object Windows.UI.Notifications.ToastNotification $x
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe').Show($n)
"#;

/// A Windows toast.
pub fn toast(title: &str, body: &str) {
    let (t, b) = summary_line(title, body);
    if fake("toast", &t, &b) {
        return;
    }
    powershell(TOAST, &[("ORCH_TITLE", format!("Orchestrator: {t}")), ("ORCH_BODY", b)]);
}

/// A push to the user's phone through `channel`, with its secrets from the vault.
pub fn push(channel: &str, secrets: &[(String, String)], title: &str, body: &str) {
    let (t, b) = summary_line(title, body);
    if fake(&format!("push:{channel}"), &t, &b) {
        return;
    }
    let get = |k: &str| secrets.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    match channel {
        "ntfy" => powershell(
            "Invoke-RestMethod -Method Post -Uri ('https://ntfy.sh/' + $env:ORCH_TOPIC) -Headers @{ Title = $env:ORCH_TITLE } -Body ([Text.Encoding]::UTF8.GetBytes($env:ORCH_BODY)) | Out-Null",
            &[("ORCH_TOPIC", get("NTFY_TOPIC")), ("ORCH_TITLE", format!("Orchestrator: {t}")), ("ORCH_BODY", b)],
        ),
        "telegram" => powershell(
            "Invoke-RestMethod -Method Post -Uri ('https://api.telegram.org/bot' + $env:ORCH_TOKEN + '/sendMessage') -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes((@{ chat_id = $env:ORCH_CHAT; text = ($env:ORCH_TITLE + [char]10 + $env:ORCH_BODY) } | ConvertTo-Json))) | Out-Null",
            &[("ORCH_TOKEN", get("TELEGRAM_BOT_TOKEN")), ("ORCH_CHAT", get("TELEGRAM_CHAT_ID")), ("ORCH_TITLE", format!("Orchestrator: {t}")), ("ORCH_BODY", b)],
        ),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fake log's writer redacts a vault secret in what it's given (scrub plan K3): the
    /// test instance's log has no exception to the one-scrubber rule.
    #[test]
    fn fake_notify_log_via_scrub() {
        let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let value = format!("nfy-{:016x}", rand::random::<u64>());
        crate::vault::tests::add_secret("NOTIFY_LEAK", &value);
        let dir = std::env::temp_dir().join(format!("orch-notify-scrub-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("notifications-fake.log");
        fake_log(&log, "toast", &format!("title {value}"), &format!("body\t{value}"));
        let text = std::fs::read_to_string(&log).unwrap();
        assert_eq!(crate::vault::tests::leak(&text, &value), None, "{text}");
        assert!(text.ends_with("\ttoast\ttitle [secret:NOTIFY_LEAK]\tbody\t[secret:NOTIFY_LEAK]\n"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notifications_carry_one_short_line() {
        let long = "word ".repeat(100);
        let (t, b) = summary_line("Urgent:\nnew   item", &format!("line one\nline two {long}"));
        assert_eq!(t, "Urgent: new item");
        assert!(!b.contains('\n'));
        assert!(b.chars().count() <= 200);
        assert!(b.ends_with('…'));
    }

    #[test]
    fn phone_channels_name_their_vault_secrets() {
        assert_eq!(phone_secrets("ntfy"), &["NTFY_TOPIC"]);
        assert_eq!(phone_secrets("telegram"), &["TELEGRAM_BOT_TOKEN", "TELEGRAM_CHAT_ID"]);
        assert!(phone_secrets("").is_empty());
    }

    /// No test sends a real push or toast (R11): they're recorded by the fake instead.
    #[test]
    fn no_test_sends_a_real_push() {
        let secrets = vec![("NTFY_TOPIC".to_string(), "fake-topic".to_string())];
        push("ntfy", &secrets, "Fake title", "fake body from no_test_sends_a_real_push");
        toast("Fake toast", "fake body from no_test_sends_a_real_push");
        let r = recorded();
        assert!(r.iter().any(|(k, t, _)| k == "push:ntfy" && t == "Fake title"), "{r:?}");
        assert!(r.iter().any(|(k, t, _)| k == "toast" && t == "Fake toast"), "{r:?}");
        assert_eq!(SENT.load(std::sync::atomic::Ordering::Relaxed), 0, "a test started a real notification");
    }
}
