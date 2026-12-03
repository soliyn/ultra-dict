//! Reading an archive's index, from archives built byte by byte here. The
//! audio after the index is only its `OggS` signature: reading the index
//! never decodes.

use std::path::PathBuf;

use lsa::{Archive, Entry, Error};

/// The 9-byte signature: UTF-16LE `L9SA`, then `FF`.
fn signature() -> Vec<u8> {
    vec![b'L', 0, b'9', 0, b'S', 0, b'A', 0, 0xFF]
}

/// How a record separates the name from the numbers.
#[derive(Clone, Copy)]
enum Marker {
    /// `FF`
    Short,
    /// `00 FF`
    Long,
}

/// One record: the name in UTF-16LE ended by CR LF, the marker, the start
/// (`FF`-terminated, absent for the first record) and the length.
fn record(name: &str, marker: Marker, start: Option<u32>, length: u32) -> Vec<u8> {
    let mut bytes: Vec<u8> = name.encode_utf16().chain([0x0D, 0x0A]).flat_map(u16::to_le_bytes).collect();
    match marker {
        Marker::Short => bytes.push(0xFF),
        Marker::Long => bytes.extend([0x00, 0xFF]),
    }
    if let Some(start) = start {
        bytes.extend(start.to_le_bytes());
        bytes.push(0xFF);
    }
    bytes.extend(length.to_le_bytes());
    bytes
}

/// An archive of `records` (`count` of them declared), then `tail`.
fn archive(count: u32, records: &[Vec<u8>], tail: &[u8]) -> Vec<u8> {
    let mut bytes = signature();
    bytes.extend(count.to_le_bytes());
    for record in records {
        bytes.extend(record);
    }
    bytes.extend(tail);
    bytes
}

struct Written {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

fn write(bytes: &[u8]) -> Written {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.lsa");
    std::fs::write(&path, bytes).unwrap();
    Written { _dir: dir, path }
}

fn open(bytes: &[u8]) -> Result<Archive, Error> {
    let file = write(bytes);
    Archive::open(&file.path)
}

fn summary(archive: &Archive) -> Vec<(&str, u32, u32)> {
    archive.entries().iter().map(|e: &Entry| (e.name.as_str(), e.start, e.length)).collect()
}

const OGG: &[u8] = b"OggS\0\x02rest of the stream";

#[test]
fn records_are_read_in_file_order_with_either_marker() {
    let records = [
        record("first.wav", Marker::Long, None, 100),
        record("second.wav", Marker::Short, Some(100), 50),
        // 500 samples of padding before it, as some archives have.
        record("gap after.wav", Marker::Long, Some(650), 30),
        record("empty.wav", Marker::Short, Some(680), 0),
        record("café — ünïcode.wav", Marker::Short, Some(680), 7),
    ];
    let archive = open(&archive(5, &records, OGG)).unwrap();
    assert_eq!(
        summary(&archive),
        [
            ("first.wav", 0, 100),
            ("second.wav", 100, 50),
            ("gap after.wav", 650, 30),
            ("empty.wav", 680, 0),
            ("café — ünïcode.wav", 680, 7),
        ]
    );
}

#[test]
fn each_entry_is_known_by_the_byte_offset_of_its_record() {
    let records = [
        record("a.wav", Marker::Short, None, 10),
        record("b.wav", Marker::Short, Some(10), 10),
        record("c.wav", Marker::Long, Some(20), 10),
    ];
    let archive = open(&archive(3, &records, OGG)).unwrap();
    let offsets: Vec<u64> = archive.entries().iter().map(|e| e.record).collect();
    let first = 13;
    let second = first + records[0].len() as u64;
    let third = second + records[1].len() as u64;
    assert_eq!(offsets, [first, second, third]);
    assert_eq!(archive.entry_at(second).map(|e| e.name.as_str()), Some("b.wav"));
    assert_eq!(archive.entry_at(second + 1).map(|e| e.name.as_str()), None);
}

#[test]
fn an_empty_archive_has_no_entries() {
    let archive = open(&archive(0, &[], OGG)).unwrap();
    assert!(archive.entries().is_empty());
}

// Refusals ------------------------------------------------------------------

fn refusal(bytes: &[u8]) -> String {
    match open(bytes) {
        Err(Error::Corrupt(why)) => why,
        Err(other) => panic!("not a Corrupt error: {other:?}"),
        Ok(archive) => panic!("opened: {:?}", summary(&archive)),
    }
}

fn two_records() -> [Vec<u8>; 2] {
    [record("a.wav", Marker::Long, None, 10), record("b.wav", Marker::Short, Some(10), 10)]
}

#[test]
fn a_file_without_the_signature_is_refused() {
    let mut bytes = archive(2, &two_records(), OGG);
    bytes[2] = b'8';
    assert!(refusal(&bytes).contains("not a Lingvo sound archive"));
    assert!(refusal(b"L\09").contains("not a Lingvo sound archive"), "shorter than the signature");
    assert!(refusal(b"").contains("not a Lingvo sound archive"));
}

#[test]
fn an_index_cut_short_is_refused() {
    let whole = archive(2, &two_records(), &[]);
    for len in [9, 12, 13 + two_records()[0].len() + 3, whole.len() - 1] {
        assert!(refusal(&whole[..len]).contains("cut short"), "{len}");
    }
    // Too short for even one record more: refused on the count.
    assert!(refusal(&whole[..14]).contains("more than the file can hold"));
}

#[test]
fn an_index_without_an_ogg_stream_after_it_is_refused() {
    assert!(refusal(&archive(2, &two_records(), b"RIFF....")).contains("no Ogg stream"));
    assert!(refusal(&archive(2, &two_records(), b"Og")).contains("no Ogg stream"));
    assert!(refusal(&archive(2, &two_records(), b"")).contains("no Ogg stream"));
    // One more record declared than written: the stream is read as a record.
    assert!(open(&archive(3, &two_records(), OGG)).is_err());
}

#[test]
fn an_absurd_count_is_refused_before_anything_is_allocated() {
    assert!(refusal(&archive(u32::MAX, &two_records(), OGG)).contains("more than the file can hold"));
}

#[test]
fn a_record_without_its_markers_is_refused() {
    // "a.wav" CR LF is 14 bytes; the marker follows.
    let mut no_marker = record("a.wav", Marker::Short, None, 10);
    no_marker[14] = 0x01;
    assert!(refusal(&archive(1, &[no_marker], OGG)).contains("no marker"));
    // The start's own `FF` follows the marker and the start.
    let mut second = record("b.wav", Marker::Short, Some(10), 10);
    second[15 + 4] = 0x00;
    let records = [record("a.wav", Marker::Short, None, 10), second];
    assert!(refusal(&archive(2, &records, OGG)).contains("no marker"));
}

#[test]
fn a_name_not_ended_by_a_line_break_is_refused() {
    let mut bytes = record("a.wav", Marker::Short, None, 10);
    bytes[12] = b'x';
    assert!(refusal(&archive(1, &[bytes], OGG)).contains("line break"));
}

#[test]
fn an_overlong_name_is_refused() {
    let name = "x".repeat(5000);
    let records = [record(&name, Marker::Short, None, 10)];
    assert!(refusal(&archive(1, &records, OGG)).contains("longer than"));
}

#[test]
fn a_sound_past_the_last_addressable_sample_is_refused() {
    let records = [
        record("a.wav", Marker::Short, None, 10),
        record("b.wav", Marker::Short, Some(u32::MAX - 5), 10),
    ];
    assert!(refusal(&archive(2, &records, OGG)).contains("past the last sample"));
}
