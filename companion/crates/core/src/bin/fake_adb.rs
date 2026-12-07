//! A pretend phone, for testing without a real one. It answers the handful
//! of `adb` commands Ferry uses, against a folder on this computer.
//!
//! Point Ferry at it with two environment variables:
//!
//!   FERRY_ADB        path to this program
//!   FAKE_PHONE_DIR   the folder that stands in for the phone
//!
//! The phone counts as plugged in while `$FAKE_PHONE_DIR/.connected` exists,
//! so creating and deleting that file plugs it in and out.
//!
//! Wi-Fi works the same way, with three more marker files:
//!
//!   .wifi     the phone is on the Wi-Fi network (you create and delete it)
//!   .tcpip    the phone listens for adb on Wi-Fi (`adb tcpip` creates it;
//!             delete it to pretend the phone was restarted)
//!   .linked   adb holds a connection to the phone's address (`adb connect`
//!             and `adb disconnect`)
//!
//! While `.cutoff` exists, shell commands print nothing and still report
//! success, as adb does when the connection drops in the middle of one.
//!
//! While `.locked` exists, the phone behaves as if it has just rebooted and
//! has not been unlocked yet: storage is not ready and file listings fail.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::UNIX_EPOCH;

const STORAGE: &str = "/storage/emulated/0";
const SERIAL: &str = "FAKE123";
const WIFI_IP: &str = "192.168.0.50";
const WIFI_SERIAL: &str = "192.168.0.50:5555";

fn main() -> ExitCode {
    let Some(root) = std::env::var_os("FAKE_PHONE_DIR").map(PathBuf::from) else {
        eprintln!("fake-adb: set FAKE_PHONE_DIR");
        return ExitCode::from(2);
    };
    let storage = root.join("storage").join("emulated").join("0");
    let _ = std::fs::create_dir_all(storage.join("Music"));
    let _ = std::fs::create_dir_all(storage.join("Android"));
    let has = |marker: &str| root.join(marker).exists();
    let on_cable = has(".connected");
    let reachable = has(".wifi") && has(".tcpip");
    let on_wifi = has(".linked") && reachable;

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("devices") => {
            println!("List of devices attached");
            let about = "product:Kompakt model:Kompakt device:Kompakt";
            if on_wifi {
                println!("{WIFI_SERIAL}      device {about} transport_id:2");
            } else if has(".linked") {
                println!("{WIFI_SERIAL}      offline transport_id:2");
            }
            if on_cable {
                println!("{SERIAL}                device {about} transport_id:1");
            }
            println!();
            return ExitCode::SUCCESS;
        }
        Some("connect") => {
            let ok = reachable && args.get(1).map(String::as_str) == Some(WIFI_SERIAL);
            if ok {
                let _ = std::fs::write(root.join(".linked"), "");
                println!("connected to {WIFI_SERIAL}");
            } else {
                // Like the real thing: a failure, reported as a success.
                println!("failed to connect to '{}'", args.get(1).map_or("", |a| a));
            }
            return ExitCode::SUCCESS;
        }
        Some("disconnect") => {
            let _ = std::fs::remove_file(root.join(".linked"));
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let serial = if args.first().map(String::as_str) == Some("-s") && args.len() >= 2 {
        let serial = args[1].clone();
        args.drain(..2);
        Some(serial)
    } else {
        None
    };
    let answers = match serial.as_deref() {
        Some(WIFI_SERIAL) => on_wifi,
        Some(_) => on_cable,
        None => on_cable || on_wifi,
    };
    if !answers {
        eprintln!(
            "adb: device '{}' not found",
            serial.as_deref().unwrap_or(SERIAL)
        );
        return ExitCode::FAILURE;
    }

    let local = |remote: &str| -> PathBuf {
        match remote.strip_prefix(STORAGE) {
            Some(rest) => rest
                .split('/')
                .filter(|part| !part.is_empty())
                .fold(storage.clone(), |path, part| path.join(part)),
            None => PathBuf::from(remote),
        }
    };
    let done = |ok: bool| {
        if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    };

    match args.first().map(String::as_str) {
        Some("push") if args.len() >= 3 => {
            let dest = local(&args[2]);
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            done(std::fs::copy(&args[1], dest).is_ok())
        }
        Some("pull") if args.len() >= 3 => done(std::fs::copy(local(&args[1]), &args[2]).is_ok()),
        Some("shell") if args[1..].first().is_some_and(|s| s.starts_with("getprop")) => {
            println!("{}", if has(".tcpip") { "5555" } else { "" });
            ExitCode::SUCCESS
        }
        Some("shell") if args[1..].first().is_some_and(|s| s.starts_with("ip ")) => {
            if has(".wifi") {
                println!("24: wlan0: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 state UP");
                println!("    inet {WIFI_IP}/24 brd 192.168.0.255 scope global wlan0");
            }
            ExitCode::SUCCESS
        }
        Some("tcpip") => {
            let _ = std::fs::write(root.join(".tcpip"), "");
            println!("restarting in TCP mode port: 5555");
            ExitCode::SUCCESS
        }
        // A reply that is cut short, which adb reports as a success.
        Some("shell") if has(".cutoff") => ExitCode::SUCCESS,
        Some("shell") if args.len() >= 2 => done(shell(&args[1], &storage, has(".locked"), &local)),
        _ => {
            eprintln!("fake-adb: unsupported: {args:?}");
            ExitCode::from(2)
        }
    }
}

/// Split a command line the way the phone's shell would, as far as Ferry's
/// commands need: words, and single-quoted strings with `'\''` for a quote.
fn words(script: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut chars = script.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                for quoted in chars.by_ref() {
                    if quoted == '\'' {
                        break;
                    }
                    current.push(quoted);
                }
            }
            '\\' => {
                in_word = true;
                current.extend(chars.next());
            }
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                current.push(c);
            }
        }
    }
    if in_word {
        words.push(current);
    }
    words
}

fn remote_name(path: &Path, storage: &Path) -> String {
    let relative = path.strip_prefix(storage).unwrap_or(path);
    let mut name = STORAGE.to_string();
    for part in relative.components() {
        name.push('/');
        name.push_str(&part.as_os_str().to_string_lossy());
    }
    name
}

fn files_under(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_under(&path, found);
        } else {
            found.push(path);
        }
    }
}

fn file_mtime(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Carry out one of the shell commands Ferry sends. Returns success.
fn shell(script: &str, storage: &Path, locked: bool, local: &dyn Fn(&str) -> PathBuf) -> bool {
    let words = words(script);
    // Redirections are the shell's business, not the command's.
    let args: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|word| !word.contains('>'))
        .collect();
    let path_arg = || {
        args.iter()
            .skip(1)
            .find(|arg| arg.starts_with('/'))
            .copied()
    };
    match args.first().copied() {
        // Android's media scanner has nothing to do here.
        Some("am") => true,
        Some("mkdir") => path_arg().is_some_and(|dir| std::fs::create_dir_all(local(dir)).is_ok()),
        Some("rm") => {
            if let Some(file) = path_arg() {
                let _ = std::fs::remove_file(local(file));
            }
            true
        }
        Some("mv") => {
            let paths: Vec<&str> = args
                .iter()
                .skip(1)
                .filter(|arg| arg.starts_with('/'))
                .copied()
                .collect();
            match paths.as_slice() {
                [from, to] => std::fs::rename(local(from), local(to)).is_ok(),
                _ => false,
            }
        }
        // Like the real thing, this only removes an empty folder.
        Some("rmdir") => path_arg().is_some_and(|dir| std::fs::remove_dir(local(dir)).is_ok()),
        Some("cat") => match path_arg().map(|file| std::fs::read_to_string(local(file))) {
            Some(Ok(text)) => {
                print!("{text}");
                true
            }
            _ => false,
        },
        Some("stat") => match path_arg().map(|file| std::fs::metadata(local(file))) {
            Some(Ok(meta)) if meta.is_file() => {
                println!("{}", meta.len());
                true
            }
            _ => false,
        },
        // Storage readiness check and file listing both start with `[`.
        Some("[") if script.contains("echo ready") => {
            if locked || !storage.is_dir() || !storage.join("Android").is_dir() {
                return false;
            }
            println!("ready");
            true
        }
        Some("[") => {
            if locked || !storage.is_dir() || !storage.join("Android").is_dir() {
                return false;
            }
            let Some(dir) = args
                .windows(2)
                .find(|pair| pair[0] == "find")
                .map(|pair| pair[1])
            else {
                return false;
            };
            let mut found = Vec::new();
            files_under(&local(dir), &mut found);
            found.sort();
            for file in found {
                let (size, mtime) = std::fs::metadata(&file)
                    .map(|m| (m.len(), file_mtime(&m)))
                    .unwrap_or((0, 0));
                println!("{size} {mtime} {}", remote_name(&file, storage));
            }
            println!("ferry-end:0");
            true
        }
        Some("find") => {
            let mut found = Vec::new();
            if let Some(dir) = path_arg() {
                files_under(&local(dir), &mut found);
            }
            found.sort();
            for file in found {
                let (size, mtime) = std::fs::metadata(&file)
                    .map(|m| (m.len(), file_mtime(&m)))
                    .unwrap_or((0, 0));
                println!("{size} {mtime} {}", remote_name(&file, storage));
            }
            true
        }
        // A roomy phone: 20 GB free of 22 GB, as `df -k` would print it.
        Some("df") => {
            println!("Filesystem     1K-blocks    Used Available Use% Mounted on");
            println!("/dev/fuse       23068672 2097152  20971520  10% /storage/emulated");
            true
        }
        _ => {
            eprintln!("fake-adb: unsupported shell command: {script}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_like_a_shell() {
        assert_eq!(
            words(r"rm -f '/storage/emulated/0/Music/A Show/it'\''s here.mp3'"),
            ["rm", "-f", "/storage/emulated/0/Music/A Show/it's here.mp3"]
        );
        assert_eq!(
            words("find '/a b' -type f -exec stat -c '%s %n' {} + 2>/dev/null"),
            [
                "find",
                "/a b",
                "-type",
                "f",
                "-exec",
                "stat",
                "-c",
                "%s %n",
                "{}",
                "+",
                "2>/dev/null"
            ]
        );
        assert!(words("   ").is_empty());
    }
}
