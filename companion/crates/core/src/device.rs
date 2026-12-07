//! Talking to the phone over adb: is it there, how much room is left, and
//! copying audio onto it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::model::{DeviceInfo, DeviceStatus};
use crate::proc::{self, Cancelled};

/// Internal storage as apps and the media scanner see it.
pub const STORAGE_ROOT: &str = "/storage/emulated/0";

/// The port the phone is asked to listen on for adb over Wi-Fi.
pub const WIFI_PORT: u16 = 5555;

#[derive(Clone)]
pub struct Adb {
    program: PathBuf,
}

/// One file reported by the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub path: String,
    pub size: u64,
    /// Last-modified time as Unix seconds, when reported.
    pub modified_at: Option<i64>,
}

/// One line of `adb devices -l`.
#[derive(Debug, PartialEq, Eq)]
struct Listed {
    serial: String,
    state: String,
    model: Option<String>,
}

impl Adb {
    pub fn new(program: PathBuf) -> Self {
        Adb { program }
    }

    fn base(&self) -> Command {
        proc::command(&self.program)
    }

    fn for_device(&self, serial: &str) -> Command {
        let mut cmd = self.base();
        cmd.args(["-s", serial]);
        cmd
    }

    /// Run a shell command on the phone and return its output.
    fn shell(&self, serial: &str, script: &str) -> Result<String> {
        let out = proc::capture(self.for_device(serial).args(["shell", script]))?;
        if !out.success {
            let reason = first_line(&out.stderr)
                .or(first_line(&out.stdout))
                .unwrap_or("no reply");
            bail!("the phone did not answer: {reason}");
        }
        Ok(out.stdout)
    }

    /// Current connection state, including free space.
    pub fn status(&self) -> DeviceStatus {
        match self.connection() {
            DeviceStatus::Connected(mut info) => {
                if let Ok((free, total)) = self.space(&info.serial) {
                    info.free_bytes = free;
                    info.total_bytes = total;
                }
                DeviceStatus::Connected(info)
            }
            other => other,
        }
    }

    /// Current connection state without asking the phone for its free space
    /// (one quick command, suitable for frequent polling). Starts the adb
    /// server if needed, which can take a couple of seconds the first time.
    pub fn connection(&self) -> DeviceStatus {
        let Ok(out) = proc::capture(self.base().args(["devices", "-l"])) else {
            return DeviceStatus::NoAdb;
        };
        let listed = parse_devices(&out.stdout);
        if let Some(device) = choose(&listed) {
            return DeviceStatus::Connected(DeviceInfo {
                serial: device.serial.clone(),
                model: device
                    .model
                    .clone()
                    .unwrap_or_else(|| "Android device".to_string()),
                free_bytes: None,
                total_bytes: None,
            });
        }
        if listed.iter().any(|d| d.state == "unauthorized") {
            DeviceStatus::Unauthorized
        } else {
            DeviceStatus::Disconnected
        }
    }

    /// The phone's address on the Wi-Fi network, if it is on one.
    pub fn wifi_address(&self, serial: &str) -> Option<String> {
        let out = self
            .shell(serial, "ip -f inet addr show wlan0 2>/dev/null")
            .ok()?;
        parse_inet(&out)
    }

    /// True if the phone already accepts adb connections over Wi-Fi.
    pub fn listens_on_wifi(&self, serial: &str) -> bool {
        self.shell(serial, "getprop service.adb.tcp.port")
            .is_ok_and(|out| out.trim() == WIFI_PORT.to_string())
    }

    /// Ask the phone to accept adb connections over Wi-Fi as well. The
    /// phone restarts its side of adb, so it drops off for a moment. Lasts
    /// until the phone is restarted.
    pub fn listen_on_wifi(&self, serial: &str) -> Result<()> {
        let out = proc::capture(
            self.for_device(serial)
                .args(["tcpip", &WIFI_PORT.to_string()]),
        )?;
        if !out.success {
            let reason = first_line(&out.stderr)
                .or(first_line(&out.stdout))
                .unwrap_or("no reply");
            bail!("the phone would not listen on Wi-Fi: {reason}");
        }
        Ok(())
    }

    /// Try to reach the phone at `address` (`ip:port`). Can take a while
    /// when nothing answers, so call it off the main path.
    pub fn connect(&self, address: &str) -> bool {
        // A stale entry for a phone that has left the network blocks a
        // fresh connection.
        self.disconnect(address);
        // adb reports a failed connection on stdout with a zero exit code.
        proc::capture(self.base().args(["connect", address]))
            .is_ok_and(|out| out.success && out.stdout.contains("connected to"))
    }

    pub fn disconnect(&self, address: &str) {
        let _ = proc::capture(self.base().args(["disconnect", address]));
    }

    /// Free and total bytes of internal storage.
    pub fn space(&self, serial: &str) -> Result<(Option<u64>, Option<u64>)> {
        let out = self.shell(serial, &format!("df -k {}", sh_quote(STORAGE_ROOT)))?;
        Ok(parse_df(&out))
    }

    /// Size of a file on the phone, or `None` if it is not there.
    pub fn file_size(&self, serial: &str, remote: &str) -> Option<u64> {
        let out = self
            .shell(
                serial,
                &format!("stat -c %s {} 2>/dev/null", sh_quote(remote)),
            )
            .ok()?;
        out.trim().parse().ok()
    }

    /// Read a small UTF-8 text file from the phone, or `None` if missing.
    pub fn read_text(&self, serial: &str, remote: &str) -> Option<String> {
        let script = format!("cat {} 2>/dev/null", sh_quote(remote));
        self.shell(serial, &script)
            .ok()
            .filter(|s| !s.trim().is_empty())
    }

    /// True once the phone has finished starting and its internal storage is
    /// unlocked. Right after a restart, adb answers while the phone is still
    /// locked and `/storage/emulated/0` looks empty; reconciling then would
    /// treat every file on the phone as deleted.
    pub fn storage_ready(&self, serial: &str) -> bool {
        let android = format!("{STORAGE_ROOT}/Android");
        let script = format!(
            "[ \"$(getprop sys.boot_completed 2>/dev/null)\" = 1 ] || exit 4; \
             [ \"$(getprop ro.crypto.type 2>/dev/null)\" != file ] \
             || [ \"$(getprop sys.user.0.ce_available 2>/dev/null)\" = true ] \
             || exit 5; \
             [ -d {root} ] && [ -d {android} ] && echo ready",
            root = sh_quote(STORAGE_ROOT),
            android = sh_quote(&android),
        );
        self.shell(serial, &script)
            .is_ok_and(|out| out.trim() == "ready")
    }

    /// All files under `dir` (recursively) with their sizes and timestamps.
    /// A folder that is not there has no files; storage that is locked or not
    /// mounted yet is an error.
    pub fn list_files(&self, serial: &str, dir: &str) -> Result<Vec<RemoteFile>> {
        // adb reports success for a reply that was cut short (the phone's
        // side restarting, Wi-Fi dropping), and right after a reboot the
        // phone answers before storage is unlocked. Refuse to return a list
        // unless boot has finished, user storage is unlocked, and the listing
        // finishes cleanly.
        let android = format!("{STORAGE_ROOT}/Android");
        let script = format!(
            "[ \"$(getprop sys.boot_completed 2>/dev/null)\" = 1 ] || exit 4; \
             [ \"$(getprop ro.crypto.type 2>/dev/null)\" != file ] \
             || [ \"$(getprop sys.user.0.ce_available 2>/dev/null)\" = true ] \
             || exit 5; \
             [ -d {root} ] && [ -d {android} ] || exit 3; \
             [ ! -d {dir} ] || find {dir} -type f -exec stat -c '%s %Y %n' {{}} + 2>/dev/null; \
             echo {LIST_END}$?",
            root = sh_quote(STORAGE_ROOT),
            android = sh_quote(&android),
            dir = sh_quote(dir),
        );
        parse_listing(&self.shell(serial, &script)?)
    }

    /// Copy a file onto the phone. `progress` receives bytes written so far.
    pub fn push(
        &self,
        serial: &str,
        local: &Path,
        remote: &str,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64),
    ) -> Result<()> {
        let size = std::fs::metadata(local)
            .with_context(|| format!("{} is missing", local.display()))?
            .len();
        if let Some((dir, _)) = remote.rsplit_once('/') {
            self.shell(serial, &format!("mkdir -p {}", sh_quote(dir)))?;
        }

        let mut child = self
            .for_device(serial)
            .arg("push")
            .arg(self.local_argument(local))
            .arg(remote)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("could not start adb")?;

        // adb prints no progress when its output is not a terminal, so watch
        // the file grow on the phone instead.
        let mut ticks = 0u32;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = self.remove(serial, remote);
                return Err(Cancelled.into());
            }
            std::thread::sleep(Duration::from_millis(100));
            ticks += 1;
            if ticks.is_multiple_of(8)
                && let Some(written) = self.file_size(serial, remote)
            {
                progress(written.min(size));
            }
        };
        if !status.success() {
            let output = child.wait_with_output().ok();
            let reason = output
                .as_ref()
                .map(|o| String::from_utf8_lossy(&o.stderr).replace('\r', ""))
                .and_then(|text| first_line(&text).map(str::to_string))
                .unwrap_or_else(|| "the copy was interrupted".to_string());
            let _ = self.remove(serial, remote);
            bail!("Couldn't copy to the phone: {reason}");
        }

        match self.file_size(serial, remote) {
            Some(written) if written == size => {
                progress(size);
                Ok(())
            }
            other => {
                let _ = self.remove(serial, remote);
                bail!(
                    "The copy on the phone is incomplete ({} of {size} bytes).",
                    other.unwrap_or(0)
                );
            }
        }
    }

    /// Copy a file from the phone to this computer.
    pub fn pull(&self, serial: &str, remote: &str, local: &Path) -> Result<()> {
        if let Some(parent) = local.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let out = proc::capture(
            self.for_device(serial)
                .arg("pull")
                .arg(remote)
                .arg(self.local_argument(local)),
        )?;
        if !out.success || !local.is_file() {
            let reason = first_line(&out.stderr)
                .or(first_line(&out.stdout))
                .unwrap_or("the copy was interrupted");
            bail!("Couldn't copy from the phone: {reason}");
        }
        Ok(())
    }

    /// Tell Android's media library about a new or removed file so the
    /// music player picks up the change.
    pub fn scan(&self, serial: &str, remote: &str) -> Result<()> {
        let uri = format!("file://{}", percent_encode_path(remote));
        self.shell(
            serial,
            &format!(
                "am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d {} >/dev/null",
                sh_quote(&uri)
            ),
        )?;
        Ok(())
    }

    pub fn remove(&self, serial: &str, remote: &str) -> Result<()> {
        self.shell(serial, &format!("rm -f {}", sh_quote(remote)))?;
        Ok(())
    }

    /// Move a file within the phone's storage, making the folder it goes to.
    pub fn move_file(&self, serial: &str, from: &str, to: &str) -> Result<()> {
        if let Some((dir, _)) = to.rsplit_once('/') {
            self.shell(serial, &format!("mkdir -p {}", sh_quote(dir)))?;
        }
        self.shell(serial, &format!("mv {} {}", sh_quote(from), sh_quote(to)))?;
        if self.file_size(serial, to).is_none() {
            anyhow::bail!("{to} did not arrive");
        }
        Ok(())
    }

    /// Remove a folder if (and only if) nothing is left in it.
    pub fn remove_dir_if_empty(&self, serial: &str, remote_dir: &str) {
        let _ = self.shell(
            serial,
            &format!("rmdir {} 2>/dev/null", sh_quote(remote_dir)),
        );
    }

    /// The local path in the form this adb understands. A Windows adb.exe
    /// started from WSL (development only) needs a Windows-style path.
    fn local_argument(&self, local: &Path) -> std::ffi::OsString {
        let windows_adb = self
            .program
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        if cfg!(not(windows))
            && windows_adb
            && let Ok(out) = proc::capture(proc::command("wslpath").arg("-w").arg(local))
            && out.success
        {
            return out.stdout.trim().into();
        }
        local.as_os_str().to_owned()
    }
}

fn first_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| !line.is_empty())
}

/// Which attached device to use: a Kompakt before any other phone, and the
/// cable before Wi-Fi (it is faster) when the same phone is reachable both
/// ways.
fn choose(listed: &[Listed]) -> Option<&Listed> {
    listed
        .iter()
        .filter(|d| d.state == "device")
        .min_by_key(|d| {
            let kompakt = d
                .model
                .as_deref()
                .is_some_and(|m| m.to_lowercase().contains("kompakt"));
            let network = d.serial.contains(':') || d.serial.contains("._adb");
            (!kompakt, network)
        })
}

/// The address in `ip -f inet addr show` output.
fn parse_inet(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let address = line
            .trim()
            .strip_prefix("inet ")?
            .split_whitespace()
            .next()?;
        let ip = address.split('/').next()?;
        ip.parse::<std::net::Ipv4Addr>()
            .ok()
            .map(|ip| ip.to_string())
    })
}

fn parse_devices(output: &str) -> Vec<Listed> {
    output
        .lines()
        .skip_while(|line| !line.starts_with("List of devices"))
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let serial = fields.next()?.to_string();
            let state = fields.next()?.to_string();
            let model = fields
                .find_map(|field| field.strip_prefix("model:"))
                .map(|model| model.replace('_', " "));
            Some(Listed {
                serial,
                state,
                model,
            })
        })
        .collect()
}

/// (free, total) in bytes from `df -k` output.
fn parse_df(output: &str) -> (Option<u64>, Option<u64>) {
    let Some(line) = output.lines().rev().find(|l| l.contains('/')) else {
        return (None, None);
    };
    // Filesystem 1K-blocks Used Available Use% Mounted on
    let fields: Vec<&str> = line.split_whitespace().collect();
    let kib =
        |index: usize| -> Option<u64> { fields.get(index)?.parse::<u64>().ok().map(|k| k * 1024) };
    (kib(3), kib(1))
}

/// Ends a file listing, followed by the exit status of the search.
const LIST_END: &str = "ferry-end:";

/// Read a file listing, refusing one that does not say it finished well:
/// an incomplete list would make files look deleted.
fn parse_listing(out: &str) -> Result<Vec<RemoteFile>> {
    let mut lines: Vec<&str> = out.lines().filter(|line| !line.trim().is_empty()).collect();
    match lines
        .pop()
        .and_then(|last| last.trim().strip_prefix(LIST_END))
    {
        Some("0") => {}
        Some(status) => bail!("the phone could not list its files (find: {status})"),
        None => bail!("the phone's list of files was cut short"),
    }
    Ok(lines
        .into_iter()
        .filter_map(|line| {
            let (size, rest) = line.split_once(' ')?;
            let size = size.parse().ok()?;
            let (mtime, path) = rest.split_once(' ')?;
            let modified_at = mtime.parse::<i64>().ok().filter(|t| *t > 0);
            Some(RemoteFile {
                path: path.to_string(),
                size,
                modified_at,
            })
        })
        .collect())
}

/// Quote a string for the phone's shell.
pub fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn percent_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Where an episode goes on the phone.
pub fn remote_path(device_dir: &str, show_folder: Option<&str>, file_name: &str) -> String {
    let dir = device_dir.trim_matches('/');
    match show_folder {
        Some(folder) => format!("{STORAGE_ROOT}/{dir}/{folder}/{file_name}"),
        None => format!("{STORAGE_ROOT}/{dir}/{file_name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_must_say_it_is_complete() {
        let whole = "12 1794805037 /storage/emulated/0/Music/A/one.mp3\r\n7 0 /storage/emulated/0/Music/two words.mp3\r\nferry-end:0\r\n";
        assert_eq!(
            parse_listing(whole).unwrap(),
            [
                RemoteFile {
                    path: "/storage/emulated/0/Music/A/one.mp3".to_string(),
                    size: 12,
                    modified_at: Some(1_794_805_037),
                },
                RemoteFile {
                    path: "/storage/emulated/0/Music/two words.mp3".to_string(),
                    size: 7,
                    modified_at: None,
                },
            ]
        );
        assert!(parse_listing("ferry-end:0\n").unwrap().is_empty());
        // Cut short, or nothing at all: not the same as "no files".
        assert!(parse_listing("").is_err());
        assert!(parse_listing("12 1794805037 /storage/emulated/0/Music/A/one.mp3\n").is_err());
        assert!(parse_listing("ferry-end:1\n").is_err());
    }

    #[test]
    fn reads_the_device_list() {
        let output = "* daemon not running; starting now at tcp:5037\n\
                      * daemon started successfully\n\
                      List of devices attached\n\
                      MK2025        device product:Kompakt model:Kompakt device:Kompakt transport_id:1\n\
                      emulator-5554 unauthorized transport_id:2\n\
                      R58M          device usb:1-1 product:x model:Galaxy_S21 device:y\n\n";
        let devices = parse_devices(output);
        assert_eq!(devices.len(), 3);
        assert_eq!(devices[0].serial, "MK2025");
        assert_eq!(devices[0].state, "device");
        assert_eq!(devices[0].model.as_deref(), Some("Kompakt"));
        assert_eq!(devices[1].state, "unauthorized");
        assert_eq!(devices[1].model, None);
        assert_eq!(devices[2].model.as_deref(), Some("Galaxy S21"));
        assert!(parse_devices("List of devices attached\n\n").is_empty());
        assert!(parse_devices("").is_empty());
    }

    #[test]
    fn prefers_the_kompakt_and_the_cable() {
        let listed = parse_devices(
            "List of devices attached\n\
             R58M              device usb:1-1 model:Galaxy_S21\n\
             192.168.1.20:5555 device product:Kompakt model:Kompakt\n\
             MK2025            device product:Kompakt model:Kompakt\n\
             10.0.0.9:5555     offline\n",
        );
        assert_eq!(choose(&listed).unwrap().serial, "MK2025");
        assert_eq!(choose(&listed[..2]).unwrap().serial, "192.168.1.20:5555");
        assert_eq!(choose(&listed[..1]).unwrap().serial, "R58M");
        assert!(choose(&listed[3..]).is_none());
    }

    #[test]
    fn reads_the_wifi_address() {
        let output = "24: wlan0: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 state UP\n    \
                      inet 192.168.1.20/24 brd 192.168.1.255 scope global wlan0\n       \
                      valid_lft forever preferred_lft forever\n";
        assert_eq!(parse_inet(output).as_deref(), Some("192.168.1.20"));
        assert_eq!(parse_inet(""), None);
        assert_eq!(parse_inet("Device \"wlan0\" does not exist.\n"), None);
    }

    #[test]
    fn reads_free_space() {
        let output = "Filesystem     1K-blocks    Used Available Use% Mounted on\n\
                      /dev/fuse       23068672 2306867  20761805  11% /storage/emulated\n";
        assert_eq!(
            parse_df(output),
            (Some(20_761_805 * 1024), Some(23_068_672 * 1024))
        );
        assert_eq!(parse_df(""), (None, None));
    }

    #[test]
    fn quoting_and_encoding() {
        assert_eq!(sh_quote("it's a file"), r"'it'\''s a file'");
        assert_eq!(
            percent_encode_path("/storage/emulated/0/Music/A & B/2026-11-14 É.mp3"),
            "/storage/emulated/0/Music/A%20%26%20B/2026-11-14%20%C3%89.mp3"
        );
    }

    #[test]
    fn remote_paths() {
        assert_eq!(
            remote_path("Music", Some("All-In"), "a.mp3"),
            "/storage/emulated/0/Music/All-In/a.mp3"
        );
        assert_eq!(
            remote_path("/Music/", None, "a.mp3"),
            "/storage/emulated/0/Music/a.mp3"
        );
    }
}
