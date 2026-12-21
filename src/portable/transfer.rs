use anyhow::{Result, ensure};
use curl::easy::Easy;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, Write},
    path::Path,
    time::{Duration, Instant},
};

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) struct Progress<'a> {
    label: &'a str,
    status: fn(&str),
    started: Instant,
    last: Instant,
    offset: u64,
    bytes: u64,
}

impl<'a> Progress<'a> {
    pub(super) fn new(label: &'a str, offset: u64, status: fn(&str)) -> Self {
        let started = Instant::now();
        Self {
            label,
            status,
            started,
            last: started,
            offset,
            bytes: 0,
        }
    }

    fn line(&self, total: Option<u64>) -> String {
        let done = self.offset + self.bytes;
        let elapsed = self.started.elapsed().as_secs_f64();
        let rate = self.bytes as f64 / 1048576.0 / elapsed.max(0.001);
        let percent = total
            .filter(|n| *n > 0)
            .map(|n| format!("  {:.0}%", 100.0 * done as f64 / n as f64))
            .unwrap_or_default();
        format!(
            "[>>] {}  {done} bytes{percent}  {rate:.2} MiB/s  {elapsed:.4}s",
            self.label
        )
    }

    pub(super) fn advance(&mut self, size: usize, total: Option<u64>) {
        self.bytes += size as u64;
        if self.last.elapsed() >= Duration::from_secs(1) {
            self.report(total);
            self.last = Instant::now();
        }
    }

    pub(super) fn report(&self, total: Option<u64>) {
        (self.status)(&self.line(total));
    }
}

pub(super) fn file_digest(file: &mut fs::File, name: &str, status: fn(&str)) -> Result<String> {
    let mut sha = Sha256::new();
    let mut buffer = [0; 65536];
    let label = format!("Verify {name}");
    let mut progress = Progress::new(&label, 0, status);
    let total = file.metadata().ok().map(|m| m.len());
    loop {
        let size = file.read(&mut buffer)?;
        if size == 0 {
            break;
        }
        sha.update(&buffer[..size]);
        progress.advance(size, total);
    }
    progress.report(total);
    Ok(hex(&sha.finalize()))
}

#[derive(Default)]
struct Headers {
    status: u16,
    etag: Option<String>,
    range: Option<String>,
    length: Option<u64>,
}

impl Headers {
    fn line(&mut self, line: &[u8]) {
        let Ok(line) = std::str::from_utf8(line) else {
            return;
        };
        if line.starts_with("HTTP/") {
            *self = Self::default();
            self.status = line
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse().ok())
                .unwrap_or_default();
        } else if let Some((name, value)) = line.split_once(':') {
            let value = value.trim();
            if name.eq_ignore_ascii_case("etag") {
                self.etag = value
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .filter(|v| v.bytes().all(|b| b.is_ascii_graphic() && b != b'"'))
                    .map(|_| value.to_owned());
            } else if name.eq_ignore_ascii_case("content-range") {
                self.range = Some(value.to_owned());
            } else if name.eq_ignore_ascii_case("content-length") {
                self.length = value.parse().ok();
            }
        }
    }

    fn resumed_length(&self, offset: u64, validator: &str) -> Option<u64> {
        if self.status != 206 || self.etag.as_deref() != Some(validator) {
            return None;
        }
        let (span, total) = self
            .range
            .as_ref()?
            .strip_prefix("bytes ")?
            .split_once('/')?;
        let total: u64 = total.parse().ok()?;
        (total > offset
            && span == format!("{offset}-{}", total - 1)
            && self.length.is_none_or(|length| length == total - offset))
        .then_some(total)
    }
}

pub(super) fn transfer(
    url: &str,
    path: &Path,
    name: &str,
    expected_size: Option<u64>,
    log: fn(&str),
) -> Result<()> {
    ensure!(
        url.starts_with("https://") || (cfg!(test) && url.starts_with("http://127.0.0.1:")),
        "Setup downloads require HTTPS"
    );
    let mut resume: Option<(u64, String)> = None;
    for attempt in 0..3 {
        if attempt > 0 {
            log(&format!("[..] {name} retry {}/2", attempt));
            std::thread::sleep(Duration::from_secs(attempt));
        }
        let mut request = Easy::new();
        request
            .url(url)
            .map_err(|_| anyhow::anyhow!("Invalid {name} download address"))?;
        #[cfg(test)]
        if url.starts_with("http://127.0.0.1:") {
            request.proxy("")?;
        }
        if expected_size.is_some() {
            request.low_speed_limit(1024)?;
            request.low_speed_time(Duration::from_secs(60))?;
            request.timeout(Duration::from_secs(3600))?;
        } else {
            request.timeout(Duration::from_secs(300))?;
        }
        request.useragent("FxServer-Rust")?;
        request.connect_timeout(Duration::from_secs(15))?;
        request.follow_location(true)?;
        request.max_redirections(10)?;
        request.fail_on_error(true)?;
        let result = unsafe {
            curl_sys::curl_easy_setopt(
                request.raw(),
                curl_sys::CURLOPT_REDIR_PROTOCOLS,
                std::ffi::c_long::from(curl_sys::CURLPROTO_HTTPS),
            )
        };
        if result != curl_sys::CURLE_OK {
            return Err(curl::Error::new(result).into());
        }
        let offset = resume.as_ref().map_or(0, |r| r.0);
        if let Some((_, tag)) = &resume {
            request.range(&format!("{offset}-"))?;
            let mut list = curl::easy::List::new();
            list.append(&format!("If-Range: {tag}"))?;
            request.http_headers(list)?;
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(offset == 0)
            .open(path)?;
        file.seek(std::io::SeekFrom::Start(offset))?;
        let headers = std::cell::RefCell::new(Headers::default());
        let mut progress = Progress::new(name, offset, log);
        let mut error = None;
        let mut invalid = false;
        let result = {
            let mut t = request.transfer();
            t.header_function(|line| {
                headers.borrow_mut().line(line);
                true
            })?;
            t.write_function(|bytes| {
                let h = headers.borrow();
                let total = if h.status == 200 {
                    if progress.offset != 0 {
                        if let Err(e) = file.set_len(0).and_then(|()| file.rewind()) {
                            error = Some(e);
                            return Ok(0);
                        }
                        log(&format!("[..] {name} restarting from byte 0"));
                        progress.offset = 0;
                    }
                    h.length
                } else if let Some((_, tag)) = &resume {
                    let Some(total) = h.resumed_length(offset, tag) else {
                        invalid = true;
                        return Ok(0);
                    };
                    Some(total)
                } else {
                    return Ok(0);
                };
                if let Some(size) = expected_size
                    && (total.is_some_and(|n| n != size)
                        || progress.offset + progress.bytes + bytes.len() as u64 > size)
                {
                    error = Some(std::io::Error::other(format!(
                        "Unexpected {name} download size"
                    )));
                    return Ok(0);
                }
                if let Err(e) = file.write_all(bytes) {
                    error = Some(e);
                    return Ok(0);
                }
                progress.advance(bytes.len(), total);
                Ok(bytes.len())
            })?;
            t.perform()
        };
        log(&format!(
            "[>>] {name} attempt={} written_bytes={} offset={} elapsed_ms={}",
            attempt + 1,
            progress.bytes,
            progress.offset,
            progress.started.elapsed().as_millis()
        ));
        if let Some(e) = error {
            return Err(e.into());
        }
        let status = request.response_code()?;
        let h = headers.into_inner();
        let done = progress.offset + progress.bytes;
        let total = if status == 200 {
            h.length
        } else {
            resume
                .as_ref()
                .and_then(|(_, tag)| h.resumed_length(offset, tag))
        };
        progress.report(total);
        if result.is_ok()
            && ((status == 200 && progress.offset == 0 && total.is_none_or(|n| n == done))
                || (status == 206 && total == Some(done)))
        {
            return Ok(());
        }
        let transient = invalid
            || (status == 206 && offset != 0)
            || matches!(status, 408 | 416 | 429 | 500 | 502..=504)
            || result.as_ref().is_err_and(|e| {
                e.is_operation_timedout()
                    || e.is_couldnt_connect()
                    || e.is_couldnt_resolve_host()
                    || e.is_partial_file()
                    || e.is_recv_error()
            });
        if !transient || attempt == 2 {
            if let Err(e) = result {
                anyhow::bail!("{name} transfer failed (HTTP {status}, curl {})", e.code());
            }
            anyhow::bail!("{name} download failed (HTTP {status})")
        }
        resume = if !invalid && progress.bytes > 0 && total.is_none_or(|n| done < n) {
            h.etag.map(|tag| (done, tag))
        } else {
            None
        };
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_reports_bytes_and_elapsed_time_without_a_known_total() {
        let mut progress = Progress::new("Cfx runtime", 3, |_| {});
        progress.advance(2, None);
        let line = progress.line(None);
        assert!(line.contains("Cfx runtime  5 bytes"));
        assert!(line.contains("MiB/s") && line.ends_with('s'));
        assert!(!line.contains('%'));
        assert!(progress.line(Some(10)).contains("50%"));
    }

    #[test]
    fn resume_requires_exact_offset_and_strong_validator() {
        let mut h = Headers::default();
        for line in ["HTTP/2 206", "ETag: \"v1\"", "Content-Range: bytes 4-9/10"] {
            h.line(line.as_bytes());
        }
        assert_eq!(h.resumed_length(4, "\"v1\""), Some(10));
        assert_eq!(h.resumed_length(3, "\"v1\""), None);
        assert_eq!(h.resumed_length(4, "\"v2\""), None);
        h.line(b"Content-Length: 5");
        assert_eq!(h.resumed_length(4, "\"v1\""), None);
        h.line(b"HTTP/2 206");
        h.line(b"ETag: W/\"v1\"");
        assert!(h.etag.is_none());
        h.line(b"ETag: \"v1\", \"v2\"");
        assert!(h.etag.is_none());
    }
}
