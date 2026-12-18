use std::sync::Mutex;

use axum::http::{HeaderMap, HeaderName, HeaderValue, Request, header, request::Parts};
use bytes::{Buf, BytesMut};
use httparse::Status;

const MAX_PENDING: usize = 512 * 1024;
const MAX_REUSABLE: usize = 8 * 1024;

#[derive(Default)]
pub(in crate::server) struct Capture(Mutex<Incoming>);

#[derive(Default)]
struct Incoming {
    buffer: BytesMut,
    skip: u64,
    chunked: bool,
    trailers: bool,
    disabled: bool,
}

#[derive(Clone)]
struct Names(String);

impl Names {
    fn by_header(&self) -> Option<HeaderMap<&str>> {
        let mut names = HeaderMap::<&str>::default();
        for spelling in self.0.split_terminator(':') {
            let name = HeaderName::from_bytes(spelling.as_bytes()).ok()?;
            names.append(name, spelling);
        }
        Some(names)
    }
}

impl Capture {
    pub(in crate::server) fn observe(&self, bytes: &[u8]) {
        let mut input = self.0.lock().unwrap();
        if input.disabled {
            return;
        }
        let skipped = input.skip.min(bytes.len() as u64);
        input.skip -= skipped;
        let bytes = &bytes[skipped as usize..];
        if bytes.len() > MAX_PENDING - input.buffer.len() {
            input.disable();
            return;
        }
        input.buffer.extend_from_slice(bytes);
        if input.chunked && input.skip_chunks().is_none() {
            input.disable();
        }
    }

    pub(in crate::server) fn attach<B>(&self, request: &mut Request<B>) {
        let mut input = self.0.lock().unwrap();
        if input.disabled {
            return;
        }
        if let Some(names) = input.take_names(request.headers()) {
            request.extensions_mut().insert(names);
        } else {
            input.disable();
        }
    }
}

impl Incoming {
    fn disable(&mut self) {
        self.disabled = true;
        self.buffer = BytesMut::new();
    }

    fn consume(&mut self, length: usize) {
        if length == self.buffer.len() {
            self.buffer.clear();
            if self.buffer.try_reclaim(MAX_REUSABLE + 1) {
                self.buffer = BytesMut::new();
            }
        } else {
            self.buffer.advance(length);
        }
    }

    fn skip_bytes(&mut self, length: u64) {
        let buffered = length.min(self.buffer.len() as u64);
        self.consume(buffered as usize);
        self.skip = length - buffered;
    }

    fn skip_chunks(&mut self) -> Option<()> {
        while self.skip == 0 && !self.buffer.is_empty() {
            if self.trailers {
                let Status::Complete((end, _)) =
                    httparse::parse_headers(&self.buffer, &mut [httparse::EMPTY_HEADER; 100])
                        .ok()?
                else {
                    break;
                };
                self.consume(end);
                self.trailers = false;
                self.chunked = false;
                break;
            }
            let Status::Complete((end, size)) = httparse::parse_chunk_size(&self.buffer).ok()?
            else {
                break;
            };
            self.consume(end);
            if size == 0 {
                self.trailers = true;
            } else {
                self.skip_bytes(size.checked_add(2)?);
            }
        }
        Some(())
    }

    fn take_names(&mut self, headers: &HeaderMap) -> Option<Names> {
        if self.chunked || self.skip != 0 {
            return None;
        }
        let mut fields = [httparse::EMPTY_HEADER; 100];
        let mut head = httparse::Request::new(&mut fields);
        let Status::Complete(end) = head.parse(&self.buffer).ok()? else {
            return None;
        };
        let size = head.headers.iter().map(|field| field.name.len() + 1).sum();
        let mut names = String::with_capacity(size);
        for field in head.headers {
            names.push_str(field.name);
            names.push(':');
        }
        self.consume(end);
        if headers.contains_key(header::TRANSFER_ENCODING) {
            self.chunked = true;
            self.skip_chunks()?;
        } else if let Some(length) = headers.get(header::CONTENT_LENGTH) {
            self.skip_bytes(length.to_str().ok()?.parse().ok()?);
        }
        Some(Names(names))
    }
}

pub(super) fn script_headers(parts: &Parts) -> Vec<(String, HeaderValue)> {
    let names = parts.extensions.get::<Names>().and_then(Names::by_header);
    let mut result = Vec::with_capacity(parts.headers.len());
    for name in parts.headers.keys() {
        let mut spellings = names.iter().flat_map(|names| names.get_all(name));
        for value in parts.headers.get_all(name) {
            let spelling = spellings.next().copied().unwrap_or(name.as_str());
            result.push((spelling.to_owned(), value.clone()));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_large_requests_and_preserves_pipelined_header_names() {
        let long = "x".repeat(4 * MAX_REUSABLE);
        let head = format!("GET / HTTP/1.1\r\nX-Long: {long}\r\n\r\n");
        let next = b"GET /next HTTP/1.1\r\nx-Test: a\r\nOTHER: b\r\nX-TEST: c\r\n\r\n";
        for pipelined in [false, true] {
            let capture = Capture::default();
            if pipelined {
                capture.observe(&[head.as_bytes(), next].concat());
            } else {
                for block in head.as_bytes().chunks(3000) {
                    capture.observe(block);
                }
            }
            let mut first = Request::get("/").header("x-long", &long).body(()).unwrap();
            capture.attach(&mut first);
            assert_eq!(script_headers(&first.into_parts().0)[0].0, "X-Long");
            if !pipelined {
                assert_eq!(capture.0.lock().unwrap().buffer.capacity(), 0);
                capture.observe(next);
            }
            let mut request = Request::get("/next")
                .header("x-test", "a")
                .header("other", "b")
                .header("x-test", "c")
                .body(())
                .unwrap();
            capture.attach(&mut request);
            let headers = script_headers(&request.into_parts().0);
            let names: Vec<_> = headers.iter().map(|(name, _)| name.as_str()).collect();
            assert_eq!(names, ["x-Test", "X-TEST", "OTHER"]);
            assert!(
                !capture
                    .0
                    .lock()
                    .unwrap()
                    .buffer
                    .try_reclaim(MAX_REUSABLE + 1)
            );
        }
    }

    #[test]
    fn keeps_next_request_spelling_after_fragmented_bodies_and_trailers() {
        for (framing, length, body) in [
            ("Content-Length", "5", "hello"),
            (
                "Transfer-Encoding",
                "chunked",
                "2\r\nhe\r\n3;x=y\r\nllo\r\n0\r\n\r\n",
            ),
            (
                "Transfer-Encoding",
                "chunked",
                "5\r\nhello\r\n0\r\nX-Trace: ignored\r\n\r\n",
            ),
        ] {
            let head = format!("POST /test HTTP/1.1\r\n{framing}: {length}\r\n\r\n");
            let rest = format!("{body}GET /test HTTP/1.1\r\nX-Trace: one\r\nx-TRACE: two\r\n\r\n");
            for split in 0..=rest.len() {
                let capture = Capture::default();
                capture.observe(head.as_bytes());
                capture.observe(&rest.as_bytes()[..split]);
                let mut first = Request::post("/test")
                    .header(framing, length)
                    .body(())
                    .unwrap();
                capture.attach(&mut first);
                for byte in rest.as_bytes()[split..].chunks(1) {
                    capture.observe(byte);
                }
                let mut next = Request::get("/test")
                    .header("x-trace", "one")
                    .header("x-trace", "two")
                    .body(())
                    .unwrap();
                capture.attach(&mut next);
                let headers = script_headers(&next.into_parts().0);
                assert_eq!(headers[0].0, "X-Trace");
                assert_eq!(headers[0].1, "one");
                assert_eq!(headers[1].0, "x-TRACE");
                assert_eq!(headers[1].1, "two");
            }
        }
    }

    #[test]
    fn only_forwards_accepted_fields_and_falls_back_when_tracking_stops() {
        for overflow in [false, true] {
            let capture = Capture::default();
            if overflow {
                capture.observe(&vec![0; MAX_PENDING + 1]);
            }
            capture.observe(b"GET / HTTP/1.1\r\nX-Name: raw\r\nX-Extra: ignored\r\n\r\n");
            let mut request = Request::get("/")
                .header("x-name", "accepted")
                .body(())
                .unwrap();
            capture.attach(&mut request);
            let headers = script_headers(&request.into_parts().0);
            assert_eq!(headers.len(), 1);
            assert_eq!(headers[0].0, if overflow { "x-name" } else { "X-Name" });
            assert_eq!(headers[0].1, "accepted");
        }
    }
}
