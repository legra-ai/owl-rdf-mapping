//! The measured subjects: each direction of this crate's asynchronous
//! mapping and horned-owl's equivalent.

/// One measured implementation of one operation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// `read`: parsed triples to axioms.
    OursRead,
    HornedRead,
    /// `read-rdfxml`: RDF/XML through oxrdfio, then to axioms.
    OursReadRdfXml,
    HornedReadRdfXml,
    /// `write`: axioms to triples.
    OursWrite,
    HornedWrite,
}

impl Subject {
    pub const ALL: [Self; 6] = [
        Self::OursRead,
        Self::HornedRead,
        Self::OursReadRdfXml,
        Self::HornedReadRdfXml,
        Self::OursWrite,
        Self::HornedWrite,
    ];

    /// The subject chosen by its index in `ALL` through `BENCH_SUBJECT`.
    pub fn from_env() -> Option<Self> {
        let index: usize = std::env::var("BENCH_SUBJECT").ok()?.parse().ok()?;
        Self::ALL.get(index).copied()
    }

    pub fn operation(self) -> &'static str {
        match self {
            Self::OursRead | Self::HornedRead => "read",
            Self::OursReadRdfXml | Self::HornedReadRdfXml => "read-rdfxml",
            Self::OursWrite | Self::HornedWrite => "write",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::OursRead | Self::OursReadRdfXml | Self::OursWrite => "owl-rdf-mapping",
            Self::HornedRead | Self::HornedReadRdfXml | Self::HornedWrite => "horned-owl",
        }
    }

    pub fn side(self) -> &'static str {
        match self {
            Self::OursRead | Self::OursReadRdfXml | Self::OursWrite => "ours",
            _ => "competitor",
        }
    }
}
