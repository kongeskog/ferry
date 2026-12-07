//! Downloading a file over HTTP with progress, resume and cancellation.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use ureq::ResponseExt;

use crate::http::{Http, friendly, host_of};
use crate::proc::Cancelled;

pub struct Downloaded {
    pub content_type: Option<String>,
    pub final_url: String,
    pub bytes: u64,
}

/// Download `url` into `dest`. If `dest` already holds the start of the file
/// (an interrupted earlier attempt), only the rest is requested.
pub fn download(
    http: &Http,
    url: &str,
    dest: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<Downloaded> {
    // One retry covers "the partial file no longer matches the server's".
    for attempt in 0..2 {
        match try_download(http, url, dest, cancel, &mut progress)? {
            Some(done) => return Ok(done),
            None if attempt == 0 => {
                let _ = std::fs::remove_file(dest);
            }
            None => break,
        }
    }
    bail!("{} would not send the file.", host_of(url))
}

/// `Ok(None)` asks the caller to discard the partial file and start over.
fn try_download(
    http: &Http,
    url: &str,
    dest: &Path,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(u64, Option<u64>),
) -> Result<Option<Downloaded>> {
    let existing = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);

    let mut request = http.agent().get(url);
    if existing > 0 {
        request = request.header("Range", format!("bytes={existing}-"));
    }
    let mut response = request.call().map_err(|e| friendly(url, e))?;
    let status = response.status().as_u16();

    let (mut file, mut done) = match status {
        206 => {
            let file = OpenOptions::new()
                .append(true)
                .open(dest)
                .with_context(|| format!("could not open {}", dest.display()))?;
            (file, existing)
        }
        200 => {
            let file = File::create(dest)
                .with_context(|| format!("could not create {}", dest.display()))?;
            (file, 0)
        }
        416 if existing > 0 => return Ok(None),
        other => bail!("{} answered with HTTP {other}.", host_of(url)),
    };

    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let final_url = response.get_uri().to_string();
    // For a 206 the length is what remains, not the whole file.
    let total = response.body().content_length().map(|len| len + done);

    let mut reader = response.body_mut().as_reader();
    let mut buf = vec![0u8; 128 * 1024];
    let mut last_report = Instant::now() - Duration::from_secs(1);
    progress(done, total);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        let n = reader
            .read(&mut buf)
            .with_context(|| format!("the connection to {} was lost", host_of(url)))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .with_context(|| format!("could not write to {}", dest.display()))?;
        done += n as u64;
        if last_report.elapsed() >= Duration::from_millis(150) {
            last_report = Instant::now();
            progress(done, total);
        }
    }
    file.flush()?;
    drop(file);

    if total.is_some_and(|total| done < total) {
        bail!("The download stopped early. Try again to pick up where it left off.");
    }
    progress(done, total.or(Some(done)));
    Ok(Some(Downloaded {
        content_type,
        final_url,
        bytes: done,
    }))
}
