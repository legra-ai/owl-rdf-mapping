//! The term encoding of an in-memory index image.
//!
//! Each term is a tag byte and its parts; a text part is its length (u32
//! little-endian) and UTF-8 bytes. A literal's datatype and a blank node's
//! scope recur across a table, so a reader parses each distinct one once
//! and clones it afterwards.
use iri_rfc3987::Iri;
use rdf_structural_model::{
    BaseDirection, BlankNodeId, GraphName, LanguageTag, Literal, LiteralFacets, LiteralMetadata,
    Subject, Term, Triple,
};

use crate::index::IndexCodecError;

const IRI: u8 = 0;
const BLANK_NODE: u8 = 1;
const LITERAL: u8 = 2;
const TRIPLE: u8 = 3;
const DEFAULT_GRAPH: u8 = 4;

const PLAIN: u8 = 0;
const LANGUAGE: u8 = 1;
const LEFT_TO_RIGHT: u8 = 2;
const RIGHT_TO_LEFT: u8 = 3;

/// How many recurring IRIs a reader keeps parsed.
const RECURRING_IRIS: usize = 8;

/// A term stored in an index image.
pub(super) trait ImageTerm: Sized {
    /// Append the encoding of this term.
    fn put(&self, out: &mut TermWriter);

    /// Read one term.
    fn take(reader: &mut TermReader<'_>) -> Result<Self, IndexCodecError>;
}

/// Appends term encodings to an image.
pub(super) struct TermWriter<'a> {
    bytes: &'a mut Vec<u8>,
}

impl<'a> TermWriter<'a> {
    pub(super) fn new(bytes: &'a mut Vec<u8>) -> Self {
        Self { bytes }
    }

    fn tag(&mut self, tag: u8) {
        self.bytes.push(tag);
    }

    fn text(&mut self, text: &str) {
        // In range: an image is refused past 4 GiB of terms when its table
        // length is written.
        self.bytes
            .extend_from_slice(&(text.len() as u32).to_le_bytes());
        self.bytes.extend_from_slice(text.as_bytes());
    }

    fn iri(&mut self, iri: &Iri<String>) {
        self.text(iri.as_str());
    }

    fn blank_node(&mut self, node: &BlankNodeId) {
        self.iri(node.scope());
        self.text(node.label());
    }
}

/// Reads term encodings from a checked image.
pub(super) struct TermReader<'a> {
    bytes: &'a [u8],
    // bounded: at most RECURRING_IRIS parsed IRIs.
    recurring: Vec<Iri<String>>,
    next_slot: usize,
}

impl<'a> TermReader<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            recurring: Vec::new(),
            next_slot: 0,
        }
    }

    /// The bytes after the terms read.
    pub(super) fn rest(&self) -> &'a [u8] {
        self.bytes
    }

    fn corrupt(what: &str) -> IndexCodecError {
        IndexCodecError::Decode(format!("memory index image: {what}"))
    }

    fn byte(&mut self) -> Result<u8, IndexCodecError> {
        let (first, rest) = self
            .bytes
            .split_first()
            .ok_or_else(|| Self::corrupt("truncated term"))?;
        self.bytes = rest;
        Ok(*first)
    }

    fn text(&mut self) -> Result<&'a str, IndexCodecError> {
        let (len, rest) = self
            .bytes
            .split_first_chunk::<4>()
            .ok_or_else(|| Self::corrupt("truncated term"))?;
        let len = u32::from_le_bytes(*len) as usize;
        if len > rest.len() {
            return Err(Self::corrupt("truncated term"));
        }
        let (text, rest) = rest.split_at(len);
        self.bytes = rest;
        std::str::from_utf8(text).map_err(|_| Self::corrupt("term text is not UTF-8"))
    }

    fn iri(&mut self) -> Result<Iri<String>, IndexCodecError> {
        Iri::parse_owned(self.text()?.to_owned()).map_err(|_| Self::corrupt("invalid IRI"))
    }

    /// An IRI that recurs across a table: parsed when first met.
    fn recurring_iri(&mut self) -> Result<Iri<String>, IndexCodecError> {
        let text = self.text()?;
        if let Some(iri) = self.recurring.iter().find(|iri| iri.as_str() == text) {
            return Ok(iri.clone());
        }
        let iri = Iri::parse_owned(text.to_owned()).map_err(|_| Self::corrupt("invalid IRI"))?;
        if self.recurring.len() < RECURRING_IRIS {
            self.recurring.push(iri.clone());
        } else {
            self.recurring[self.next_slot] = iri.clone();
            self.next_slot = (self.next_slot + 1) % RECURRING_IRIS;
        }
        Ok(iri)
    }

    fn blank_node(&mut self) -> Result<BlankNodeId, IndexCodecError> {
        let scope = self.recurring_iri()?;
        let label = self.text()?.to_owned();
        BlankNodeId::try_new(scope, label).map_err(|_| Self::corrupt("invalid blank node"))
    }

    fn literal(&mut self) -> Result<Literal, IndexCodecError> {
        let lexical = self.text()?.to_owned();
        let datatype = self.recurring_iri()?;
        let facets = match self.byte()? {
            PLAIN => LiteralFacets::None,
            LANGUAGE => LiteralFacets::Language(self.language()?),
            LEFT_TO_RIGHT => LiteralFacets::Directional {
                language: self.language()?,
                direction: BaseDirection::Ltr,
            },
            RIGHT_TO_LEFT => LiteralFacets::Directional {
                language: self.language()?,
                direction: BaseDirection::Rtl,
            },
            _ => return Err(Self::corrupt("literal facets")),
        };
        Literal::try_new(lexical, LiteralMetadata::new(datatype, facets))
            .map_err(|_| Self::corrupt("invalid literal"))
    }

    fn language(&mut self) -> Result<LanguageTag, IndexCodecError> {
        LanguageTag::try_new(self.text()?.to_owned())
            .map_err(|_| Self::corrupt("invalid language tag"))
    }
}

impl ImageTerm for Iri<String> {
    fn put(&self, out: &mut TermWriter) {
        out.iri(self);
    }

    fn take(reader: &mut TermReader<'_>) -> Result<Self, IndexCodecError> {
        reader.iri()
    }
}

impl ImageTerm for Subject {
    fn put(&self, out: &mut TermWriter) {
        match self {
            Self::Iri(iri) => {
                out.tag(IRI);
                out.iri(iri);
            }
            Self::BlankNode(node) => {
                out.tag(BLANK_NODE);
                out.blank_node(node);
            }
            Self::Extension(never) => match *never {},
        }
    }

    fn take(reader: &mut TermReader<'_>) -> Result<Self, IndexCodecError> {
        match reader.byte()? {
            IRI => Ok(Self::Iri(reader.iri()?)),
            BLANK_NODE => Ok(Self::BlankNode(reader.blank_node()?)),
            _ => Err(TermReader::corrupt("subject tag")),
        }
    }
}

impl ImageTerm for GraphName {
    fn put(&self, out: &mut TermWriter) {
        match self {
            Self::Default => out.tag(DEFAULT_GRAPH),
            Self::Iri(iri) => {
                out.tag(IRI);
                out.iri(iri);
            }
            Self::BlankNode(node) => {
                out.tag(BLANK_NODE);
                out.blank_node(node);
            }
            Self::Extension(never) => match *never {},
        }
    }

    fn take(reader: &mut TermReader<'_>) -> Result<Self, IndexCodecError> {
        match reader.byte()? {
            DEFAULT_GRAPH => Ok(Self::Default),
            IRI => Ok(Self::Iri(reader.iri()?)),
            BLANK_NODE => Ok(Self::BlankNode(reader.blank_node()?)),
            _ => Err(TermReader::corrupt("graph tag")),
        }
    }
}

impl ImageTerm for Term {
    fn put(&self, out: &mut TermWriter) {
        match self {
            Self::Iri(iri) => {
                out.tag(IRI);
                out.iri(iri);
            }
            Self::BlankNode(node) => {
                out.tag(BLANK_NODE);
                out.blank_node(node);
            }
            Self::Literal(literal) => {
                out.tag(LITERAL);
                out.text(literal.lexical());
                let metadata = literal.metadata();
                out.iri(metadata.datatype());
                match metadata.facets() {
                    LiteralFacets::None => out.tag(PLAIN),
                    LiteralFacets::Language(language) => {
                        out.tag(LANGUAGE);
                        out.text(language.as_str());
                    }
                    LiteralFacets::Directional {
                        language,
                        direction,
                    } => {
                        out.tag(match direction {
                            BaseDirection::Ltr => LEFT_TO_RIGHT,
                            BaseDirection::Rtl => RIGHT_TO_LEFT,
                        });
                        out.text(language.as_str());
                    }
                }
            }
            Self::Triple(triple) => {
                out.tag(TRIPLE);
                triple.subject().put(out);
                out.iri(triple.predicate());
                triple.object().put(out);
            }
            Self::Extension(never) => match *never {},
        }
    }

    fn take(reader: &mut TermReader<'_>) -> Result<Self, IndexCodecError> {
        match reader.byte()? {
            IRI => Ok(Self::Iri(reader.iri()?)),
            BLANK_NODE => Ok(Self::BlankNode(reader.blank_node()?)),
            LITERAL => Ok(Self::Literal(reader.literal()?)),
            TRIPLE => {
                let subject = Subject::take(reader)?;
                let predicate = reader.iri()?;
                let object = Self::take(reader)?;
                Ok(Self::Triple(Box::new(Triple::new(
                    subject, predicate, object,
                ))))
            }
            _ => Err(TermReader::corrupt("term tag")),
        }
    }
}

#[cfg(test)]
mod tests {
    use iri_rfc3987::Iri;
    use rdf_structural_model::{
        BaseDirection, BlankNodeId, GraphName, LanguageTag, Literal, Subject, Term, Triple,
    };

    use super::{ImageTerm, TermReader, TermWriter};

    fn iri(text: &str) -> Iri<String> {
        Iri::known(text)
    }

    fn blank(label: &str) -> BlankNodeId {
        BlankNodeId::try_new(iri("urn:scope:doc"), label.to_owned()).expect("blank node")
    }

    fn round_trip<T: ImageTerm + PartialEq + std::fmt::Debug>(values: &[T]) {
        let mut bytes = Vec::new();
        let mut out = TermWriter::new(&mut bytes);
        for value in values {
            value.put(&mut out);
        }
        let mut reader = TermReader::new(&bytes);
        let read: Vec<T> = values
            .iter()
            .map(|_| T::take(&mut reader).expect("decodes"))
            .collect();
        assert_eq!(read, values);
        assert!(reader.rest().is_empty());
    }

    #[test]
    fn every_kind_of_term_reads_back_as_written() {
        let language = || LanguageTag::try_new("en-GB".to_owned()).expect("tag");
        let subject = Subject::BlankNode(blank("b1"));
        // More distinct datatypes than a reader keeps parsed, so recurring
        // IRIs are both reused and replaced.
        let mut terms: Vec<Term> = (0..12)
            .map(|at| {
                let datatype = iri(&format!("urn:datatype:{}", at % 10));
                Term::Literal(Literal::typed(format!("value {at}"), datatype).expect("typed"))
            })
            .collect();
        terms.extend([
            Term::Iri(iri("http://example.com/a")),
            Term::BlankNode(blank("b2")),
            Term::Literal(Literal::string("")),
            Term::Literal(Literal::language_tagged("colour", language())),
            Term::Literal(Literal::directional("left", language(), BaseDirection::Ltr)),
            Term::Literal(Literal::directional(
                "right",
                language(),
                BaseDirection::Rtl,
            )),
            Term::Triple(Box::new(Triple::new(
                subject.clone(),
                iri("http://example.com/p"),
                Term::Triple(Box::new(Triple::new(
                    Subject::Iri(iri("http://example.com/s")),
                    iri("http://example.com/q"),
                    Term::Literal(Literal::string("nested")),
                ))),
            ))),
        ]);
        round_trip(&terms);
        round_trip(&[subject, Subject::Iri(iri("http://example.com/s"))]);
        round_trip(&[
            GraphName::Default,
            GraphName::Iri(iri("http://example.com/g")),
            GraphName::BlankNode(blank("g")),
        ]);
        round_trip(&[iri("http://example.com/p")]);
    }

    #[test]
    fn a_truncated_or_unknown_term_is_refused() {
        let mut bytes = Vec::new();
        Term::Literal(Literal::string("text")).put(&mut TermWriter::new(&mut bytes));
        for end in 0..bytes.len() {
            assert!(
                Term::take(&mut TermReader::new(&bytes[..end])).is_err(),
                "{end}"
            );
        }
        assert!(Term::take(&mut TermReader::new(&[9])).is_err());
        assert!(Subject::take(&mut TermReader::new(&[2])).is_err());
    }
}
