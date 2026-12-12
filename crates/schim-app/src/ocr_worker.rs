//! Runs Vision OCR in a short-lived child process.
//!
//! Vision keeps its text-recognition models loaded for the life of the process once it
//! has run: ~35-45 MB for the default accurate mode, on top of a menu-bar daemon that
//! otherwise idles at ~30 MB. So the app never calls Vision itself. It starts its own
//! executable as `schim-app --ocr-worker`, streams the frame over the child's stdin and
//! reads the result from its stdout. The worker stays up for [`WORKER_IDLE_EXIT`] so a
//! burst of OCR stays warm, then exits and the system gets all of it back.
//!
//! Wire format (native endian, both ends are the same binary):
//! - request:  `width u32, height u32, scale f32, accurate u8, n_langs u32,
//!   n_langs x (len u32, utf8), width*height*4 RGBA bytes`
//! - response: `status u8 (0 ok, 1 error), len u32, payload` where the payload is the
//!   `OcrDocument` as TOML, or the error message.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitCode, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use schim_core::{OcrDocument, RgbaFrame};
use schim_pal::{OcrHints, OcrProvider, PalError};

/// Command-line flag that turns the executable into an OCR worker.
pub const WORKER_FLAG: &str = "--ocr-worker";
/// How long an idle worker waits for the next request before exiting.
const WORKER_IDLE_EXIT: Duration = Duration::from_secs(60);
/// Guard against a hung worker only. A reply normally takes 0.1-0.4 s, but the first
/// accurate run from a new executable path has `aned` compile the ANE text model: 31-68 s
/// on an M1, longer under load. Killing the worker mid-compile discards that work and the
/// next request starts over, so this must stay far above the compile time.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(600);
/// Sanity cap on a frame dimension so a corrupt header cannot ask for gigabytes.
const MAX_DIM: u32 = 16_384;

/// The app-wide OCR provider backed by the worker process.
pub fn provider() -> &'static SubprocessOcr {
    static PROVIDER: OnceLock<SubprocessOcr> = OnceLock::new();
    PROVIDER.get_or_init(SubprocessOcr::default)
}

/// `OcrProvider` that forwards every request to a `--ocr-worker` child process.
#[derive(Default)]
pub struct SubprocessOcr {
    worker: Mutex<Option<Worker>>,
}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Worker {
    fn spawn() -> io::Result<Self> {
        let exe = std::env::current_exe()?;
        let mut child = Command::new(exe)
            .arg(WORKER_FLAG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("no worker stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("no worker stdout"))?;
        Ok(Self {
            child,
            stdin,
            stdout,
        })
    }

    fn exchange(
        &mut self,
        header: &[u8],
        pixels: &[u8],
    ) -> io::Result<Result<OcrDocument, String>> {
        self.stdin.write_all(header)?;
        self.stdin.write_all(pixels)?;
        self.stdin.flush()?;
        let deadline = Instant::now() + RESPONSE_TIMEOUT;
        let fd = self.stdout.as_raw_fd();
        let mut head = [0u8; 5];
        read_exact_by(&mut self.stdout, fd, &mut head, deadline)?;
        let len = u32::from_ne_bytes(head[1..5].try_into().unwrap()) as usize;
        let mut payload = vec![0u8; len];
        read_exact_by(&mut self.stdout, fd, &mut payload, deadline)?;
        let text = String::from_utf8(payload).map_err(io::Error::other)?;
        Ok(match head[0] {
            0 => toml::from_str(&text).map_err(|e| format!("bad OCR worker reply: {e}")),
            _ => Err(text),
        })
    }
}

impl OcrProvider for SubprocessOcr {
    fn recognize(&self, frame: &RgbaFrame, hints: &OcrHints) -> Result<OcrDocument, PalError> {
        let header = encode_request_header(frame, hints);
        let mut slot = self
            .worker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // A warm worker may have just hit its idle exit; then one fresh worker is retried.
        let reused = slot.is_some();
        for attempt in 0..2 {
            if slot.is_none() {
                *slot =
                    Some(Worker::spawn().map_err(|e| {
                        PalError::OcrFailed(format!("cannot start OCR worker: {e}"))
                    })?);
            }
            let worker = slot.as_mut().expect("worker was just ensured");
            match worker.exchange(&header, &frame.data) {
                Ok(result) => return result.map_err(PalError::OcrFailed),
                Err(e) => {
                    *slot = None;
                    if attempt == 0 && reused {
                        tracing::debug!(error = %e, "OCR worker went away; restarting it");
                        continue;
                    }
                    return Err(PalError::OcrFailed(format!("OCR worker failed: {e}")));
                }
            }
        }
        unreachable!("the second attempt always returns")
    }
}

/// Entry point of `schim-app --ocr-worker`: serves requests from stdin until the parent
/// closes it or none arrives for [`WORKER_IDLE_EXIT`].
pub fn run_worker() -> ExitCode {
    // Replies go to a private copy of stdout; fd 1 is pointed at stderr so nothing a
    // framework prints can corrupt the protocol.
    // SAFETY: plain fd duplication on fds this process owns.
    let mut out = unsafe {
        let fd = libc::dup(libc::STDOUT_FILENO);
        if fd < 0 || libc::dup2(libc::STDERR_FILENO, libc::STDOUT_FILENO) < 0 {
            return ExitCode::FAILURE;
        }
        File::from_raw_fd(fd)
    };
    let ocr = schim_pal::platform::default_ocr();
    // The parent sends one request and waits for its reply, so the lock's read buffer
    // never holds the start of a next request while we poll the fd.
    let mut stdin = io::stdin().lock();
    let fd = io::stdin().as_raw_fd();
    loop {
        match wait_readable(fd, WORKER_IDLE_EXIT) {
            Ok(true) => {}
            Ok(false) => return ExitCode::SUCCESS, // idle long enough: give the memory back
            Err(_) => return ExitCode::FAILURE,
        }
        let (frame, hints) = match decode_request(&mut stdin) {
            Ok(Some(req)) => req,
            Ok(None) => return ExitCode::SUCCESS, // parent closed the pipe
            Err(e) => {
                eprintln!("schim OCR worker: bad request: {e}");
                return ExitCode::FAILURE;
            }
        };
        let (status, payload) = match ocr.recognize(&frame, &hints) {
            Ok(doc) => match toml::to_string(&doc) {
                Ok(text) => (0u8, text),
                Err(e) => (1, format!("cannot encode OCR result: {e}")),
            },
            Err(e) => (1, e.to_string()),
        };
        drop(frame);
        let mut reply = Vec::with_capacity(5 + payload.len());
        reply.push(status);
        reply.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
        reply.extend_from_slice(payload.as_bytes());
        if out.write_all(&reply).is_err() {
            return ExitCode::FAILURE;
        }
    }
}

fn encode_request_header(frame: &RgbaFrame, hints: &OcrHints) -> Vec<u8> {
    let lang_bytes: usize = hints.language_codes.iter().map(|code| 4 + code.len()).sum();
    let mut out = Vec::with_capacity(17 + lang_bytes);
    out.extend_from_slice(&frame.width.to_ne_bytes());
    out.extend_from_slice(&frame.height.to_ne_bytes());
    out.extend_from_slice(&frame.scale_factor.to_ne_bytes());
    out.push(u8::from(hints.accurate));
    out.extend_from_slice(&(hints.language_codes.len() as u32).to_ne_bytes());
    for code in &hints.language_codes {
        out.extend_from_slice(&(code.len() as u32).to_ne_bytes());
        out.extend_from_slice(code.as_bytes());
    }
    out
}

/// Reads one request; `Ok(None)` on a clean EOF before any byte of it.
fn decode_request(r: &mut impl Read) -> io::Result<Option<(RgbaFrame, OcrHints)>> {
    let mut head = [0u8; 17];
    match r.read(&mut head[..1])? {
        0 => return Ok(None),
        _ => r.read_exact(&mut head[1..])?,
    }
    let u32_at = |b: &[u8], i: usize| u32::from_ne_bytes(b[i..i + 4].try_into().unwrap());
    let (width, height) = (u32_at(&head, 0), u32_at(&head, 4));
    let scale = f32::from_ne_bytes(head[8..12].try_into().unwrap());
    let accurate = head[12] != 0;
    let n_langs = u32_at(&head, 13);
    if width == 0 || height == 0 || width > MAX_DIM || height > MAX_DIM || n_langs > 64 {
        return Err(io::Error::other("request header out of range"));
    }
    let mut language_codes = Vec::with_capacity(n_langs as usize);
    for _ in 0..n_langs {
        let mut len = [0u8; 4];
        r.read_exact(&mut len)?;
        let len = u32::from_ne_bytes(len) as usize;
        if len > 64 {
            return Err(io::Error::other("language tag too long"));
        }
        let mut code = vec![0u8; len];
        r.read_exact(&mut code)?;
        language_codes.push(String::from_utf8(code).map_err(io::Error::other)?);
    }
    let mut data = vec![0u8; width as usize * height as usize * 4];
    r.read_exact(&mut data)?;
    let frame = RgbaFrame::new(width, height, scale, data).map_err(io::Error::other)?;
    Ok(Some((
        frame,
        OcrHints {
            language_codes,
            accurate,
        },
    )))
}

/// Waits until `fd` has data (or EOF). `Ok(false)` when `timeout` passed first.
fn wait_readable(fd: RawFd, timeout: Duration) -> io::Result<bool> {
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = timeout.as_millis().min(i32::MAX as u128) as libc::c_int;
    loop {
        // SAFETY: one valid pollfd for the duration of the call.
        let n = unsafe { libc::poll(&mut pfd, 1, ms) };
        if n >= 0 {
            return Ok(n > 0);
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

fn read_exact_by(
    r: &mut impl Read,
    fd: RawFd,
    mut buf: &mut [u8],
    deadline: Instant,
) -> io::Result<()> {
    while !buf.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || !wait_readable(fd, left)? {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "OCR worker timed out",
            ));
        }
        match r.read(buf)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => buf = &mut buf[n..],
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use schim_core::{OcrLine, OcrQuad, RectF};

    #[test]
    fn request_round_trips_frame_and_hints() {
        let data: Vec<u8> = (0..(7 * 3 * 4)).map(|i| i as u8).collect();
        let frame = RgbaFrame::new(7, 3, 2.0, data.clone()).unwrap();
        let hints = OcrHints {
            language_codes: vec!["zh-Hans".into(), "en-US".into()],
            accurate: false,
        };
        let header = encode_request_header(&frame, &hints);
        let mut r = io::Cursor::new(header).chain(io::Cursor::new(&frame.data[..]));
        let (f, h) = decode_request(&mut r).unwrap().unwrap();
        assert_eq!((f.width, f.height, f.scale_factor), (7, 3, 2.0));
        assert_eq!(&f.data[..], &data[..]);
        assert_eq!(h.language_codes, hints.language_codes);
        assert!(!h.accurate);
        assert!(
            decode_request(&mut r).unwrap().is_none(),
            "clean EOF ends the stream"
        );
    }

    #[test]
    fn corrupt_headers_are_rejected() {
        let mut bad = vec![0u8; 17];
        bad[0..4].copy_from_slice(&(MAX_DIM + 1).to_ne_bytes());
        bad[4..8].copy_from_slice(&1u32.to_ne_bytes());
        assert!(decode_request(&mut io::Cursor::new(bad)).is_err());
    }

    #[test]
    fn ocr_document_survives_the_toml_payload() {
        let doc = OcrDocument {
            lines: vec![OcrLine {
                text: "Schim 截图 \"quoted\"".into(),
                quad: OcrQuad::from_rect(RectF::new(1.5, 2.0, 30.25, 9.0)),
                confidence: 0.75,
                words: Vec::new(),
            }],
            language_tags: vec!["zh-Hans".into()],
        };
        let text = toml::to_string(&doc).unwrap();
        assert_eq!(toml::from_str::<OcrDocument>(&text).unwrap(), doc);
        let empty = OcrDocument::default();
        assert_eq!(
            toml::from_str::<OcrDocument>(&toml::to_string(&empty).unwrap()).unwrap(),
            empty
        );
    }
}
