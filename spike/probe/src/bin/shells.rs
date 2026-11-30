//! Throwaway: runs hook commands exactly as Codex does (openai/codex 8fe26467, command_runner.rs).
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use std::io::Write;
    use std::os::windows::{ffi::OsStrExt, process::CommandExt};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::Instant;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetShortPathNameW(long: *const u16, short: *mut u16, len: u32) -> u32;
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const INPUT: &str = "{\"prompt\":\"Привет, проверка\"}";
    const PS_TAIL: &str = "\nif ($?) { exit 0 }\nif ($LASTEXITCODE) { exit $LASTEXITCODE }\nexit 1";

    fn short(p: &Path) -> Option<String> {
        let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        let mut buf = vec![0u16; 1024];
        // SAFETY: both buffers are valid and NUL-terminated / sized as passed.
        let n = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
        (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
    }
    fn esc(s: &str) -> String {
        let mut o = String::new();
        for c in s.chars() {
            match c {
                '"' => o.push_str("\\\""),
                '\\' => o.push_str("\\\\"),
                c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
                c => o.push(c),
            }
        }
        o
    }

    let shells: [(&str, &str); 5] = [
        ("cmd /C", "cmd.exe"),
        ("cmd /c", "cmd.exe"),
        ("powershell 5.1", "powershell.exe"),
        ("pwsh 7", "pwsh.exe"),
        ("git bash", r"C:\Program Files\Git\bin\bash.exe"),
    ];
    let echo = std::env::current_exe().unwrap().with_file_name("echo-hook.exe");
    let want = format!(
        "{{\"stdin\":\"{}\",\"args\":\"codex-hook|Stop\"}}",
        INPUT.bytes().map(|b| format!("{b:02x}")).collect::<String>()
    );
    let mut rows = Vec::new();
    for root in [r"C:\spike\me", r"C:\spike\Ivan Petrov", r"C:\spike\Иван", r"C:\spike\Иван Петров"] {
        let dir = PathBuf::from(root).join(r".utter\bin");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("utter-agent.exe");
        std::fs::copy(&echo, &exe).unwrap();
        let long = exe.to_string_lossy().into_owned();
        let s = short(&exe);
        let mut forms = vec![("1 full /", long.replace('\\', "/"))];
        if let Some(s) = &s {
            forms.push(("2 short /", s.replace('\\', "/")));
            forms.push(("info short \\", s.clone()));
        }
        // Only the user's folder is shortened: the helper's own name stays in the text (Utter finds its
        // hooks by it) and cannot become ~2 when the file is replaced.
        if let Some(home) = short(Path::new(root)) {
            forms.push(("3 short home /", format!("{}/.utter/bin/utter-agent.exe", home.replace('\\', "/"))));
        }
        {
        }
        forms.push(("info full \\", long.clone()));
        forms.push(("info quoted \\ (control)", format!("\"{long}\"")));
        forms.push(("info quoted /", format!("\"{}\"", long.replace('\\', "/"))));
        for (form, base) in &forms {
            let line = format!("{base} codex-hook Stop");
            for (name, program) in shells {
                let mut c = Command::new(program);
                match name {
                    "cmd /C" => { c.arg("/C").raw_arg(format!("\"{line}\"")); }
                    "cmd /c" => { c.arg("/c").raw_arg(format!("\"{line}\"")); }
                    "git bash" => { c.args(["-c", &line]); }
                    _ => { c.args(["-NoProfile", "-Command", &format!("{line}{PS_TAIL}")]); }
                }
                c.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
                let at = Instant::now();
                let (ok, code, out, err) = match c.spawn() {
                    Err(e) => (false, -1, String::new(), format!("spawn: {e}")),
                    Ok(mut child) => {
                        let mut stdin = child.stdin.take().unwrap();
                        let _ = stdin.write_all(INPUT.as_bytes());
                        drop(stdin);
                        let o = child.wait_with_output().unwrap();
                        let out = String::from_utf8_lossy(&o.stdout).into_owned();
                        let code = o.status.code().unwrap_or(-1);
                        let ok = code == 0 && out.trim_end_matches(['\r', '\n']) == want && o.stderr.is_empty() && at.elapsed().as_millis() >= 500;
                        (ok, code, out, String::from_utf8_lossy(&o.stderr).into_owned())
                    }
                };
                let ms = at.elapsed().as_millis();
                println!("{} | {root} | {form} | {name} | code {code} | {ms} ms", if ok { "PASS" } else { "FAIL" });
                rows.push(format!(
                    "{{\"pass\":{ok},\"root\":\"{}\",\"form\":\"{}\",\"shell\":\"{name}\",\"command\":\"{}\",\"code\":{code},\"ms\":{ms},\"stdout\":\"{}\",\"stderr\":\"{}\"}}",
                    esc(root), esc(form), esc(&line), esc(&out.chars().take(300).collect::<String>()), esc(&err.chars().take(300).collect::<String>())
                ));
            }
        }
    }
    let out = std::env::args().nth(1).expect("output file");
    std::fs::write(out, format!("[\n{}\n]\n", rows.join(",\n"))).unwrap();
}
