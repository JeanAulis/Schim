//! macOS system offline translation bridge (Apple Translation framework).

#[cfg(any(apple_translate, test))]
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
#[cfg(any(apple_translate, test))]
use std::time::{Duration, Instant};

#[cfg(any(apple_translate, test))]
use crate::platform::LocalTranslationError;

/// Maximum time to wait for the Swift translation task to call back.
#[cfg(any(apple_translate, test))]
pub(crate) const WAIT_TIMEOUT: Duration = Duration::from_secs(35);
/// Polling interval for cancellation while awaiting the callback.
#[cfg(any(apple_translate, test))]
pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(60);

#[cfg(any(apple_translate, test))]
type LocalResult = Result<Vec<String>, LocalTranslationError>;
#[cfg(any(apple_translate, test))]
type Tx = mpsc::Sender<LocalResult>;

#[cfg(any(apple_translate, test))]
extern "C" fn reply(token: usize, status: i32, data: *const std::ffi::c_char) {
    // The Swift task owns this sender until its single callback, even after Rust stops waiting.
    let tx = unsafe { Box::from_raw(token as *mut Tx) };
    let error = match status {
        1 => LocalTranslationError::Unavailable,
        2 => LocalTranslationError::Language,
        3 => LocalTranslationError::Pack,
        _ => LocalTranslationError::Failed,
    };
    let result = if status == 0 && !data.is_null() {
        serde_json::from_slice(unsafe { std::ffi::CStr::from_ptr(data) }.to_bytes())
            .map_err(|_| LocalTranslationError::BadResponse)
    } else {
        Err(error)
    };
    let _ = tx.send(result);
}

/// Waits for the single callback while polling `cancel`, with an explicit deadline.
#[cfg(any(apple_translate, test))]
pub(crate) fn wait_local(
    rx: mpsc::Receiver<LocalResult>,
    cancel: &AtomicBool,
    timeout: Duration,
) -> LocalResult {
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(LocalTranslationError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(LocalTranslationError::Timeout);
        }
        match rx.recv_timeout(POLL_INTERVAL) {
            Ok(reply) => return reply,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(LocalTranslationError::Failed),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(apple_translate)]
pub fn translate_local(rows: &[String], target: &str, cancel: &AtomicBool) -> LocalResult {
    use std::ffi::{CString, c_char, c_void};

    unsafe extern "C" {
        fn schim_translate(
            input: *const c_char,
            target: *const c_char,
            token: usize,
            callback: extern "C" fn(usize, i32, *const c_char),
        ) -> *mut c_void;
        fn schim_translation_finish(handle: *mut c_void, cancel: bool);
    }

    let (tx, rx): (Tx, _) = mpsc::channel();
    let input = CString::new(serde_json::json!(rows).to_string())
        .map_err(|_| LocalTranslationError::BadResponse)?;
    let target = CString::new(target).map_err(|_| LocalTranslationError::Language)?;
    let handle = unsafe {
        schim_translate(
            input.as_ptr(),
            target.as_ptr(),
            Box::into_raw(Box::new(tx)) as usize,
            reply,
        )
    };
    let result = wait_local(rx, cancel, WAIT_TIMEOUT);
    // Balance passRetained once, independently of the callback's lifetime.
    if !handle.is_null() {
        unsafe { schim_translation_finish(handle, result.is_err()) }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    fn token(tx: Tx) -> usize {
        Box::into_raw(Box::new(tx)) as usize
    }

    fn ptr(text: &str) -> CString {
        CString::new(text).unwrap()
    }

    #[test]
    fn wait_bounds_match_offline_contract() {
        assert_eq!(WAIT_TIMEOUT, Duration::from_secs(35));
        assert_eq!(POLL_INTERVAL, Duration::from_millis(60));
    }

    #[test]
    fn status_codes_map_to_typed_errors_and_bad_json() {
        let (tx, rx): (Tx, _) = mpsc::channel();
        let data = ptr("[\"译文\"]");
        reply(token(tx), 0, data.as_ptr());
        assert_eq!(rx.try_recv().unwrap().unwrap(), vec!["译文".to_string()]);

        let (tx, rx): (Tx, _) = mpsc::channel();
        reply(token(tx), 0, std::ptr::null());
        assert_eq!(rx.try_recv().unwrap(), Err(LocalTranslationError::Failed));

        let (tx, rx): (Tx, _) = mpsc::channel();
        let bad = ptr("not json");
        reply(token(tx), 0, bad.as_ptr());
        assert_eq!(
            rx.try_recv().unwrap(),
            Err(LocalTranslationError::BadResponse)
        );

        for (status, expected) in [
            (1, LocalTranslationError::Unavailable),
            (2, LocalTranslationError::Language),
            (3, LocalTranslationError::Pack),
            (4, LocalTranslationError::Failed),
            (5, LocalTranslationError::Failed),
        ] {
            let (tx, rx): (Tx, _) = mpsc::channel();
            reply(token(tx), status, std::ptr::null());
            assert_eq!(rx.try_recv().unwrap(), Err(expected));
        }
    }

    #[test]
    fn wait_cancels_disconnects_and_times_out() {
        let (_tx, rx): (Tx, _) = mpsc::channel();
        let flag = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(10));
                flag.store(true, Ordering::Relaxed)
            });
            assert_eq!(
                wait_local(rx, &flag, Duration::from_secs(5)),
                Err(LocalTranslationError::Cancelled)
            );
        });

        let (tx, rx): (Tx, _) = mpsc::channel();
        drop(tx);
        assert_eq!(
            wait_local(rx, &AtomicBool::new(false), Duration::from_secs(5)),
            Err(LocalTranslationError::Failed)
        );

        let (_tx, rx): (Tx, _) = mpsc::channel();
        let started = Instant::now();
        assert_eq!(
            wait_local(rx, &AtomicBool::new(false), Duration::from_millis(120)),
            Err(LocalTranslationError::Timeout)
        );
        assert!(started.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn late_callback_after_cancel_is_safe_and_consumes_sender() {
        let (tx, rx): (Tx, _) = mpsc::channel();
        let raw = token(tx);
        assert_eq!(
            wait_local(rx, &AtomicBool::new(true), Duration::from_secs(5)),
            Err(LocalTranslationError::Cancelled)
        );
        let data = ptr("[]");
        // The callback still owns its sender; a late notification must be harmless.
        reply(raw, 0, data.as_ptr());
    }

    #[cfg(not(apple_translate))]
    #[test]
    fn missing_sdk_reports_unavailable() {
        let rows = vec!["你好".to_string()];
        assert_eq!(
            crate::platform::translate_local(&rows, "en", &AtomicBool::new(false)),
            Err(LocalTranslationError::Unavailable)
        );
    }

    #[cfg(apple_translate)]
    #[test]
    fn translate_local_rejects_nul_target() {
        let rows = vec!["hello".to_string()];
        assert_eq!(
            translate_local(&rows, "e\0n", &AtomicBool::new(false)),
            Err(LocalTranslationError::Language)
        );
    }
}
