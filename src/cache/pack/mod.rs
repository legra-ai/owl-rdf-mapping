//! Every document entry of a cache in one pack file.
mod compact;
mod readers;
mod record;
mod scan;
mod store;

pub(super) use store::{DocumentPack, Sections};

#[cfg(test)]
mod tests;
