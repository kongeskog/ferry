//! Finding, installing and updating the helper programs Ferry drives:
//! yt-dlp, ffmpeg, a JavaScript runtime for yt-dlp, and adb.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, bail};

use crate::download;
use crate::http::Http;
use crate::model::ToolsStatus;
use crate::proc::{self, find_on_path};
use crate::ytdlp::JsRuntime;

#[cfg(windows)]
mod platform {
    pub const EXE: &str = ".exe";
    pub const YTDLP_URL: &str =
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
    pub const FFMPEG_ZIP_URL: Option<&str> = Some(
        "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-win64-gpl.zip",
    );
    pub const DENO_ZIP_URL: Option<&str> = Some(
        "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip",
    );
    pub const ADB_ZIP_URL: &str =
        "https://dl.google.com/android/repository/platform-tools-latest-windows.zip";
    pub const ADB_FILES: [&str; 3] = ["adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll"];
}

#[cfg(target_os = "linux")]
mod platform {
    pub const EXE: &str = "";
    pub const YTDLP_URL: &str =
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux";
    /// Use the distribution's ffmpeg package.
    pub const FFMPEG_ZIP_URL: Option<&str> = None;
    pub const DENO_ZIP_URL: Option<&str> = Some(
        "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip",
    );
    pub const ADB_ZIP_URL: &str =
        "https://dl.google.com/android/repository/platform-tools-latest-linux.zip";
    pub const ADB_FILES: [&str; 1] = ["adb"];
}

#[cfg(target_os = "macos")]
mod platform {
    pub const EXE: &str = "";
    pub const YTDLP_URL: &str =
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos";
    pub const FFMPEG_ZIP_URL: Option<&str> = None;
    #[cfg(target_arch = "aarch64")]
    pub const DENO_ZIP_URL: Option<&str> = Some(
        "https://github.com/denoland/deno/releases/latest/download/deno-aarch64-apple-darwin.zip",
    );
    #[cfg(not(target_arch = "aarch64"))]
    pub const DENO_ZIP_URL: Option<&str> = Some(
        "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-apple-darwin.zip",
    );
    pub const ADB_ZIP_URL: &str =
        "https://dl.google.com/android/repository/platform-tools-latest-darwin.zip";
    pub const ADB_FILES: [&str; 1] = ["adb"];
}

use platform::*;

/// Progress of an install step: label, bytes so far, total bytes if known.
pub type Report<'a> = &'a mut dyn FnMut(&str, u64, Option<u64>);

pub struct Tools {
    dir: PathBuf,
}

impl Tools {
    pub fn new(dir: PathBuf) -> Self {
        Tools { dir }
    }

    fn local(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}{EXE}"))
    }

    /// Our own copy if we have one, otherwise whatever is on `PATH`,
    /// then the usual package-manager locations (Homebrew, MacPorts, …).
    fn find(&self, name: &str) -> Option<PathBuf> {
        let local = self.local(name);
        if local.is_file() {
            return Some(local);
        }
        find_on_path(name).or_else(|| find_in_known_dirs(name))
    }

    pub fn ytdlp(&self) -> Option<PathBuf> {
        self.find("yt-dlp")
    }

    pub fn ffmpeg(&self) -> Option<PathBuf> {
        self.find("ffmpeg")
    }

    pub fn js_runtime(&self) -> Option<JsRuntime> {
        if let Some(deno) = self.find("deno") {
            return Some(JsRuntime::Deno(deno));
        }
        // yt-dlp needs Node 22 or newer.
        let node = find_on_path("node").or_else(|| find_in_known_dirs("node"))?;
        let version = proc::capture(proc::command(&node).arg("--version"))
            .ok()?
            .stdout;
        let major: u32 = version
            .trim()
            .trim_start_matches('v')
            .split('.')
            .next()?
            .parse()
            .ok()?;
        (major >= 22).then_some(JsRuntime::Node(node))
    }

    pub fn adb(&self) -> Option<PathBuf> {
        // An explicit choice wins. The tests use this to stand in a pretend
        // phone; it also helps if adb lives somewhere unusual.
        if let Some(chosen) = std::env::var_os("FERRY_ADB").map(PathBuf::from)
            && chosen.is_file()
        {
            return Some(chosen);
        }
        // A throw-away profile must not reach the real phone by accident:
        // with automatic sending, one test download would land on it.
        if std::env::var_os("FERRY_DATA_DIR").is_some()
            && std::env::var_os("FERRY_REAL_PHONE").is_none()
        {
            return None;
        }
        // Inside WSL, only the Windows adb can see USB devices.
        if cfg!(target_os = "linux")
            && std::env::var_os("WSL_DISTRO_NAME").is_some()
            && let Some(adb) = find_on_path("adb.exe")
        {
            return Some(adb);
        }
        let bundled = self.dir.join("platform-tools").join(format!("adb{EXE}"));
        find_on_path("adb")
            .or_else(|| known_adb_locations().into_iter().find(|p| p.is_file()))
            .or_else(|| bundled.is_file().then_some(bundled))
    }

    pub fn ytdlp_version(&self) -> Option<String> {
        let ytdlp = self.ytdlp()?;
        let out = proc::capture(proc::command(ytdlp).arg("--version")).ok()?;
        let version = out.stdout.trim().to_string();
        (out.success && !version.is_empty()).then_some(version)
    }

    /// Checks everything; runs yt-dlp, so call it off the UI thread.
    pub fn status(&self) -> ToolsStatus {
        ToolsStatus {
            ytdlp: self.ytdlp_version(),
            ffmpeg: self.ffmpeg().is_some(),
            js_runtime: self.js_runtime().map(|r| r.label().to_string()),
            adb: self.adb().is_some(),
        }
    }

    /// Download the latest yt-dlp into our tools folder, replacing ours.
    pub fn install_ytdlp(
        &self,
        http: &Http,
        cancel: &AtomicBool,
        report: Report<'_>,
    ) -> Result<PathBuf> {
        let dest = self.local("yt-dlp");
        self.fetch(http, YTDLP_URL, &dest, "yt-dlp", cancel, report)?;
        make_executable(&dest)?;
        Ok(dest)
    }

    pub fn install_ffmpeg(
        &self,
        http: &Http,
        cancel: &AtomicBool,
        report: Report<'_>,
    ) -> Result<PathBuf> {
        let Some(url) = FFMPEG_ZIP_URL else {
            bail!("{}", ffmpeg_missing_message());
        };
        let zip = self.dir.join("ffmpeg.zip");
        self.fetch(http, url, &zip, "ffmpeg", cancel, report)?;
        report("Unpacking ffmpeg", 0, None);
        // ffprobe is another 170 MB and yt-dlp manages without it.
        let ffmpeg = self.local("ffmpeg");
        let result = extract_from_zip(&zip, &[(&format!("bin/ffmpeg{EXE}"), ffmpeg.as_path())]);
        let _ = std::fs::remove_file(&zip);
        result?;
        Ok(ffmpeg)
    }

    pub fn install_deno(
        &self,
        http: &Http,
        cancel: &AtomicBool,
        report: Report<'_>,
    ) -> Result<JsRuntime> {
        let Some(url) = DENO_ZIP_URL else {
            bail!(
                "No JavaScript runtime found. Install Deno (https://deno.com) so yt-dlp can read YouTube."
            );
        };
        let zip = self.dir.join("deno.zip");
        self.fetch(http, url, &zip, "Deno", cancel, report)?;
        report("Unpacking Deno", 0, None);
        let deno = self.local("deno");
        let result = extract_from_zip(&zip, &[(&format!("deno{EXE}"), deno.as_path())]);
        let _ = std::fs::remove_file(&zip);
        result?;
        Ok(JsRuntime::Deno(deno))
    }

    pub fn install_adb(
        &self,
        http: &Http,
        cancel: &AtomicBool,
        report: Report<'_>,
    ) -> Result<PathBuf> {
        let zip = self.dir.join("platform-tools.zip");
        self.fetch(http, ADB_ZIP_URL, &zip, "adb", cancel, report)?;
        let dir = self.dir.join("platform-tools");
        std::fs::create_dir_all(&dir)?;
        let targets: Vec<(String, PathBuf)> = ADB_FILES
            .iter()
            .map(|name| (format!("platform-tools/{name}"), dir.join(name)))
            .collect();
        let wanted: Vec<(&str, &Path)> = targets
            .iter()
            .map(|(name, path)| (name.as_str(), path.as_path()))
            .collect();
        let result = extract_from_zip(&zip, &wanted);
        let _ = std::fs::remove_file(&zip);
        result?;
        Ok(dir.join(ADB_FILES[0]))
    }

    /// Bring yt-dlp up to date and return its new version.
    pub fn update_ytdlp(
        &self,
        http: &Http,
        cancel: &AtomicBool,
        report: Report<'_>,
    ) -> Result<String> {
        let ours = self.local("yt-dlp");
        match self.ytdlp() {
            // A copy the user installed themselves: let it update itself.
            Some(found) if found != ours => {
                report("Updating yt-dlp", 0, None);
                let out = proc::capture(proc::command(&found).arg("-U"))?;
                if !out.success {
                    let reason = out
                        .stderr
                        .lines()
                        .last()
                        .unwrap_or("unknown error")
                        .to_string();
                    bail!("yt-dlp couldn't update itself: {reason}");
                }
            }
            _ => {
                self.install_ytdlp(http, cancel, report)?;
            }
        }
        self.ytdlp_version()
            .context("yt-dlp did not start after updating")
    }

    /// Download `url` to `dest` by way of a `.part` file.
    fn fetch(
        &self,
        http: &Http,
        url: &str,
        dest: &Path,
        label: &str,
        cancel: &AtomicBool,
        report: Report<'_>,
    ) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let part = dest.with_extension("part");
        let label = format!("Downloading {label}");
        download::download(http, url, &part, cancel, |done, total| {
            report(&label, done, total)
        })?;
        // Windows refuses to replace a program that is running.
        if dest.exists() {
            std::fs::remove_file(dest).with_context(|| {
                format!(
                    "{} is in use. Try again when downloads have finished.",
                    dest.display()
                )
            })?;
        }
        std::fs::rename(&part, dest)
            .with_context(|| format!("could not move the download to {}", dest.display()))?;
        Ok(())
    }
}

#[cfg(windows)]
fn known_adb_locations() -> Vec<PathBuf> {
    let mut locations = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        locations.push(local.join("Microsoft/WinGet/Links/adb.exe"));
        if let Ok(entries) = std::fs::read_dir(local.join("Microsoft/WinGet/Packages")) {
            for entry in entries.flatten() {
                if entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("Google.PlatformTools")
                {
                    locations.push(entry.path().join("platform-tools/adb.exe"));
                }
            }
        }
        locations.push(local.join("Android/Sdk/platform-tools/adb.exe"));
    }
    locations
}

#[cfg(not(windows))]
fn known_adb_locations() -> Vec<PathBuf> {
    let mut locations: Vec<PathBuf> = known_bin_dirs()
        .into_iter()
        .map(|dir| dir.join("adb"))
        .collect();
    if let Some(home) = dirs::home_dir() {
        locations.push(home.join("Android/Sdk/platform-tools/adb"));
        locations.push(home.join("Library/Android/sdk/platform-tools/adb"));
    }
    if let Some(sdk) = std::env::var_os("ANDROID_HOME").or_else(|| std::env::var_os("ANDROID_SDK_ROOT")) {
        locations.push(PathBuf::from(sdk).join("platform-tools/adb"));
    }
    locations
}

/// Where package managers install command-line tools on this system.
fn known_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "macos")]
    {
        for path in [
            "/opt/homebrew/bin",
            "/opt/homebrew/sbin",
            "/usr/local/bin",
            "/usr/local/sbin",
            "/opt/local/bin",
            "/opt/local/sbin",
        ] {
            dirs.push(PathBuf::from(path));
        }
        if let Some(home) = dirs::home_dir() {
            dirs.push(home.join(".local/bin"));
            dirs.push(home.join(".cargo/bin"));
            dirs.push(home.join("bin"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        dirs.push(PathBuf::from("/usr/local/bin"));
        if let Some(home) = dirs::home_dir() {
            dirs.push(home.join(".local/bin"));
            dirs.push(home.join(".cargo/bin"));
            dirs.push(home.join("bin"));
        }
    }
    dirs
}

fn find_in_known_dirs(name: &str) -> Option<PathBuf> {
    find_in_dirs(name, known_bin_dirs())
}

fn find_in_dirs(name: &str, dirs: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let file = format!("{name}{EXE}");
    dirs.into_iter()
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
}

#[cfg(target_os = "macos")]
fn ffmpeg_missing_message() -> &'static str {
    "ffmpeg is not installed. Install it with Homebrew (brew install ffmpeg) or MacPorts (sudo port install ffmpeg), or put ffmpeg on your PATH."
}

#[cfg(all(unix, not(target_os = "macos")))]
fn ffmpeg_missing_message() -> &'static str {
    "ffmpeg is not installed. Install it with your package manager (for example: sudo apt install ffmpeg)."
}

#[cfg(windows)]
fn ffmpeg_missing_message() -> &'static str {
    "ffmpeg is not installed. Install it from https://ffmpeg.org/download.html or let Ferry install its media tools."
}

fn make_executable(_path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(_path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Copy the archive entries whose path ends with each wanted suffix to the
/// given destinations. Every wanted file must be present.
fn extract_from_zip(zip_path: &Path, wanted: &[(&str, &Path)]) -> Result<()> {
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file).context("the downloaded archive is damaged")?;
    let mut found = vec![false; wanted.len()];
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name()?.replace('\\', "/");
        let hit = wanted
            .iter()
            .position(|(suffix, _)| name == *suffix || name.ends_with(&format!("/{suffix}")));
        let Some(hit) = hit else { continue };
        let dest = wanted[hit].1;
        let temp = dest.with_extension("unpack");
        let mut out = File::create(&temp)?;
        std::io::copy(&mut entry, &mut out)?;
        drop(out);
        if dest.exists() {
            std::fs::remove_file(dest).with_context(|| format!("{} is in use", dest.display()))?;
        }
        std::fs::rename(&temp, dest)?;
        make_executable(dest)?;
        found[hit] = true;
    }
    if let Some(missing) = found.iter().position(|f| !f) {
        bail!("the downloaded archive has no {}", wanted[missing].0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn extracts_wanted_entries_by_suffix() {
        let dir = std::env::temp_dir().join(format!("ferry-tools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("a.zip");
        {
            let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("build-1.0/bin/ffmpeg", options).unwrap();
            writer.write_all(b"ffmpeg-bytes").unwrap();
            writer
                .start_file("build-1.0/bin/notffmpeg", options)
                .unwrap();
            writer.write_all(b"other").unwrap();
            writer.start_file("build-1.0/README", options).unwrap();
            writer.write_all(b"readme").unwrap();
            writer.finish().unwrap();
        }
        let out = dir.join("ffmpeg");
        extract_from_zip(&zip_path, &[("bin/ffmpeg", out.as_path())]).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"ffmpeg-bytes");

        let missing = extract_from_zip(&zip_path, &[("bin/ffprobe", dir.join("x").as_path())]);
        assert!(missing.unwrap_err().to_string().contains("ffprobe"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn finds_tools_in_package_manager_dirs() {
        let dir = std::env::temp_dir().join(format!("ferry-bin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = dir.join(format!("ffmpeg{EXE}"));
        std::fs::write(&tool, b"#!/bin/sh\n").unwrap();
        assert_eq!(
            find_in_dirs("ffmpeg", [dir.clone()]),
            Some(tool.clone())
        );
        assert_eq!(find_in_dirs("missing-tool", [dir.clone()]), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_known_dirs_cover_homebrew_and_macports() {
        let dirs = known_bin_dirs();
        for wanted in ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"] {
            assert!(
                dirs.iter().any(|dir| dir == Path::new(wanted)),
                "missing {wanted} in {dirs:?}"
            );
        }
    }

}
