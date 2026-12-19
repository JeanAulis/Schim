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
