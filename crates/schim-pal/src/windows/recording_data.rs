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
