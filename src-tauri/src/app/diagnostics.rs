//! Logging to a local file and a privacy-safe diagnostics report.

use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use tracing_appender::non_blocking::WorkerGuard;

use crate::settings::Settings;

const LOG_FILE: &str = "utter.log";
const MAX_LOG_BYTES: u64 = 1024 * 1024;
const KEEP_LOGS: usize = 5;
const REPORT_LINES: usize = 200;

fn key_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(gsk_|sk-)[A-Za-z0-9_\-]{8,}|AIza[0-9A-Za-z_\-]{20,}").unwrap_or_else(|_| Regex::new("$^").expect("trivial regex")))
}

pub fn redact(text: &str) -> String {
    key_pattern().replace_all(text, "[redacted]").into_owned()
}

/// Rotates `utter.log` → `utter.log.1` … when it exceeds 1 MB (5 files kept).
fn rotate(dir: &Path) {
    let current = dir.join(LOG_FILE);
    let big = std::fs::metadata(&current).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false);
    if !big {
        return;
    }
    for i in (1..KEEP_LOGS - 1).rev() {
        let _ = std::fs::rename(dir.join(format!("{LOG_FILE}.{i}")), dir.join(format!("{LOG_FILE}.{}", i + 1)));
    }
    let _ = std::fs::rename(&current, dir.join(format!("{LOG_FILE}.1")));
}

pub fn init_logging(log_dir: &Path) -> Option<WorkerGuard> {
    std::fs::create_dir_all(log_dir).ok()?;
    rotate(log_dir);
    let file = std::fs::OpenOptions::new().create(true).append(true).open(log_dir.join(LOG_FILE)).ok()?;
    let (writer, guard) = tracing_appender::non_blocking(file);
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(writer).with_ansi(false).try_init().ok()?;
    Some(guard)
}

pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("panic: {}", redact(&info.to_string()));
        default(info);
    }));
}

/// What the report adds on Windows, where nobody can look at the computer again: one report must
/// explain a failure. Empty on the Mac, and its report stays as it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiagnosticsExtra {
    pub lines: Vec<(String, String)>,
    /// The helper's failures (`wire::log_line`).
    pub helper_log: String,
    /// The user's folder as Windows may write it; none of it stays in the report.
    pub homes: Vec<String>,
}

#[cfg(not(windows))]
pub fn extra(_settings: &Settings) -> DiagnosticsExtra {
    DiagnosticsExtra::default()
}

#[cfg(windows)]
pub fn extra(settings: &Settings) -> DiagnosticsExtra {
    use crate::agents::{helper_copy, service, win_user, wire};
    let home = wire::home_dir();
    let copy = helper_copy::path(&home);
    let line = |name: &str, value: String| (name.to_string(), value);
    let lines = vec![
        line("System", crate::platform::os_text()),
        line("WebView2", tauri::webview_version().unwrap_or_else(|e| format!("none ({e})"))),
        line("Agents", format!("{:?}", service::status(&settings.agents))),
        line("Displays", format!("{:?}", super::win::monitors())),
        line("Island", super::overlay::facts()),
        line("Helper copy", format!("{}: {}", copy.display(), if copy.is_file() { "yes" } else { "no" })),
    ];
    let helper_log = wire::helper_log_path()
        .and_then(|path| std::fs::read(path).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    // As the environment has it, with short names, and as the disk has it.
    let real = std::fs::canonicalize(&home).ok().map(|p| p.to_string_lossy().replace(r"\\?\", ""));
    let homes = [Some(home.to_string_lossy().into_owned()), win_user::short_path(&home), real];
    DiagnosticsExtra { lines, helper_log, homes: homes.into_iter().flatten().collect() }
}

/// Replaces the user's folder by `~` however it is written: with `\`, `\\` (JSON) or `/` between
/// its parts, in any case, at the end of a name only (`Иван` is not hidden in `Иванов`).
pub fn hide_home(text: &str, homes: &[String]) -> String {
    let mut homes: Vec<Vec<String>> = homes
        .iter()
        .map(|home| home.split(['\\', '/']).filter(|part| !part.is_empty()).map(regex::escape).collect())
        // A disk alone is nobody's folder.
        .filter(|parts: &Vec<String>| parts.len() > 1)
        .collect();
    // `D:\me\profile` before `D:\me`.
    homes.sort_by_key(|parts| std::cmp::Reverse(parts.len()));
    let mut out = text.to_string();
    for parts in homes {
        let pattern = format!(r"(?i){}($|[^\p{{L}}\p{{N}}])", parts.join(r"[\\/]+"));
        match Regex::new(&pattern) {
            Ok(re) => out = re.replace_all(&out, "~$1").into_owned(),
            // Better no report than one with the user's name in it.
            Err(_) => return "The report is withheld: the user's folder could not be hidden.\n".to_string(),
        }
    }
    out
}

/// What explains a failure and is said only now and then: after a day with agents their events
/// would leave none of it among the report's last lines.
const FACTS: [&str; 7] =
    [" starting", "system: ", "helper copy", "agents connected", "agents socket", "overlay placed", "notch rest facts"];

/// The latest line of each of [`FACTS`] that is not among the last lines.
fn facts(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    let earlier = &lines[..lines.len().saturating_sub(REPORT_LINES)];
    let last = &lines[earlier.len()..];
    let mut found: Vec<usize> = FACTS
        .iter()
        .filter(|fact| !last.iter().any(|line| line.contains(**fact)))
        .filter_map(|fact| earlier.iter().rposition(|line| line.contains(fact)))
        .collect();
    found.sort_unstable();
    found.dedup();
    found.into_iter().map(|i| format!("{}\n", earlier[i])).collect()
}

fn tail(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    lines[lines.len().saturating_sub(REPORT_LINES)..].join("\n")
}

pub fn report(settings: &Settings, log_dir: &Path, extra: &DiagnosticsExtra) -> String {
    let log = std::fs::read_to_string(log_dir.join(LOG_FILE)).unwrap_or_default();
    let tail_of_log = tail(&log);
    let settings_json = serde_json::to_string_pretty(settings).unwrap_or_default();
    let mut more = String::new();
    if !extra.lines.is_empty() {
        more.push('\n');
        for (name, value) in &extra.lines {
            more.push_str(&format!("{name}: {value}\n"));
        }
        more.push_str(&format!("\nEarlier in the log:\n{}", facts(&log)));
        let helper = if extra.helper_log.trim().is_empty() { "нет записей".to_string() } else { tail(&extra.helper_log) };
        more.push_str(&format!("\nHelper log (last {REPORT_LINES} lines):\n{helper}\n"));
    }
    let text = format!(
        "Utter {}\nOS: {} {}\n\nSettings:\n{}\n\nLog (last {} lines):\n{}\n",
        crate::platform::version(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        settings_json,
        REPORT_LINES,
        tail_of_log
    ) + &more;
    redact(&hide_home(&text, &extra.homes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_masks_api_keys() {
        assert_eq!(redact("key=gsk_abcdefghijklmnop ok"), "key=[redacted] ok");
        assert_eq!(redact("Bearer sk-proj-ABCDEFGH12345678"), "Bearer [redacted]");
        assert_eq!(redact("nothing here"), "nothing here");
        assert_eq!(redact("key AIzaSyA1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q ok"), "key [redacted] ok");
    }

    #[test]
    fn report_contains_no_secrets() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("utter.log"), "line 1\nsent gsk_secretsecret123 to groq\n").unwrap();
        let r = report(&crate::settings::Settings::defaults_for(Some("ru")), dir.path(), &DiagnosticsExtra::default());
        assert!(!r.contains("gsk_secretsecret123"));
        assert!(r.contains("[redacted]"));
        assert!(r.contains("record_mode"));
        assert!(r.contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn home_is_hidden_in_every_path_form() {
        let homes = vec![r"C:\Users\Иван Петров".to_string(), r"C:\Users\5D29~1".to_string()];
        for (text, want) in [
            (r"open C:\Users\Иван Петров\.utter\bin", r"open ~\.utter\bin"),
            (r#"{"path":"C:\\Users\\Иван Петров\\.claude"}"#, r#"{"path":"~\\.claude"}"#),
            ("C:/Users/Иван Петров/.codex/hooks.json", "~/.codex/hooks.json"),
            (r"c:\users\ИВАН ПЕТРОВ\x", r"~\x"),
            (r"C:\Users\5D29~1\AppData", r"~\AppData"),
            ("c:/users/5d29~1/.utter/bin/utter-agent.exe codex-hook Stop", "~/.utter/bin/utter-agent.exe codex-hook Stop"),
            (r"\\?\C:\Users\Иван Петров\x", r"\\?\~\x"),
            (r"C:\Users\Иван Петров", "~"),
            (r"'C:\Users\Иван Петров' and C:/Users/5D29~1, again", "'~' and ~, again"),
            // Somebody else's folder, and the folder of all users.
            (r"C:\Users\Иван Петрович\x", r"C:\Users\Иван Петрович\x"),
            (r"C:\Users\5D29~10\x", r"C:\Users\5D29~10\x"),
            (r"C:\Users\Public", r"C:\Users\Public"),
            ("no paths here", "no paths here"),
        ] {
            assert_eq!(hide_home(text, &homes), want, "{text}");
        }
    }

    #[test]
    fn hiding_nothing_changes_nothing() {
        let text = r"C:\Users\me\x and /Users/me/x";
        assert_eq!(hide_home(text, &[]), text);
        // Not a user's folder: "~" would stand for everything on the disk.
        for home in ["", r"C:\", "C:", "/", r"\\"] {
            assert_eq!(hide_home(text, &[home.to_string()]), text, "{home}");
        }
    }

    #[test]
    fn a_longer_home_is_hidden_before_a_shorter_one() {
        let homes = vec![r"D:\Homes\me".to_string(), r"D:\Homes\me\profile".to_string()];
        assert_eq!(hide_home(r"D:\Homes\me\profile\x D:\Homes\me\y", &homes), r"~\x ~\y");
    }

    fn windows_extra() -> DiagnosticsExtra {
        DiagnosticsExtra {
            lines: vec![
                ("System".to_string(), "Windows 11 · 26100 · x64".to_string()),
                ("WebView2".to_string(), "142.0.1".to_string()),
                ("Helper copy".to_string(), r"C:\Users\Иван Петров\.utter\bin\utter-agent.exe: yes".to_string()),
            ],
            helper_log: String::new(),
            homes: vec![r"C:\Users\Иван Петров".to_string()],
        }
    }

    #[test]
    fn report_on_windows_explains_a_failure_and_hides_the_user() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("utter.log"), "opened C:\\Users\\ИВАН петров\\x with gsk_secretsecret123\n").unwrap();
        let helper_log: String = (1..=300).map(|i| format!("{i} claude Stop connect 2\n")).collect();
        let extra = DiagnosticsExtra { helper_log: format!("{helper_log}301 codex Stop C:/Users/Иван Петров sk-abcdefghijk\n"), ..windows_extra() };
        let r = report(&crate::settings::Settings::default(), dir.path(), &extra);
        for part in [
            crate::platform::version().as_str(),
            "System: Windows 11 · 26100 · x64\n",
            "WebView2: 142.0.1\n",
            "Helper copy: ~\\.utter\\bin\\utter-agent.exe: yes\n",
            "opened ~\\x with [redacted]",
            "301 codex Stop ~ [redacted]",
            "\n102 claude Stop connect 2\n",
        ] {
            assert!(r.contains(part), "{part}\n{r}");
        }
        assert!(!r.contains("\n101 claude Stop"), "the last 200 lines only");
        assert!(!r.to_lowercase().contains("иван") && !r.contains("secretsecret") && !r.contains("abcdefghijk"), "{r}");
    }

    #[test]
    fn report_keeps_the_facts_of_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let start = "T INFO utter_lib: Utter 0.3.0 (0000000) starting\n";
        let placed = |x: i32| format!("T INFO overlay: overlay placed monitor=Monitor {{ scale: 1.5 }} placed=Some({x})\n");
        let more = "T WARN service: helper copy not updated: busy\nT INFO glue: agents socket open\n";
        let events = "T INFO glue: agent event source=Claude event=\"Stop\"\n".repeat(300);
        std::fs::write(dir.path().join("utter.log"), format!("{start}{}{}{more}{events}", placed(1), placed(2))).unwrap();
        let settings = crate::settings::Settings::default();
        let r = report(&settings, dir.path(), &windows_extra());
        for part in ["(0000000) starting", "scale: 1.5 } placed=Some(2)", "helper copy not updated: busy", "agents socket open"] {
            assert_eq!(r.matches(part).count(), 1, "{part}\n{r}");
        }
        assert!(!r.contains("placed=Some(1)"), "only the latest of each");
        // What the last lines have is not said twice.
        std::fs::write(dir.path().join("utter.log"), format!("{start}{}{more}", placed(3))).unwrap();
        let r = report(&settings, dir.path(), &windows_extra());
        assert_eq!(r.matches("agents socket open").count(), 1, "{r}");
        // The Mac's report has no such part.
        std::fs::write(dir.path().join("utter.log"), format!("{start}{events}")).unwrap();
        assert!(!report(&settings, dir.path(), &DiagnosticsExtra::default()).contains("starting"));
    }

    #[test]
    fn report_says_when_the_helper_had_no_failures() {
        let dir = tempfile::tempdir().unwrap();
        let r = report(&crate::settings::Settings::default(), dir.path(), &windows_extra());
        assert!(r.ends_with("Helper log (last 200 lines):\nнет записей\n"), "{r}");
    }

    #[test]
    fn report_on_the_mac_is_as_before() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("utter.log"), "line 1\n").unwrap();
        let settings = crate::settings::Settings::default();
        assert_eq!(
            report(&settings, dir.path(), &DiagnosticsExtra::default()),
            format!(
                "Utter {}\nOS: {} {}\n\nSettings:\n{}\n\nLog (last 200 lines):\nline 1\n",
                crate::platform::version(),
                std::env::consts::OS,
                std::env::consts::ARCH,
                serde_json::to_string_pretty(&settings).unwrap()
            )
        );
        assert_eq!(cfg!(windows), !extra(&settings).lines.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn this_computers_facts_are_there() {
        let extra = extra(&crate::settings::Settings::default());
        let of = |name: &str| extra.lines.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()).unwrap_or_default();
        assert!(of("System").starts_with("Windows 1"), "{:?}", extra.lines);
        assert!(of("WebView2").starts_with(|c: char| c.is_ascii_digit()), "{:?}", extra.lines);
        assert!(of("Agents").contains("claude_code"), "{:?}", extra.lines);
        assert!(of("Helper copy").contains("utter-agent.exe"), "{:?}", extra.lines);
        assert!(of("Displays").contains("scale: "), "{:?}", extra.lines);
        // A test has no island; with a window: `the_islands_facts_for_the_diagnostics`.
        assert_eq!(of("Island"), "no window");
        assert!(extra.homes.contains(&crate::agents::wire::home_dir().to_string_lossy().into_owned()));
        assert!(extra.homes.iter().all(|h| !h.starts_with(r"\\")), "{:?}", extra.homes);
    }

    #[test]
    fn report_keeps_last_200_lines() {
        let dir = tempfile::tempdir().unwrap();
        let log: String = (1..=300).map(|i| format!("line {i}\n")).collect();
        std::fs::write(dir.path().join("utter.log"), log).unwrap();
        let r = report(&crate::settings::Settings::default(), dir.path(), &DiagnosticsExtra::default());
        assert!(r.contains("line 300") && r.contains("line 101"));
        assert!(!r.contains("line 100\n"));
    }
}
