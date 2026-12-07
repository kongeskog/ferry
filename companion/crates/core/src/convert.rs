//! Converting audio (or the audio track of a video) to MP3 with ffmpeg.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::{Result, bail};

use crate::proc;

/// Convert `input` to an MP3 at `output`. `progress` receives seconds of
/// audio written so far.
pub fn to_mp3(
    ffmpeg: &Path,
    input: &Path,
    output: &Path,
    vbr_quality: u8,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let mut cmd = proc::command(ffmpeg);
    cmd.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"])
        .arg(input)
        // First audio stream only; drop video and cover-art streams.
        .args(["-map", "0:a:0", "-vn", "-c:a", "libmp3lame", "-q:a"])
        .arg(vbr_quality.to_string())
        .args(["-map_metadata", "0", "-id3v2_version", "3"])
        .args(["-progress", "pipe:1", "-nostats"])
        .arg(output);

    let finished = proc::run_streaming(cmd, cancel, |line| {
        if let Some(secs) = parse_progress_line(line) {
            progress(secs);
        }
    });
    let finished = match finished {
        Ok(finished) => finished,
        Err(err) => {
            let _ = std::fs::remove_file(output);
            return Err(err);
        }
    };
    if !finished.success || !output.is_file() {
        let _ = std::fs::remove_file(output);
        let reason = finished
            .tail
            .iter()
            .rev()
            .find(|line| !is_progress_noise(line))
            .cloned()
            .unwrap_or_else(|| "ffmpeg failed".to_string());
        bail!("Couldn't convert the audio: {reason}");
    }
    Ok(())
}

/// Seconds of output from an ffmpeg `-progress` line (`out_time_us=…`).
fn parse_progress_line(line: &str) -> Option<u64> {
    // Older builds only print out_time_ms, which is also in microseconds.
    let micros = line
        .strip_prefix("out_time_us=")
        .or_else(|| line.strip_prefix("out_time_ms="))?;
    micros.trim().parse::<u64>().ok().map(|us| us / 1_000_000)
}

fn is_progress_noise(line: &str) -> bool {
    let key = line.split('=').next().unwrap_or("");
    line.contains('=')
        && matches!(
            key,
            "bitrate"
                | "total_size"
                | "out_time_us"
                | "out_time_ms"
                | "out_time"
                | "dup_frames"
                | "drop_frames"
                | "speed"
                | "progress"
                | "frame"
                | "fps"
                | "size"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines() {
        assert_eq!(parse_progress_line("out_time_us=125000000"), Some(125));
        assert_eq!(parse_progress_line("out_time_ms=3000000"), Some(3));
        assert_eq!(parse_progress_line("out_time_us=N/A"), None);
        assert_eq!(parse_progress_line("speed=42.1x"), None);
        assert!(is_progress_noise("progress=end"));
        assert!(!is_progress_noise(
            "Error opening input: Invalid data found"
        ));
    }
}
