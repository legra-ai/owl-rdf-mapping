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

## Property chains through OWL 2 RL

Run `uv run --locked --script integration-tests/owl-xml/property_chain.py`
from the repository root. The fixture decodes an ordered three-member chain
with a repeated property from OWL Functional Syntax and OWL/XML. The mapper
streams its RDF list through the N-Triples writer. The published `owlrl-turbo`
runtime must derive the goal for each syntax and leave it absent when any one
link is removed. The fixture uses named properties, which the reasoner's chain
rule accepts. Codec tests exercise inverse operands separately.

The same command maps named object property domain and range axioms in both
OWL syntaxes. It verifies that the published reasoner types the subject and
object of a matching property edge. Reversed endpoint types and types from
an unrelated predicate must stay absent.
