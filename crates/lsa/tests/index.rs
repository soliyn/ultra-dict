//! Reading an archive's index, from archives built byte by byte here. The
//! audio after the index is the Ogg stream of `tests/fixtures/tones.lsa`,
//! 18,500 samples long; reading the index never decodes it.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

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

/// The fixture's Ogg stream.
static STREAM: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tones.lsa")).unwrap();
    let start = bytes.windows(4).position(|w| w == b"OggS").unwrap();
    bytes[start..].to_vec()
});

/// The number of samples in [`STREAM`].
const STREAM_SAMPLES: u32 = 18_500;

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
    let archive = open(&archive(5, &records, &STREAM)).unwrap();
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
    let archive = open(&archive(3, &records, &STREAM)).unwrap();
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
    let archive = open(&archive(0, &[], &STREAM)).unwrap();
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
    let mut bytes = archive(2, &two_records(), &STREAM);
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
    assert!(open(&archive(3, &two_records(), &STREAM)).is_err());
}

#[test]
fn an_absurd_count_is_refused_before_anything_is_allocated() {
    assert!(refusal(&archive(u32::MAX, &two_records(), &STREAM)).contains("more than the file can hold"));
}

#[test]
fn a_record_without_its_markers_is_refused() {
    // "a.wav" CR LF is 14 bytes; the marker follows.
    let mut no_marker = record("a.wav", Marker::Short, None, 10);
    no_marker[14] = 0x01;
    assert!(refusal(&archive(1, &[no_marker], &STREAM)).contains("no marker"));
    // The start's own `FF` follows the marker and the start.
    let mut second = record("b.wav", Marker::Short, Some(10), 10);
    second[15 + 4] = 0x00;
    let records = [record("a.wav", Marker::Short, None, 10), second];
    assert!(refusal(&archive(2, &records, &STREAM)).contains("no marker"));
}

#[test]
fn a_name_not_ended_by_a_line_break_is_refused() {
    let mut bytes = record("a.wav", Marker::Short, None, 10);
    bytes[12] = b'x';
    assert!(refusal(&archive(1, &[bytes], &STREAM)).contains("line break"));
}

#[test]
fn an_overlong_name_is_refused() {
    let name = "x".repeat(5000);
    let records = [record(&name, Marker::Short, None, 10)];
    assert!(refusal(&archive(1, &records, &STREAM)).contains("longer than"));
}

#[test]
fn a_sound_past_the_last_addressable_sample_is_refused() {
    let records = [
        record("a.wav", Marker::Short, None, 10),
        record("b.wav", Marker::Short, Some(u32::MAX - 5), 10),
    ];
    assert!(refusal(&archive(2, &records, &STREAM)).contains("past the last sample"));
}

// The stream's length -----------------------------------------------------

#[test]
fn sounds_past_the_end_of_the_stream_are_left_out() {
    let records = [
        record("a.wav", Marker::Short, None, 100),
        record("to the end.wav", Marker::Short, Some(STREAM_SAMPLES - 50), 50),
        record("empty at the end.wav", Marker::Short, Some(STREAM_SAMPLES), 0),
        record("one too many.wav", Marker::Short, Some(STREAM_SAMPLES - 50), 51),
        record("after the end.wav", Marker::Short, Some(STREAM_SAMPLES + 1), 0),
        record("far past.wav", Marker::Short, Some(4_000_000_000), 10),
        record("b.wav", Marker::Short, Some(100), 100),
    ];
    let archive = open(&archive(7, &records, &STREAM)).unwrap();
    assert_eq!(
        summary(&archive),
        [
            ("a.wav", 0, 100),
            ("to the end.wav", STREAM_SAMPLES - 50, 50),
            ("empty at the end.wav", STREAM_SAMPLES, 0),
            ("b.wav", 100, 100),
        ]
    );
    // The ones kept are still found by their records.
    let b = archive.entries().last().unwrap();
    assert_eq!(archive.entry_at(b.record), Some(b));
}

#[test]
fn the_stream_s_length_is_its_last_whole_page_s() {
    let records = [record("all.wav", Marker::Short, None, STREAM_SAMPLES), record("start.wav", Marker::Short, Some(0), 10)];

    // The last page cut short: the page before it gives the length.
    let mut stream = STREAM.clone();
    let last = stream.windows(4).rposition(|w| w == b"OggS").unwrap();
    stream.truncate(last + 40);
    let cut = open(&archive(2, &records, &stream)).unwrap();
    assert_eq!(summary(&cut), [("start.wav", 0, 10)]);

    // A page whose checksum fails is no page.
    let mut stream = STREAM.clone();
    *stream.last_mut().unwrap() ^= 0x5A;
    let damaged = open(&archive(2, &records, &stream)).unwrap();
    assert_eq!(summary(&damaged), [("start.wav", 0, 10)]);

    // The whole stream: both.
    assert_eq!(open(&archive(2, &records, &STREAM)).unwrap().entries().len(), 2);
}
