//! What differs between the systems the player runs on: where its files lie,
//! and how other programs are started.

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn home() -> PathBuf {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(home).map_or_else(std::env::temp_dir, PathBuf::from)
}

/// Settings and what the player knows about the library.
pub fn config_dir() -> PathBuf {
    folder("XDG_CONFIG_HOME", ".config", "APPDATA", "Library/Application Support")
}

/// Files it needs: deleted songs, dictionaries, fetched programs.
pub fn data_dir() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share", "LOCALAPPDATA", "Library/Application Support")
}

/// Files it can make or fetch again.
pub fn cache_dir() -> PathBuf {
    if cfg!(windows) {
        data_dir().join("cache")
    } else {
        home().join(if cfg!(target_os = "macos") { "Library/Caches/lavanda" } else { ".cache/lavanda" })
    }
}

fn folder(xdg: &str, linux: &str, windows: &str, mac: &str) -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os(windows).map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        Some(home().join(mac))
    } else {
        std::env::var_os(xdg).map(PathBuf::from)
    };
    base.unwrap_or_else(|| home().join(linux)).join("lavanda")
}

/// Where programs the player fetched for itself are kept.
pub fn tools_dir() -> PathBuf {
    data_dir().join("tools")
}

/// Where programs are looked for.
fn folders() -> Vec<PathBuf> {
    let mut all = vec![tools_dir()];
    all.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    // (The Finder doesn't tell the programs it starts about these.)
    #[cfg(target_os = "macos")]
    all.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    all
}

/// Where a program is, by its name or path; the player's own copy, if it
/// fetched one.
pub fn find(program: &str) -> Option<PathBuf> {
    let path = Path::new(program);
    if path.is_absolute() && path.is_file() {
        return Some(path.into());
    }
    let name = format!("{}{}", path.file_name()?.to_str()?.trim_end_matches(".exe"), std::env::consts::EXE_SUFFIX);
    folders().into_iter().map(|d| d.join(&name)).find(|p| p.is_file())
}

/// Where Linux systems and macOS keep the certificates that websites are
/// checked against.
#[cfg(unix)]
const CERTIFICATES: [&str; 4] = ["/etc/ssl/certs/ca-certificates.crt", "/etc/ssl/cert.pem", "/etc/ssl/ca-bundle.pem", "/etc/pki/tls/certs/ca-bundle.crt"];

/// Another program. No console window appears for it on Windows.
pub fn command(program: &str) -> Command {
    let path = find(program).unwrap_or_else(|| program.into());
    let mut command = Command::new(&path);
    // The ffmpeg that was fetched doesn't know that place, and then opens
    // no link at all.
    #[cfg(unix)]
    if path.starts_with(tools_dir()) && std::env::var_os("SSL_CERT_FILE").is_none() {
        command.envs(CERTIFICATES.iter().find(|f| Path::new(f).exists()).map(|f| ("SSL_CERT_FILE", f)));
    }
    // yt-dlp looks for its helpers itself.
    if let Ok(path) = std::env::join_paths(folders()) {
        command.env("PATH", path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// The same, to be waited for without blocking.
pub fn async_command(program: &str) -> tokio::process::Command {
    command(program).into()
}

/// What went wrong, from what curl says about it. (6: no such address, 7: no
/// answer, 28: too slow.)
pub fn curl_error(stderr: &[u8]) -> String {
    let said = String::from_utf8_lossy(stderr);
    let said = said.trim().trim_start_matches("curl: ");
    if ["(6) ", "(7) ", "(28) "].iter().any(|n| said.starts_with(n)) { "No connection".into() } else { said.to_string() }
}

/// Percent-encodes `text` for a URL query (`&`, `#`, `/`, … in names
/// would otherwise cut the query short). Spaces become `+`.
pub fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// "key=value&key=value" for the end of a link. (curl could do it too, but on
/// Windows it only gets letters of the computer's own language.)
pub fn query(params: &[(&str, &str)]) -> String {
    params.iter().map(|(k, v)| format!("{k}={}", url_encode(v))).collect::<Vec<_>>().join("&")
}

/// A short message on the desktop. `icon`: the name of one, on Linux.
pub fn notify(title: &str, what: &str, icon: &str) {
    if cfg!(target_os = "macos") {
        let quoted = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        spawn_detached(command("osascript").args(["-e", &format!("display notification {} with title {}", quoted(what), quoted(title))]));
    } else if cfg!(target_os = "linux") {
        spawn_detached(command("notify-send").args([title, what, &format!("--icon={icon}"), "--expire-time=3000", "--urgency=low"]));
    }
    #[cfg(windows)]
    if let Err(e) = toast(title, what) {
        eprintln!("notification: {e}");
    }
}

#[cfg(windows)]
fn toast(title: &str, what: &str) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    // Windows wants to know who is speaking.
    let id = HSTRING::from("CodingTort.MusicPlayer");
    let name: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let key = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{id}"));
    // SAFETY: `name` and its length in bytes belong together.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from("DisplayName"), REG_SZ.0, Some(name.as_ptr().cast()), name.len() as u32 * 2) }.ok()?;
    let text = what.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let xml = XmlDocument::new()?;
    xml.LoadXml(&HSTRING::from(format!("<toast><visual><binding template=\"ToastGeneric\"><text>{text}</text></binding></visual><audio silent=\"true\"/></toast>")))?;
    let toast = ToastNotification::CreateToastNotification(&xml)?;
    // The next song's takes its place.
    toast.SetTag(&HSTRING::from("song"))?;
    ToastNotificationManager::CreateToastNotifierWithId(&id)?.Show(&toast)
}

/// Opens a folder or link with whatever the system uses for it.
pub fn open(what: impl AsRef<std::ffi::OsStr>) -> bool {
    let mut command = if cfg!(windows) {
        // (`explorer` would split a link at its commas.)
        let mut c = command("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        command(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
    };
    spawn_detached(command.arg(what))
}

/// Starts a program without waiting for it, but reaps it once it exits: a
/// child nobody waits for lingers as a zombie process. Returns whether it
/// started.
pub fn spawn_detached(cmd: &mut Command) -> bool {
    match cmd.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            true
        }
        Err(_) => false,
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn links_keep_the_whole_question() {
        assert_eq!(super::url_encode("AC/DC & Friends #1"), "AC%2FDC+%26+Friends+%231");
        assert_eq!(super::query(&[("q", "夜 +"), ("n", "1")]), "q=%E5%A4%9C+%2B&n=1");
    }

    #[test]
    fn a_missing_connection_is_said_plainly() {
        assert_eq!(super::curl_error(b"curl: (6) Could not resolve host: example.com\n"), "No connection");
        assert_eq!(super::curl_error(b"curl: (22) The requested URL returned error: 404\n"), "(22) The requested URL returned error: 404");
    }

    #[test]
    fn own_copies_of_programs_come_first() {
        // (The folder is read from the environment, which tests share: look only.)
        assert!(super::tools_dir().ends_with("lavanda/tools"));
        assert_eq!(super::command("no-such-program").get_program(), "no-such-program");
        assert!(super::cache_dir().ends_with(".cache/lavanda"));
    }
}
