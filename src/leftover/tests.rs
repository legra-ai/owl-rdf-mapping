use rdf_structural_model::{BlankNodeId, LanguageTag, Literal, Subject, Term, Triple};

use super::TripleIdentity;
use super::encoded::EncodedTriple;
use super::rows::RowLog;
use super::spilled::{LeftoverRow, RowRef};
use super::window::Window;
use crate::Row;
use crate::encode::iri;

fn blank(label: &str) -> BlankNodeId {
    BlankNodeId::try_new(iri("urn:test:", "scope"), label.to_owned()).expect("blank node")
}

fn triples() -> Vec<Triple> {
    let predicate = iri("http://example.org/", "p");
    let subject = Subject::Iri(iri("http://example.org/", "s"));
    vec![
        Triple::new(
            subject.clone(),
            predicate.clone(),
            Term::Iri(iri("http://example.org/", "o")),
        ),
        Triple::new(
            Subject::BlankNode(blank("b")),
            predicate.clone(),
            Term::BlankNode(blank("c")),
        ),
        Triple::new(
            subject.clone(),
            predicate.clone(),
            Term::Literal(Literal::string("plain \u{e9}")),
        ),
        Triple::new(
            subject.clone(),
            predicate.clone(),
            Term::Literal(Literal::language_tagged(
                "tagged",
                LanguageTag::try_new("en-GB".to_owned()).expect("language tag"),
            )),
        ),
        Triple::new(
            subject,
            predicate,
            Term::Literal(
                Literal::typed("1", iri("http://www.w3.org/2001/XMLSchema#", "integer"))
                    .expect("typed literal"),
            ),
        ),
    ]
}

#[test]
fn an_encoded_triple_decodes_to_itself() {
    let mut encoded = EncodedTriple::default();
    for triple in triples() {
        encoded.encode(&Row::of(&triple)).expect("encode");
        assert_eq!(
            EncodedTriple::decode(encoded.as_bytes()).expect("decode"),
            triple
        );
    }
}

#[test]
fn trailing_bytes_are_a_decode_error() {
    let mut encoded = EncodedTriple::default();
    encoded.encode(&Row::of(&triples()[0])).expect("encode");
    let mut bytes = encoded.as_bytes().to_vec();
    bytes.push(0);
    assert!(EncodedTriple::decode(&bytes).is_err());
    assert!(EncodedTriple::decode(&bytes[..bytes.len() - 3]).is_err());
}

/// The identity digests the encoding, whether it is streamed into the
/// hasher or encoded first; different triples differ.
#[test]
fn identities_follow_the_encoding() {
    let mut encoded = EncodedTriple::default();
    // bounded: five fixture triples.
    let mut seen = Vec::new();
    for triple in triples() {
        let row = Row::of(&triple);
        encoded.encode(&row).expect("encode");
        let identity = TripleIdentity::of(&row).expect("identity");
        assert_eq!(identity, TripleIdentity::of_encoded(&encoded));
        assert!(!seen.contains(&identity));
        seen.push(identity);
    }
}

/// Frames are read back by offset, across the write buffer's boundary and
/// while the newest frames are still unwritten.
#[tokio::test]
async fn the_row_log_reads_back_what_it_appended() {
    let directory = tempfile::tempdir().expect("tempdir");
    let mut log = RowLog::new(directory.path().to_path_buf());
    // bounded: 300 fixture frames.
    let mut frames = Vec::new();
    for at in 0..300_u32 {
        let frame = vec![(at % 251) as u8; 1 + (at as usize * 37) % 1500];
        let offset = log.append(&frame).await.expect("append");
        frames.push((offset, frame));
    }
    for (offset, frame) in frames.iter().rev() {
        let read = log.read(*offset, frame.len() as u32).await.expect("read");
        assert_eq!(&read, frame);
    }
    let offset = log.append(b"after reading").await.expect("append");
    assert_eq!(log.read(offset, 13).await.expect("read"), b"after reading");
    let (first, frame) = &frames[0];
    assert_eq!(
        &log.read(*first, frame.len() as u32).await.expect("read"),
        frame
    );
}

fn held(triple: &Triple, offset: u64) -> LeftoverRow {
    let row = Row::shared(triple.clone());
    let identity = TripleIdentity::of(&row).expect("identity");
    LeftoverRow {
        reference: RowRef::new(identity, offset, 100),
        row,
    }
}

/// A window serves its rows in order, skips the ones marked while they
/// wait, and counts the bytes it holds.
#[test]
fn a_window_skips_rows_marked_while_they_wait() {
    let triples = triples();
    let mut window = Window::default();
    for (offset, triple) in triples.iter().enumerate() {
        let row = held(triple, offset as u64);
        assert!(window.fits(&row.reference, 5 * 356));
        window.admit(row);
    }
    assert_eq!(window.bytes(), 5 * 356);
    assert!(!window.fits(&held(&triples[0], 9).reference, 5 * 356));
    for marked in [1, 3] {
        window.mark(TripleIdentity::of(&Row::of(&triples[marked])).expect("identity"));
    }
    for expected in [0, 2, 4] {
        let row = window.next_unmarked().expect("an unmarked row");
        assert_eq!(row.row.to_triple(), triples[expected]);
    }
    assert!(window.next_unmarked().is_none());
    assert!(window.is_empty());
    assert_eq!(window.bytes(), 0);
}
