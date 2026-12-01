//! What differs between the Mac and the Windows Utter as a whole (spec 2026-12-01 §3, §6).

/// Dictation, keys, history and updates: the Mac only for now. Everything that starts them, and
/// the pages (through `AppInfo`), ask this one flag.
pub const DICTATION: bool = cfg!(target_os = "macos");

fn version_text(version: &str, build: Option<&str>) -> String {
    match build {
        Some(b) => format!("{version} ({b})"),
        None => version.to_string(),
    }
}

/// The version; a test build from GitHub also carries its commit (`UTTER_BUILD`).
pub fn version() -> String {
    version_text(env!("CARGO_PKG_VERSION"), option_env!("UTTER_BUILD").filter(|b| !b.is_empty()))
}

/// Windows 11 still says it is version 10.0: only its build number tells it apart.
pub fn windows_name(build: u32) -> &'static str {
    if build >= 22000 {
        "Windows 11"
    } else {
        "Windows 10"
    }
}

/// «Windows 11 · 26100 · x64».
#[cfg(any(windows, test))]
fn windows_text(build: Option<u32>, arch: &str) -> String {
    let arch = match arch {
        "x86_64" => "x64",
        "aarch64" => "ARM64",
        other => other,
    };
    match build {
        Some(build) => format!("{} · {build} · {arch}", windows_name(build)),
        None => format!("Windows · {arch}"),
    }
}

/// The system's name and version, as «О приложении» shows them.
#[cfg(target_os = "macos")]
pub fn os_text() -> String {
    let v = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    let patch = if v.patchVersion > 0 { format!(".{}", v.patchVersion) } else { String::new() };
    let arch = crate::app::commands::arch_label(std::env::consts::ARCH);
    format!("macOS {}.{}{patch} · {arch}", v.majorVersion, v.minorVersion)
}

#[cfg(windows)]
pub fn os_text() -> String {
    windows_text(crate::app::win::build_number(), std::env::consts::ARCH)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn os_text() -> String {
    format!("{} · {}", std::env::consts::OS, crate::app::commands::arch_label(std::env::consts::ARCH))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictation_is_on_the_mac_only() {
        assert_eq!(DICTATION, cfg!(target_os = "macos"));
    }

    #[test]
    fn windows_is_named_by_its_build() {
        // Windows 11 still calls itself 10.0: only the build tells.
        assert_eq!(windows_name(19045), "Windows 10");
        assert_eq!(windows_name(21999), "Windows 10");
        assert_eq!(windows_name(22000), "Windows 11");
        assert_eq!(windows_name(26100), "Windows 11");
        assert_eq!(windows_text(Some(26100), "x86_64"), "Windows 11 · 26100 · x64");
        assert_eq!(windows_text(Some(19045), "aarch64"), "Windows 10 · 19045 · ARM64");
        assert_eq!(windows_text(None, "x86_64"), "Windows · x64");
    }

    #[test]
    fn the_system_has_a_name() {
        let os = os_text();
        assert!(os.starts_with(if cfg!(windows) { "Windows 1" } else if cfg!(target_os = "macos") { "macOS " } else { "" }), "{os}");
    }

    #[test]
    fn a_test_build_says_which_one_it_is() {
        assert_eq!(version_text("0.3.0", None), "0.3.0");
        assert_eq!(version_text("0.3.0", Some("abc1234")), "0.3.0 (abc1234)");
    }
}
