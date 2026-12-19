pub(crate) fn drop_files(path: impl Iterator<Item = u16>) -> Option<Vec<u8>> {
    let mut bytes = vec![0; 20];
    bytes[0] = 20; // DROPFILES.pFiles
    bytes[16] = 1; // fWide
    for unit in path {
        if unit == 0 {
            return None;
        }
        bytes.extend(unit.to_le_bytes());
    }
    if bytes.len() == 20 {
        return None;
    }
    bytes.extend([0; 4]);
    Some(bytes)
}
#[test]
fn shell_file_list() {
    let data = drop_files("屏".encode_utf16()).unwrap();
    assert_eq!(data[0], 20);
    assert_eq!(data[16], 1);
    assert_eq!(&data[20..], &[0x4f, 0x5c, 0, 0, 0, 0]);
    assert!(drop_files("a\0b".encode_utf16()).is_none());
}

#[derive(Default)]
pub(crate) struct Timeline {
    paused: Option<i64>,
    skipped: i64,
}
impl Timeline {
    pub fn set(&mut self, now: i64, pause: bool) {
        if pause {
            self.paused.get_or_insert(now);
        } else if let Some(start) = self.paused.take() {
            self.skipped += now - start;
        }
    }
    pub fn at(&self, now: i64) -> i64 {
        self.paused.unwrap_or(now) - self.skipped
    }
}
#[test]
fn pause_does_not_advance_pts() {
    let mut t = Timeline::default();
    t.set(10, true);
    t.set(15, true);
    assert_eq!(t.at(30), 10);
    t.set(40, false);
    assert_eq!(t.at(41), 11);
    t.set(42, true);
    assert_eq!(t.at(100), 12);
}

// Closing the channel also wakes a paused recorder. Join before reporting the file ready.
pub(crate) fn shutdown<T>(
    control: &mut Option<std::sync::mpsc::Sender<bool>>,
    worker: &mut Option<std::thread::JoinHandle<T>>,
) -> Option<std::thread::Result<T>> {
    control.take();
    worker.take().map(std::thread::JoinHandle::join)
}

#[test]
fn stop_wakes_paused_worker_and_joins_once() {
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(true).unwrap();
    let mut worker = Some(std::thread::spawn(move || {
        assert!(rx.recv().unwrap());
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
        42
    }));
    let mut control = Some(tx);
    assert_eq!(shutdown(&mut control, &mut worker).unwrap().unwrap(), 42);
    assert!(shutdown(&mut control, &mut worker).is_none());
}

// Queue starts at the first uncommitted stereo sample. Absolute packet times
// preserve holes after discontinuities and trim late/overlapping packets.
pub(super) fn append_packet(
    queue: &mut std::collections::VecDeque<i16>,
    written: i64,
    packet: i64,
    frames: usize,
    data: Option<&[i16]>,
) {
    let offset = packet - written;
    let skip = (queue.len() as i64 / 2 - offset).max(0) as usize;
    if skip >= frames || offset > 48000 * 60 {
        return;
    }
    if offset > 0 {
        queue.resize(queue.len().max(offset as usize * 2), 0);
    }
    if let Some(samples) = data {
        queue.extend(&samples[skip * 2..]);
    } else {
        queue.resize(queue.len() + (frames - skip) * 2, 0);
    }
}
#[test]
fn packets_preserve_gaps_and_trim_before_resume() {
    let mut q = std::collections::VecDeque::new();
    append_packet(&mut q, 100, 99, 2, Some(&[1, 1, 2, 2]));
    append_packet(&mut q, 100, 102, 1, Some(&[3, 3]));
    assert_eq!(q, [2, 2, 0, 0, 3, 3]);
    q.clear();
    append_packet(&mut q, 103, 100, 2, Some(&[4; 4]));
    append_packet(&mut q, 103, 103, 1, Some(&[5, 5]));
    assert_eq!(q, [5, 5]);
}
