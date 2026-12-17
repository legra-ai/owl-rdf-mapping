use super::ConsumedMarks;
use crate::index::EntryOrdinal;

/// Bits far past the page cache: every page is evicted and read back.
const COUNT: u64 = 40 * (64 << 10) * 8 + 5;

async fn exercise(marks: &mut ConsumedMarks) {
    for position in (0..COUNT).step_by(9_973) {
        marks.mark(EntryOrdinal::new(position)).await.expect("mark");
    }
    marks
        .mark(EntryOrdinal::new(COUNT - 1))
        .await
        .expect("last");
    for position in (0..COUNT).step_by(4_999) {
        let expected = position % 9_973 == 0;
        assert_eq!(
            marks
                .is_marked(EntryOrdinal::new(position))
                .await
                .expect("read"),
            expected,
            "{position}"
        );
    }
    assert!(
        marks
            .is_marked(EntryOrdinal::new(COUNT - 1))
            .await
            .expect("last")
    );
    assert!(marks.mark(EntryOrdinal::new(COUNT)).await.is_err());
    assert_unmarked_walk(marks).await;
}

/// Mark a whole run crossing word and page boundaries and walk the gaps.
async fn assert_unmarked_walk(marks: &mut ConsumedMarks) {
    let page_bits = (64 << 10) * 8;
    let (start, end) = (page_bits - 70, 2 * page_bits + 3);
    for position in start..end {
        marks.mark(EntryOrdinal::new(position)).await.expect("mark");
    }
    let found = marks.next_unmarked(start, COUNT).await.expect("walk");
    assert_eq!(found.map(EntryOrdinal::get), Some(end));
    let none = marks.next_unmarked(start + 1, end).await.expect("walk");
    assert_eq!(none, None);
    let first = marks.next_unmarked(1, 9_973).await.expect("walk");
    assert_eq!(first.map(EntryOrdinal::get), Some(1));
    let after = marks.next_unmarked(9_973, 9_974).await.expect("walk");
    assert_eq!(after, None, "9_973 is marked");
    assert!(marks.next_unmarked(0, COUNT + 1).await.is_err());
}

#[tokio::test]
async fn spilled_marks_survive_page_eviction_and_leave_no_file() {
    let directory = tempfile::tempdir().expect("tempdir");
    let mut marks = ConsumedMarks::open(COUNT, Some(directory.path()))
        .await
        .expect("open");
    exercise(&mut marks).await;
    let left = std::fs::read_dir(directory.path()).expect("dir").count();
    assert_eq!(left, 0, "the spill file is unlinked");
}

#[tokio::test]
async fn memory_marks_match_spilled_marks() {
    let mut marks = ConsumedMarks::open(COUNT, None).await.expect("open");
    exercise(&mut marks).await;
}
