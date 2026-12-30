//! The row log: what it gives back, and what it refuses.
use std::future::Future;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::task::{Context, Poll, Waker};

use sort_governor::SorterError;
use tempfile::TempDir;

use crate::leftover::rows::RowLog;

const PIECE: usize = RowLog::PIECE;

fn log() -> (TempDir, RowLog) {
    let directory = tempfile::tempdir().expect("tempdir");
    let log = RowLog::new(directory.path().to_path_buf());
    (directory, log)
}

/// The files below `directory`.
fn files(directory: &Path) -> Vec<PathBuf> {
    // bounded: the scratch of one test.
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory).expect("read directory") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            files.extend(self::files(&path));
        } else {
            files.push(path);
        }
    }
    files
}

fn file(directory: &TempDir) -> PathBuf {
    let mut files = files(directory.path());
    assert_eq!(files.len(), 1, "{files:?}");
    files.remove(0)
}

/// A log of `pieces` full pieces, piece `n` filled with the byte `n + 1`,
/// and the part of the file each piece takes.
async fn pieces(pieces: u8) -> (TempDir, RowLog, Vec<Range<usize>>) {
    let (directory, mut log) = log();
    // bounded: one range per piece of one test.
    let mut parts = Vec::new();
    let mut start = 0;
    for piece in 0..pieces {
        log.append(&vec![piece + 1; PIECE]).await.expect("append");
        let end = std::fs::metadata(file(&directory)).expect("file").len() as usize;
        parts.push(start..end);
        start = end;
    }
    (directory, log, parts)
}

async fn read_piece(log: &mut RowLog, piece: u64) -> Result<Vec<u8>, SorterError> {
    log.read(piece * PIECE as u64, PIECE as u32).await
}

/// Reading `piece` ends in an error, and in the same one when asked again.
async fn assert_changed(log: &mut RowLog, piece: u64) {
    for _ in 0..2 {
        let read = read_piece(log, piece).await.map(|bytes| bytes[0]);
        assert!(
            matches!(read, Err(SorterError::FileChanged(_))),
            "piece {piece}: {read:?}"
        );
    }
}

/// Rows are read back by offset in any order, across the pieces of the
/// file and while the newest rows are still in memory.
#[tokio::test]
async fn rows_are_read_back_by_offset() {
    let (directory, mut log) = log();
    // bounded: 1,500 fixture rows, about four pieces.
    let mut rows = Vec::new();
    for at in 0..1500_u32 {
        let row = vec![(at % 251) as u8; 1 + (at as usize * 37) % 1500];
        rows.push((log.append(&row).await.expect("append"), row));
    }
    assert!(std::fs::metadata(file(&directory)).expect("file").len() > 3 * PIECE as u64);
    for (offset, row) in rows.iter().rev().step_by(97).chain(&rows) {
        let read = log.read(*offset, row.len() as u32).await.expect("read");
        assert_eq!(&read, row);
    }
    let offset = log.append(b"after reading").await.expect("append");
    assert_eq!(log.read(offset, 13).await.expect("read"), b"after reading");
    let (first, row) = &rows[0];
    let read = log.read(*first, row.len() as u32).await.expect("read");
    assert_eq!(&read, row);
}

/// The buffer of the rows never outgrows a piece, whatever the lengths of
/// the rows make it grow by, so that a piece fits in the memory of the log.
#[tokio::test]
async fn rows_of_any_length_fit_in_the_memory_of_the_log() {
    for length in [1, 127, 130, 255, 1000, 70_000] {
        let (_directory, mut log) = log();
        let row = vec![5; length];
        let mut end = 0;
        while end <= PIECE {
            let offset = log.append(&row).await;
            let offset = offset.unwrap_or_else(|error| panic!("rows of {length}: {error}"));
            end = offset as usize + length;
        }
        assert_eq!(log.read(0, 1).await.expect("read"), [5]);
    }
}

/// The log can grow after it was read: pieces written later are read too,
/// also through the reader opened before, whether or not it had reached
/// the end of the file by then.
#[tokio::test]
async fn rows_appended_after_reading_are_read() {
    for reached in 0..3 {
        let (_directory, mut log, _) = pieces(3).await;
        assert_eq!(
            read_piece(&mut log, reached).await.expect("read")[0],
            reached as u8 + 1
        );
        // The next row begins in memory and ends in the file.
        log.append(&vec![4; PIECE / 2]).await.expect("append");
        assert_eq!(log.read(3 * PIECE as u64, 1).await.expect("read"), [4]);
        log.append(&vec![4; PIECE / 2]).await.expect("append");
        log.append(&vec![5; PIECE]).await.expect("append");
        for piece in [4, 3, 0, 1, 2, 3, 4] {
            let read = read_piece(&mut log, piece).await.expect("read");
            assert!(read == vec![piece as u8 + 1; PIECE], "piece {piece}");
        }
    }
}

/// A row longer than a piece continues in the next ones.
#[tokio::test]
async fn a_row_may_span_pieces() {
    let (_directory, mut log) = log();
    let row: Vec<u8> = (0..PIECE * 3 + 5).map(|at| (at % 253) as u8).collect();
    log.append(b"before").await.expect("append");
    let offset = log.append(&row).await.expect("append");
    let after = log.append(b"after").await.expect("append");
    assert_eq!(log.read(after, 5).await.expect("read"), b"after");
    let read = log.read(offset, row.len() as u32).await.expect("read");
    assert!(read == row);
}

/// A log that never filled a piece has no file.
#[tokio::test]
async fn a_short_log_stays_in_memory() {
    let (directory, mut log) = log();
    let offset = log.append(&vec![7; PIECE - 1]).await.expect("append");
    assert_eq!(log.read(offset, 1).await.expect("read"), [7]);
    assert!(files(directory.path()).is_empty());
    log.close().await.expect("close");
}

/// Bytes past the end of the log were never appended.
#[tokio::test]
async fn reading_past_the_end_is_an_error() {
    let (_directory, mut log, _) = pieces(1).await;
    log.append(b"tail").await.expect("append");
    let read = log.read(PIECE as u64, 5).await;
    assert!(matches!(read, Err(SorterError::Decode(_))), "{read:?}");
    let read = log.read(3 * PIECE as u64, 1).await;
    assert!(matches!(read, Err(SorterError::Decode(_))), "{read:?}");
}

/// The file holds none of the text of the rows, and only its owner may
/// open the directory it is in.
#[tokio::test]
async fn the_file_does_not_show_the_rows() {
    let (directory, mut log) = log();
    let text = b"http://example.org/a-name-to-look-for ";
    let row = text.repeat(PIECE / text.len() + 1);
    log.append(&row).await.expect("append");
    let path = file(&directory);
    let held = std::fs::read(&path).expect("file");
    assert!(held.len() > PIECE);
    let shown = held.windows(8).any(|bytes| bytes == &text[..8]);
    assert!(!shown, "the text of a row is in the file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let parent = std::fs::metadata(path.parent().expect("parent")).expect("directory");
        assert_eq!(parent.permissions().mode() & 0o777, 0o700);
    }
}

/// Closing removes the file and its directory before it returns; the
/// closed log refuses further use.
#[tokio::test]
async fn closing_removes_the_file() {
    let (directory, mut log, _) = pieces(2).await;
    read_piece(&mut log, 0).await.expect("read");
    log.close().await.expect("close");
    let left = std::fs::read_dir(directory.path()).expect("directory");
    assert_eq!(left.count(), 0);
    log.close().await.expect("close again");
    let appended = log.append(b"row").await;
    assert!(matches!(appended, Err(SorterError::SessionFailed)));
    let read = log.read(0, 1).await;
    assert!(matches!(read, Err(SorterError::SessionFailed)));
}

/// A changed byte, wherever it is in a piece, is an error for that piece.
#[tokio::test]
async fn a_changed_piece_is_an_error() {
    let (directory, mut log, parts) = pieces(3).await;
    let path = file(&directory);
    let written = std::fs::read(&path).expect("file");
    let part = parts[1].clone();
    for at in [part.start, part.start + part.len() / 2, part.end - 1] {
        let mut changed = written.clone();
        changed[at] ^= 1;
        std::fs::write(&path, changed).expect("change");
        assert_eq!(read_piece(&mut log, 0).await.expect("read")[0], 1);
        assert_changed(&mut log, 1).await;
        // The piece behind it is not reached by passing over it.
        assert_changed(&mut log, 2).await;
    }
    std::fs::write(&path, written).expect("restore");
    assert_eq!(read_piece(&mut log, 2).await.expect("read")[0], 3);
}

/// A shorter file is an error, also when it ends where a piece ends.
#[tokio::test]
async fn a_shortened_file_is_an_error() {
    let (directory, mut log, parts) = pieces(3).await;
    let path = file(&directory);
    let written = std::fs::read(&path).expect("file");
    for end in [parts[2].end - 1, parts[2].start + 10, parts[2].start] {
        std::fs::write(&path, &written[..end]).expect("shorten");
        assert_eq!(read_piece(&mut log, 1).await.expect("read")[0], 2);
        assert_changed(&mut log, 2).await;
    }
}

/// Two pieces that changed places are an error, though each is whole.
#[tokio::test]
async fn swapped_pieces_are_an_error() {
    let (directory, mut log, parts) = pieces(4).await;
    let path = file(&directory);
    let written = std::fs::read(&path).expect("file");
    let (one, two) = (parts[1].clone(), parts[2].clone());
    assert_eq!(one.len(), two.len());
    let mut swapped = written.clone();
    swapped[one.clone()].copy_from_slice(&written[two.clone()]);
    swapped[two].copy_from_slice(&written[one]);
    std::fs::write(&path, swapped).expect("swap");
    assert_changed(&mut log, 1).await;
    assert_changed(&mut log, 2).await;
}

/// A piece taken out of the middle, or repeated, is an error.
#[tokio::test]
async fn a_missing_or_repeated_piece_is_an_error() {
    let (directory, mut log, parts) = pieces(4).await;
    let path = file(&directory);
    let written = std::fs::read(&path).expect("file");
    let missing = [&written[..parts[1].start], &written[parts[2].start..]].concat();
    std::fs::write(&path, missing).expect("take out");
    assert_changed(&mut log, 1).await;
    let repeated = [&written[..parts[1].end], &written[parts[1].start..]].concat();
    std::fs::write(&path, repeated).expect("repeat");
    assert_eq!(read_piece(&mut log, 1).await.expect("read")[0], 2);
    assert_changed(&mut log, 2).await;
}

/// The file of another log is an error: each file has a key of its own.
#[tokio::test]
async fn the_file_of_another_log_is_an_error() {
    let (directory, mut log, _) = pieces(2).await;
    let (other, _other_log, _) = pieces(2).await;
    std::fs::copy(file(&other), file(&directory)).expect("replace");
    assert_changed(&mut log, 0).await;
}

/// A file that is gone is an error.
#[tokio::test]
async fn a_removed_file_is_an_error() {
    let (directory, mut log, _) = pieces(2).await;
    std::fs::remove_file(file(&directory)).expect("remove");
    let read = read_piece(&mut log, 0).await.map(|bytes| bytes[0]);
    assert!(
        matches!(read, Err(SorterError::Io(_) | SorterError::FileChanged(_))),
        "{read:?}"
    );
}

/// Poll `future` once, then drop it.
fn cancel<F: Future>(future: F) {
    let mut future = std::pin::pin!(future);
    let polled = future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()));
    assert!(matches!(polled, Poll::Pending), "nothing was cancelled");
}

async fn assert_dead(log: &mut RowLog) {
    // The next row would fit in memory, and is refused all the same.
    let appended = log.append(b"row").await;
    assert!(matches!(appended, Err(SorterError::SessionFailed)));
    for offset in [0, PIECE as u64] {
        let read = log.read(offset, 1).await;
        assert!(matches!(read, Err(SorterError::SessionFailed)), "{read:?}");
    }
}

/// A cancelled append ends the log, at its first piece and at a later one:
/// nothing is written after it and nothing is read.
#[tokio::test]
async fn a_cancelled_append_ends_the_log() {
    for whole in 0..2 {
        let (directory, mut log, _) = pieces(whole).await;
        cancel(log.append(&vec![9; PIECE]));
        assert_dead(&mut log).await;
        log.close().await.expect("close");
        assert!(files(directory.path()).is_empty());
    }
}

/// So does a failed one: here the directory of the log cannot be made.
#[tokio::test]
async fn a_failed_append_ends_the_log() {
    let directory = tempfile::tempdir().expect("tempdir");
    let taken = directory.path().join("taken");
    std::fs::write(&taken, b"a file").expect("file");
    let mut log = RowLog::new(taken);
    let appended = log.append(&vec![1; PIECE]).await;
    assert!(matches!(appended, Err(SorterError::Io(_))), "{appended:?}");
    assert_dead(&mut log).await;
}

/// A cancelled read leaves the log readable, at the right place.
#[tokio::test]
async fn a_cancelled_read_can_be_repeated() {
    let (_directory, mut log, _) = pieces(4).await;
    cancel(read_piece(&mut log, 3));
    assert_eq!(read_piece(&mut log, 2).await.expect("read")[0], 3);
    cancel(read_piece(&mut log, 1));
    for piece in 0..4 {
        let read = read_piece(&mut log, piece).await.expect("read");
        assert!(read == vec![piece as u8 + 1; PIECE]);
    }
}
