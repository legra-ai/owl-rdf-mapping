# OWL/XML consumer integration

This unpublished harness feeds events from the real public OWL/XML reader into
the RDF mapper. It verifies the named-axiom slice, awaited RDF destinations,
terminal errors, cancellation, one-byte input chunks and partial progress.
Ontology metadata remains caller-owned. Complex OWL/XML syntax is outside the
reader's current slice.

The codec is not published, so its source is pinned to a public Git revision.
The harness has its own reproducible lockfile and CI checks. It is separate
from the distributable mapper: Cargo removes Git-only development dependencies
when packaging a crate. Mapper package tests run independently after extraction.

Run `cargo test --locked --manifest-path integration-tests/owl-xml/Cargo.toml`.
