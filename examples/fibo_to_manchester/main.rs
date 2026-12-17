//! Convert every RDF/XML document of a FIBO checkout to Manchester syntax.
//!
//! ```text
//! cargo run --release --example fibo_to_manchester -- <fibo-dir> <out-dir> <cache-dir> [--horned]
//! ```
//!
//! Pass 1 parses every document once into its governed quad index and its
//! declaration table (both cached per document) and unites the tables.
//! Pass 2 maps every cached index concurrently: whole-graph reverse mapping
//! typed by the united table → Manchester writer. `--horned` runs horned-owl 7.1 over the same documents
//! instead. The report gives wall time, peak resident memory and counts.
//! See `benches/fibo/SOURCE.md` for the pinned FIBO release.
mod corpus;
mod error;
mod horned;
mod ingest;
mod parse;
mod pass1;
mod pass2;
mod pool;
mod render;
mod report;
mod usage;

use std::path::PathBuf;
use std::time::Instant;

use corpus::Corpus;
use error::RunError;
use report::Report;

/// Which converter a run measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Converter {
    /// This crate: index, reverse mapping, owl-manchester-codec.
    Mapper,
    /// horned-owl 7.1: RDF reader and Manchester writer.
    Horned,
}

/// Parsed command line.
struct Arguments {
    fibo: PathBuf,
    output: PathBuf,
    cache: PathBuf,
    converter: Converter,
}

impl Arguments {
    fn parse() -> Result<Self, RunError> {
        let mut args = std::env::args_os().skip(1);
        let mut next =
            |name: &'static str| args.next().map(PathBuf::from).ok_or(RunError::Usage(name));
        let (fibo, output, cache) = (next("fibo-dir")?, next("out-dir")?, next("cache-dir")?);
        let converter = match next("converter") {
            Ok(flag) if flag.as_os_str() == "--horned" => Converter::Horned,
            Ok(_) => return Err(RunError::Usage("--horned")),
            Err(_) => Converter::Mapper,
        };
        Ok(Self {
            fibo,
            output,
            cache,
            converter,
        })
    }
}

#[tokio::main]
async fn main() -> Result<(), RunError> {
    let arguments = Arguments::parse()?;
    let started = Instant::now();
    let corpus = Corpus::discover(&arguments.fibo).await?;
    let mut report = Report::new(arguments.converter, corpus.len());
    async_fs_io::ensure_dir(&arguments.output).await?;
    match arguments.converter {
        Converter::Mapper => {
            let ingest = ingest::Ingest::open(&arguments.cache).await?;
            let (vocabulary, documents) = pass1::collect(&corpus, &ingest, &mut report).await?;
            let output = arguments.output.clone();
            corpus.prepare_output(&output).await?;
            pass2::convert(&documents, &ingest, &vocabulary, output, &mut report).await?;
        }
        Converter::Horned => horned::convert(&corpus, &arguments.output, &mut report).await?,
    }
    report.finish(started.elapsed(), usage::peak_resident_bytes());
    println!("{report}");
    Ok(())
}
