# owl-rdf-mapping

Bounded, axiom-local translation between selected OWL 2 structural values and a
caller-selected RDF graph. The reference is [OWL 2 Mapping to RDF Graphs,
Second Edition, 11 December 2012](https://www.w3.org/TR/2012/REC-owl2-mapping-to-rdf-20121211/),
Table 1, section 2.2 and section 2.3.1. This is a supported mapping slice,
not a complete implementation of the Recommendation or an OWL conformance claim.

## Supported mapping

Object and data min, max and exact cardinalities use arbitrary-size decimal digits
and the six OWL RDF predicate forms. The structural model represents an
unqualified object filler as `owl:Thing` and the unqualified data range as
`rdfs:Literal`. Those universal fillers use the unqualified RDF form. The reverse mapping accepts nonnegative integral values in the shared
XSD decimal value space, including integer-derived datatypes. Other numeric datatype families remain outside this slice.

`emit_axiom` maps declarations of all six entity kinds, subclass axioms whose
operands are named classes, intersections, unions, complements, object
enumerations, qualified and unqualified object cardinalities, nested object
`someValuesFrom`,
`allValuesFrom`, `hasValue` or `hasSelf` restrictions, or data restrictions
with literal `hasValue` or a data range in `someValuesFrom` and
`allValuesFrom`. Data quantifiers use `owl:onProperty` for one property and
an ordered `owl:onProperties` list for two or more positions. Reverse mapping
checks each property kind and named datatype in the selected graph. The
mapper also supports binary and n-ary class disjointness and named disjoint
unions. Binary disjointness uses `owl:disjointWith`, n-ary disjointness uses a
blank `owl:AllDisjointClasses` descriptor with `owl:members`, and disjoint
unions use `owl:disjointUnionOf`. The n-ary descriptor carries its axiom
annotations directly. Binary disjointness and disjoint unions use
`owl:Axiom` reification. Nested annotations are supported in all three forms.
The mapper also supports ordered subobject-property chains. Simple object and named data subproperty axioms map in both directions. Positive class, object-property and data-property
assertions on named and scoped anonymous individuals map in both directions.
`HasKey` also maps in both directions for supported class expressions. The
forward RDF list puts object properties before data properties. Reverse
mapping partitions list entries using their explicit graph-local property
declarations, including named base declarations for inverse expressions. Class assertions accept
the same supported class expressions. Named and inverse object
property expressions are supported. Chains retain positions and repetitions.
Object property domains and ranges and data property domains accept supported class expressions.
Data property ranges accept named datatypes, intersections, unions, complements,
literal enumerations and facet restrictions. The same data-range mapper serves
data quantifiers and datatype definitions. A datatype definition uses
`owl:equivalentClass` with a named datatype head. Reverse mapping checks the
head and range in the selected graph. Reverse mapping reads any other
`owl:equivalentClass` triple as a binary `EquivalentClasses` axiom over two
supported class expressions (Mapping Table 16). Forward mapping writes
`EquivalentClasses` as `owl:equivalentClass`, and over n > 2 operands as the
Table 1 pairwise chain with every main triple reified; an interior anonymous
operand is translated once per triple. The chain reads back as n-1 binary
axioms, not the n-ary one. Object properties can be named or inverse expressions. Reverse
mapping requires an unambiguous declaration of the named base property. Domains and object ranges require a class without datatype
interpretation. Data ranges require a built-in or explicitly declared
datatype without class typing.
All 37 axiom kinds of `AxiomKind` map in both directions, with and without
annotations, and `tests/axiom_kinds` proves it for each of them. Two forms come
back as other axioms with the same meaning, because the RDF is the same: an
n-ary `EquivalentClasses`, `EquivalentObjectProperties`,
`EquivalentDataProperties` or `SameIndividual` comes back as n-1 binary axioms,
and an object property assertion over an inverse property comes back over the
named property with its individuals swapped.
Object-property characteristics with named or inverse operands and functional named data properties
round-trip, including axiom annotations.
Annotation-property subproperty, domain, and range axioms also round-trip.
Reverse mapping uses explicit annotation-property typing. Annotation domains
and ranges preserve the target IRI without class or datatype interpretation.
Standalone annotation assertions map IRI and anonymous-individual subjects,
with IRI, literal, or anonymous-individual values and connected axiom annotations.
The reader requires exclusive graph-local annotation-property typing, just as it
requires explicit typing for object and data property assertions. The built-in
annotation properties `rdfs:label`, `rdfs:comment`, `rdfs:seeAlso`,
`rdfs:isDefinedBy`, `owl:deprecated`, `owl:versionInfo`, `owl:priorVersion`,
`owl:backwardCompatibleWith` and `owl:incompatibleWith` are implicitly declared
in every ontology and never need a declaration. The caller
selects a standalone axiom root rather than a triple belonging to an ontology
header or structural descriptor.
Axiom annotations and recursively annotated annotations use the standard
`owl:Axiom`/`owl:Annotation` reification. Annotation values may be IRIs, anonymous
individuals or directly represented literals. Sibling annotations sharing a
property/value but carrying different nested annotations are refused: RDF would
merge their base edge and lose a structural distinction. Exact duplicate
annotations are emitted once, consistent with structural set identity. `rdf:PlainLiteral` requires a
separate lexical conversion and is refused, as are RDF 1.2 directional literals.
Unsupported structures return typed errors; they are never silently dropped.

The result contains the main `root` triple and a capped `triples` working set
for **one axiom**, including that root. A fresh blank-node scope is required for
every call: it must not collide with another call or a caller-supplied anonymous
individual in the destination graph. Reusing a scope while resetting the
allocator would merge unrelated restriction/list/reification nodes. The mapper
does not mint a globally unique scope or retain global allocation state.

`emit_axiom` validates/maps before the first write and then awaits every
`TripleSink::emit`. It does not buffer an ontology or advance to another axiom.
Sink errors and cancellation are terminal; an already emitted prefix is not
rolled back. The sink owns transaction boundaries and provenance. Equal main
triples from separate axiom occurrences may carry different caller-owned origins.
The single-triple `map_named_axiom` API retains its positive class/object
assertions, named object-property characteristics and functional named data
properties. Use the bounded mapper for annotated characteristics or reverse
translation.

An inverse object-property assertion swaps the RDF endpoints. Reverse mapping
returns the canonical **named** property assertion on those swapped endpoints;
it cannot recover the original inverse syntax. Thus an inverse assertion has a
logically equivalent, rather than structurally identical, round trip. Annotation
reification always refers to the actual swapped main-triple source and target.

`emit_axiom` streams each RDF triple into an asynchronous `TripleSink` as
soon as it is formed. Every write is awaited before the next triple is built,
so the sink applies back-pressure and the mapper retains no triple list.

```rust
use iri_rfc3987::Iri;
use owl_rdf_mapping::{emit_axiom, CancellationToken, Limits, ReadError, TripleSink};
use owl_structural_model::{Axiom, Entity};
use rdf_structural_model::Triple;

struct Destination;
impl TripleSink for Destination {
    type Error = std::convert::Infallible;
    async fn emit(&mut self, _triple: Triple) -> Result<(), Self::Error> {
        // Write the triple to the destination graph here.
        Ok(())
    }
}

async fn map(destination: &mut Destination) -> Result<Triple, Box<dyn std::error::Error>> {
    let name = Iri::parse_owned("urn:example:Class".to_owned()).map_err(|(error, _)| error)?;
    let scope = Iri::parse_owned("urn:example:unique-axiom-occurrence".to_owned())
        .map_err(|(error, _)| error)?;
    let axiom: Axiom = Axiom::declaration(Entity::class(name));
    let limits = Limits::default();
    let root = emit_axiom(&axiom, scope, &limits, &CancellationToken::default(), destination)
        .await
        .map_err(|error| match error {
            ReadError::Mapping(error) => error,
            ReadError::Access(never) => match never {},
        })?;
    Ok(root)
}
```

## Ontology header

`OntologyHeader::try_new` binds an ontology identity to its RDF subject: a
named or versioned ontology uses its ontology IRI, and callers supply a fresh
scoped blank node for an anonymous ontology. `OntologyHeader::emit` is
asynchronous and sink-based. It writes the ontology type and optional version
IRI, then pulls a `HeaderItems` stream of direct imports and ontology
annotations one item at a time. Each triple is awaited into the `TripleSink`
before the next is formed, and the next item is pulled only after the previous
item's triples were accepted. Every item is validated and charged against a
fresh `Limits` budget, so a header of any length streams in bounded memory.
Nested annotations are reified with blank nodes named in the caller's scope.
The caller chooses the destination graph; import resolution and axiom
translation are separate operations.

## Send futures

Every asynchronous trait of the mapper declares `Send` futures:
`RdfRead`, `ConsumptionRead`, `TripleCursor`, `TripleSink`, `HeaderItems`,
`DeclarationLookup`, `QuadIndexWriter` and `QuadIndex`. Implementors may
write plain `async fn`. Readers and declaration lookups are `Sync`, cursors
and sinks are `Send`, and their errors are `Send`. As a result
`DocumentReader`, `read_axiom` and `emit_axiom` can run on a
multi-threaded runtime: a generic consumer can `tokio::spawn` them.
`DocumentReader::next` and `index::GraphDocumentReader::next` declare
their futures `Send`, and `tests/send.rs` drives both inside
`tokio::spawn`, so a regression fails to compile. Over an
`index::IndexedGraph`, use `GraphDocumentReader`: it ties the graph's
lifetime to the reader's, which a plain `DocumentReader` over a borrowing
graph cannot, and without that tie rustc cannot prove the spawned task
`Send`. For the same reason `TrackedGraph` and `WithoutLeftoverDetection`
own the graph they wrap; `tests/leftovers/contract.rs` reads a tracked
graph inside `tokio::spawn`.

## Whole-document reverse mapping

`DocumentReader` reverse-maps one ontology document graph (Mapping §3) as a
pull-based asynchronous stream: each `next().await` yields one
`DocumentEntry`, the main triple (a `Row` lending the graph's terms) plus
either a `DocumentItem` or the typed
`MappingError` that refused that root. A refusal does not end the stream;
backend failures and cancellation do. The reader selects main triples
itself, so callers never guess which triples start an axiom:

- the ontology header (§3.1.2) yields `DocumentItem::Ontology` with the
  ontology and version IRI, a `HeaderItem::Import` per `owl:imports` and a
  `HeaderItem::Annotation` per ontology annotation, including
  `owl:Annotation`-reified nested annotations. A graph must have exactly
  one header (§3.1.2). A graph with none is not an ontology document: once
  its items have streamed, `next()` fails with
  `MappingError::MissingOntologyHeader`. A graph with more than one fails
  the same way with `MappingError::MultipleOntologyHeaders` (see
  "Left-over triples" below);
- every other main triple yields `DocumentItem::Axiom`, decoded exactly as
  `read_axiom` would;
- triples of blank class expressions, data ranges, lists, inverse property
  expressions, n-ary axiom nodes and reification descriptors belong to their
  root and are not reported separately;
- after the last main triple, every triple that no item used is reported as
  a `MappingError::Unconsumed` refusal (see "Left-over triples" below).

**Do not rely on the order of items.** Items arrive in the order the graph
serves their main triples. The ontology node's own triples are served
together, but in no fixed order among themselves: imports, ontology
annotations and any axiom whose main triple has the ontology node as its
subject may interleave. Over an index the ontology node comes first; over
a plain `RdfRead` it arrives when the scan reaches it, which may be after
axioms. The registry contracts of `owl-structural-model` say the same:
consumers must not assume an order.

### Left-over triples

OWL 2 DL requires that a document graph is used up completely: every
triple must belong to some axiom, annotation or header item (Mapping §3).
A triple that belongs to nothing usually means a broken or split construct,
such as a restriction without its `owl:onProperty`, a list cell nothing
points at, or an annotation of a triple that is not in the document. The
reader never drops such triples. After the last item it first translates
complete blank class expressions and data ranges that no axiom used, and
then reports each remaining triple as its own entry, refused with
`MappingError::Unconsumed`.

To do that the reader must know which triples were used. `DocumentReader`
therefore reads a `ConsumptionRead`, not a bare `RdfRead`, and there are
exactly three:

| Graph | Left-overs reported | `DocumentReader::coverage()` |
|---|---|---|
| `index::IndexedGraph` over a `QuadIndex` | yes | `Complete` |
| `TrackedGraph` over any `RdfRead` | yes | `Complete` |
| `WithoutLeftoverDetection` over any `RdfRead` | **no** | `LeftoversUnchecked` |

`coverage()` returns a value only when the stream has ended without an
error. `Complete` can only be obtained from a read that checked every
triple, so code that requires a completely mapped document asks for
`Complete` in its types and cannot be handed an unchecked read by mistake.
`WithoutLeftoverDetection` is the only way to skip the check. Use it when
something else already proved the graph complete, or when a partial reading
is acceptable; a triple no item reaches is then skipped without a report.

`TrackedGraph::new(graph, &LeftoverSpill::new(sorter, directory), budget)`
follows one read of one graph. `LeftoverSpill` takes two things because
left-over detection keeps two kinds of data on disk. The sorts go through
`sorter`, the process-wide `sort_governor::SorterHandle`, which bounds
their memory and open files and gives each sort a private directory for as
long as that sort runs. The scanned triples go to one file in a private
directory below `directory`. The handle cannot name its scratch directory,
and the log is not a sort the governor accounts for, so the caller says
where the log goes. Passing the directory the governor was spawned with is
fine. `TrackedGraph::close` ends the read and removes these files before it
returns; a graph dropped without it removes them from a task on the Tokio
runtime. The first two routes report the same
refusals for the same graph; `tests/leftovers/equivalence.rs` checks this
over hand-made broken graphs and over every W3C fixture with each of its
triples removed in turn.

What this crate writes to disk:

- **Temporary files of a tracked read** (the scanned triples and the sorts)
  are always encrypted, with a key that exists only in the memory of the
  process, and checked when they are read. A killed process can leave an
  encrypted temporary file behind; it can be deleted.
- **The marks of a large index read** are in a file that isn't encrypted
  and holds only which entry numbers were used. It has no name, and the
  operating system removes it.
- **Index runs and the cache** are kept at the caller's request, and are the
  caller's to protect.

Two cases have a refusal of their own, on both checked routes:

- **An annotation of a triple that is not in the graph.** A reification
  descriptor (an `owl:Axiom` or `owl:Annotation` node) says which triple it
  annotates through `owl:annotatedSource`, `owl:annotatedProperty` and
  `owl:annotatedTarget`. The patterns that read a descriptor (Mapping
  §3.2.2 Table 10 for annotations of annotations, §3.2.5 Table 17 for
  annotated axioms) contain that triple itself, so a descriptor of a triple
  the graph does not hold matches nothing and its triples stay behind,
  where §3.2.5 ends with "the graph G MUST be empty". Each triple of such
  a descriptor, its annotations included, is refused with
  `MappingError::AnnotatedTripleAbsent`. This holds whether or not the
  source has other axioms: a descriptor is consumed only by the item of
  the triple it annotates. A left-over descriptor whose triple is in the
  graph (for example an annotation on a triple of a refused construct) is
  a plain `MappingError::Unconsumed`.
- **More than one ontology header.** Mapping §3.1.2 says of the header
  patterns of Table 4: "It MUST be possible to match exactly one such
  pattern to G in exactly one way." A graph with two header nodes is
  therefore not an ontology document. Which header a store serves first is
  the store's choice, so the reader prefers neither. It reads every header
  alike (each yields its `DocumentItem::Ontology`, imports and
  annotations), reports the left-over triples, and then `next()` fails
  with `MappingError::MultipleOntologyHeaders`, naming the two least
  header nodes in `OntologyNode` order (IRIs before blank nodes, then by
  text). The outcome is the same for every scan order. An ontology that
  another ontology names through an ontology property is not a header and
  does not count.

### Memory

The reader itself is bounded regardless of document size. It holds one scan
cursor, at most two ontology header nodes and the role of the most recent
subject,
and decodes each item under a fresh `Limits` budget. It never collects the
document or its axioms. The mapping needs lookups over the document graph:
declarations, a blank node's role (its outgoing triples, streamed once and
not retained) and the structure below each root. Those lookups go through
`RdfRead` and stay inside the one document.

What grows with the document is the record of which triples were used, and
it differs per route:

- **`IndexedGraph`** keeps one bit per index entry. Beside an in-memory
  index (`MemoryQuadIndex`) the bits are in memory, next to an index that
  already holds every term and entry in memory. Beside a disk-resident
  index (`SealedQuadIndex`) the bits live in an unlinked spill file in the
  index's `spill_directory`, read through a bounded page cache.
- **`TrackedGraph`** keeps nothing per triple in memory. Each scanned
  triple is appended to a log file (about the size of the document, removed
  by the operating system when the read ends) and its 32-byte BLAKE3
  identity is handed to a sort; so is the identity of each used triple. The
  sorts are admitted by a process-wide `sort_governor::SorterHandle`, stay
  within its byte ceiling and spill to its scratch directory beyond it. At
  the end of the scan one merge of the two sorted streams finds the
  left-over triples, and they are read back from the log a window at a
  time. In memory at once: the sorts' governed buffers (the governor needs
  room for about four small sorts, 1 MiB each at the least), a 64 KiB
  write buffer, the identities one item's decode was served (at most
  `Limits::axiom_bytes` of 32 bytes), and one window of left-over rows of at
  most `LeftoverBudget::window_bytes` (4 MiB by default). A budget too
  small for a single row, or a governor too small to admit the sorts, is a
  typed error (`TrackedReadError::WindowBudget`,
  `TrackedReadError::Sort`), never a silent skip.
- **`WithoutLeftoverDetection`** keeps nothing, and proves nothing.

Tracking costs time: each scanned triple is encoded, hashed, logged and
sorted. On a generated document of 1.2 million triples (840,001 axioms,
no left-overs; `BENCH_LEFTOVERS=1 BENCH_CLASSES=120000 cargo bench --bench
comparison`, Apple M3 Max, shared machine) the read took 1.7 s without
detection, 4.4 s tracked under a 1 GiB governor (106 MiB peak heap, sorts
in memory) and 5.7 s tracked under a 16 MiB governor (13 MiB peak heap,
sorts spilled). The wrapped graph is scanned once either way.

### Which route should I implement?

| | `QuadIndex` (read through `IndexedGraph`) | `RdfRead` (read through `TrackedGraph`) |
|---|---|---|
| What the store must offer | Entries numbered densely per graph and served by number (`entry_count`, `ordinals`, `entry_at`); entries ordered by `PhaseRank` (header, typing, body) before subject; one subject's group on demand (`group`, `outgoing`); reification backlinks as entries (`backlinks`); a `spill_directory` when it is not in memory | One method, `query(pattern, max_term_bytes)`, for three pattern shapes: a bound subject (with or without predicate and object), `(?, owl:annotatedSource, x)`, and the empty pattern (a scan of the whole graph, in any order). Optional: `annotations_of`, for a store that finds annotations by target too |
| Typical implementer | An index built for the purpose: `MemoryQuadIndex`, or `SealedQuadIndex` written by `GovernedQuadIndexWriter` | A store that answers subject, predicate and object lookups, such as a graph database |
| Item order | Ontology header first, then typing, then the rest | The store's scan order; set `scans_ontologies_first` if the store can serve ontology nodes first, otherwise classifying an ontology node scans the graph a second time |
| Memory that grows with the graph | One bit per entry, in memory or spilled | None in memory; a log file and governed sorts on disk |
| Left-over triples | Always reported | Reported through `TrackedGraph`; skipped only by naming `WithoutLeftoverDetection` |
| Completeness | `Complete` | `Complete` with `TrackedGraph`, `LeftoversUnchecked` without |

If the store only has subject, predicate and object lookups, implement
`RdfRead`. Do not try to fit it under `QuadIndex`: that contract describes a
sorted, numbered index, not a lookup interface. `RdfRead` has no
consumption methods of its own; `TrackedGraph` supplies them. See also
[Guidance for implementers](https://legra-ai.github.io/owl-structural-model/docs/ontology-registry/#guidance-for-implementers)
in the `owl-structural-model` registry design.

## Declaration context

Typing comes from declarations (§3.1.3). Declarations in the selected
graph are read from it. Declarations made elsewhere, such as in the imports
closure, come from a caller-supplied `DeclarationLookup`, which answers
`declared_kinds` for one IRI at a time. The two sources are united, and a
conflict between them is refused like a local conflict. Pass
`DocumentDeclarations` when the document is the whole context.

A lookup has its own error type, `DeclarationLookup::Error`, which need
not be the graph reader's. A read fails with `ReadError<E, L>`: `E` is the
graph's error, in `ReadError::Access`, and `L` is the lookup's, in
`ReadError::Declarations`. A lookup answered from memory, such as
`DocumentDeclarations` or a `VocabularyTable`, names
`std::convert::Infallible`; `L` defaults to it, so the error of such a read
is written `ReadError<E>` and has no lookup failure to handle. The lookup is
deliberately minimal. A future ontology registry or pool in
`owl-structural-model` can implement it over persistent storage, so callers
need not hold a closure-wide declaration set in memory or layer foreign
triples under the document.

`vocabulary::VocabularyTable` is such a lookup: a first pass over every
document observes its declaration triples, and memory stays bounded by the
vocabulary, not the triple count. A table collected from the whole imports
closure, the document included, holds every declaration the graph makes.
Wrap it in `CoveringDeclarations` to say so, and typing questions are then
answered from the table alone, without probing the graph. Typing probes
always ask the lookup first, so a declared entity costs one lookup.
`IndexCache::vocabulary` caches each document's table beside its index.

## Documents for an ontology loader

A loader such as `owl-ontology-pool` reads documents through the trait
`OntologyFormat` of `owl-structural-model`. With the feature `format`,
`RdfFormat` makes such a format of any RDF codec that implements `TripleFormat`:

```rust,ignore
let format = RdfFormat::new(codec).with_refusals(refusals).with_limits(limits);
```

The ontology is in the default graph. What the codec leaves out, such as the
statements of named graphs, is in the opened document and in its summary, and in
the message when the document has no ontology.

`RdfDocument` is the part behind it, for a program with its own source of
triples:

- `RdfDocument::read` keeps the triples of this one document in memory, in an
  index, because the mapping needs all triples of a node together. `open` then
  gives the header, and the ontology annotations and axioms as a stream with
  back-pressure. `into_summary` gives the header and the declared entities, and
  makes no axiom.
- `RdfDocument::name` and `RdfDocument::declared_kinds` keep no triples.
- `MappingRefusals` decides what happens to a statement without a meaning in
  OWL 2: it is an error (the default), it is counted, or an observer gets it.
- An axiom that needs more than the [limits](#resource-and-cancellation-contract)
  allow may be valid, so it is never skipped, counted or observed: it always ends
  the stream with a `FormatError` of the kind `Limit`.
- An `owl:imports` whose object is no IRI is always an error of `read`, because
  the ontology would otherwise have one import fewer.

[`tests/rdf_document/rdf_xml.rs`](tests/rdf_document/rdf_xml.rs) shows what a
codec has to supply.

### Properties that nothing declares

OWL 2 needs a declaration of every property, in the document or an import, also of
an annotation property ([Mapping to RDF Graphs](https://www.w3.org/TR/owl2-mapping-to-rdf/),
§3.1.3 and Table 10). Many ontologies forget it for properties such as `dct:title`.
Without it a statement has no meaning in OWL 2, so by default it is refused.

A program can choose to read such properties as annotation properties. **That is a
rule of this crate, not of the W3C:**

```rust,ignore
let format = RdfFormat::new(codec)
    .with_undeclared_properties(UndeclaredProperties::ReadAsAnnotation(observer));
```

A property without a declaration is then an annotation property if both are true:

- It describes an ontology, or a class, datatype or property that the same document
  declares.
- It is nowhere in the logic: not in a restriction, domain, range, property chain, key
  or another axiom about properties.

The document and all its imports count together, so give the whole imports closure the
same choice. The observer is told of each property once per document, with the number
of statements that have it.

| Case | What happens |
| --- | --- |
| The document or an import declares the property | The declaration comes first. If it is an object or data property, and the document describes a class with it, the observer is told that too |
| It only describes individuals | Refused: it may as well be an object or data property |
| It is also used in the logic | Refused: it is probably a forgotten object or data property |
| A class or datatype has no declaration | Refused |
| It is only on annotations of axioms (nodes of type `owl:Axiom` or `owl:Annotation`) | Refused. None of the 528 files of FIBO and the LCC ontologies has such a node |

A document does not know what the documents that import *it* declare, so it can read a
property as an annotation property that its importer declares otherwise.

The OWL API (version 5.5.1) reads every property without a declaration as an
annotation property, whatever its use, and does not say so.

## Rooted reverse mapping

`read_axiom` accepts one explicit main triple, an asynchronous `RdfRead` and a
`DeclarationLookup`.
The triple must occur in the selected graph. The reader opens a lazy,
graph-scoped `TripleCursor`; the mapper pulls rows only as required and bounds
retained rows, recursive expansion, query count and cumulative work. A cursor
yields `Row<'a>` values: a backend that keeps its terms for the read, as an
in-memory index keeps the terms it interned per document, lends them
(`Row::lent`, `Row::of`), so serving a row copies three references and no
string; a backend that builds its terms per row shares them (`Row::shared`).
Owned terms are made only where the mapping hands them on: into an axiom,
or by `Row::to_triple`. Backends must enforce the supplied maximum
term-content size before returning a row, obey the exact `Pattern`, bound
their own I/O buffers, and release resources when a pending future/cursor
is dropped. A `Pattern` borrows its
bound terms, so a probe clones nothing; a cursor that must keep it past
`query` takes `Pattern::owned` (an `OwnedPattern`). Implementing `query` by first
collecting a whole graph violates this contract.

Object/data restrictions have overlapping RDF shapes. A literal `owl:hasValue`
requires an unambiguous data-property declaration in the selected graph. Reverse object restrictions and
chains therefore require an explicit `rdf:type owl:ObjectProperty` declaration
for each named property; missing, data-property, or conflicting annotation-property
typing is refused. Class position supplies contextual class interpretation for
named IRIs, but built-in datatypes and explicit `rdfs:Datatype` declarations are
rejected as class expressions. The forward mapping does not invent declarations:
provide the separate declaration context when reading its output.

Positive assertions use explicit context rather than guessing from the RDF
object position. Named assertion classes require an unconflicted `owl:Class`
declaration, except the built-in `owl:Thing` and `owl:Nothing`; datatype conflicts
are refused with `MappingError::ClassTyping`, which names the class. A data
range naming an undeclared or class-typed datatype is refused with
`MappingError::DatatypeTyping`. A supported blank restriction node can be a class assertion target.
Object/data assertion predicates require exclusive `owl:ObjectProperty` or
`owl:DatatypeProperty` typing, respectively, without annotation-property conflicts.
Object assertions require named resource endpoints; data assertions require a
checked literal and preserve its exact lexical form, datatype and language.
Negative object and data assertions use a blank `owl:NegativePropertyAssertion`
descriptor with explicit source, property, and target fields. Inverse object
properties retain their structural expression. Axiom annotations attach directly
to the descriptor, and anonymous endpoints retain their input scope. Reverse
mapping checks the property kind in the selected graph. Scoped anonymous individuals are also supported in object value restrictions.
Simple subproperty axioms require matching exclusive property kinds.
Object subproperty axioms can use inverse expressions on either side. Their
blank expression nodes refer to named object properties in the selected
graph. Annotation subproperties remain outside this mapping slice.
Property characteristics also require exclusive property typing. In particular,
`owl:FunctionalProperty` is shared by the object and data mappings, and the
declaration determines the reconstructed axiom. The mapper represents inverse characteristic operands as fresh blank nodes
with an `owl:inverseOf` edge and validates the named base property when
reading them.

Declaration-type `rdf:type` objects are interpreted as declarations. Forward
class assertions using those reserved types or structural descriptor types are
refused because their RDF would collide with another mapping rule. Similarly,
assertion predicates that coincide with the main structural dispatch predicates
(`rdf:type`, `rdfs:subClassOf`, `rdfs:subPropertyOf`, `rdfs:domain`, `rdfs:range`, `owl:propertyChainAxiom`,
`owl:hasKey`) are refused. The forward
mapper does not invent declaration context for assertions.

Structural nodes are checked for missing, multiple distinct or unsupported
predicates. Two distinct values for a predicate that a pattern allows once
match no unique structure and are refused with `MappingError::Ambiguous`, which
names the predicate. The `owl:AllDifferent` and `owl:AllDisjointProperties`
axiom forms are refused as unsupported rather than read as class assertions. Recursive paths detect cycles; repeated expansion of a shared DAG
is charged to the same budgets. RDF lists must terminate at `rdf:nil` and
property chains must contain at least two positions. Identical duplicate RDF
rows are not distinct-value ambiguity, but their processing still consumes work.

A matching annotation descriptor yields one annotated axiom, rather than an
additional unannotated duplicate. Multiple matching descriptors are ambiguous
and refused by this one-axiom API. Invalid or unsupported descriptor metadata
fails explicitly. RDF set semantics inherently erase duplicate identical
annotation occurrences and duplicate axiom occurrences; exact occurrence-count
recovery is not promised. Graph-local blank identifiers can change on remapping.

## Resource and cancellation contract

`Limits` says how deep and how large **one axiom** may be. It never bounds the size of the
document.

| Limit | Reason | Default |
|---|---|---|
| `depth` | the stack | 64 levels: at most 1 MiB in a build with optimisation, 2 MiB in one without |
| `axiom_bytes` | the memory for the axiom while it is read or written: its text, and a fixed size for each triple and node | 64 MiB, room for a list of about 40,000 classes |

`Limits::within(budget)` gives one axiom all of a `MemoryBudget`. One document works on one
axiom at a time, so a program that has several documents open gives each its share. Tests with a
counting allocator hold the memory to `axiom_bytes`, and the stack to the sizes above.

An axiom may contain the same blank node more than once, but not more than 1,024 times in all
(`Limits::REPEATED_NODES`): a few hundred triples could otherwise stand for a billion
expressions.

There is no limit on the number of triples, nodes or queries. They cost memory, which is counted,
and an axiom asks a fixed number of queries for each of its triples.

An axiom beyond the limits fails with `MappingError::Limit`, which says which one and how large
it is. It may be valid, so it is never left out.

The annotations of other axioms about the same term do not count: a call may have
to pass over them to find its own, and keeps none of them. How long that takes
depends on the store. The in-memory index finds the annotations of an axiom by its
source and target. An index on disk, and a store that implements only `query`, read
all annotations of the term for each of its axioms, so the time grows with the
square of their number. A store can do better by implementing
`RdfRead::annotations_of`.
What the caller holds, such as the axiom that is written or an index in memory, is not part
of `axiom_bytes`. A store may load one term of up to 64 KiB before the mapping refuses it.

`CancellationToken` is caller-owned and checked in CPU loops and before/after
backend/sink awaits. It does not wake a stalled backend operation: drop the
pending read/emission future for prompt cancellation of pending I/O. Backend
implementations must make that drop release their resources. Cancellation and
budget exhaustion return errors, never a successful truncated result.
`ReadError<E>` retains the concrete backend error type.

## Evidence and boundaries

`tests/reverse.rs` checks independent W3C restriction edges, nested restrictions,
inverse/repeated chains, shared annotation targets, recursive annotations,
typing conflicts, malformed lists/descriptors, cycles and cancellation.
`tests/assertion_roundtrip.rs` and `tests/assertion_boundaries.rs` check independent
positive assertion triples, typing conflicts, reserved mapping collisions,
complex assertion classes, annotations, inverse normalization, literal metadata,
resource boundaries and cancellation before output.
`tests/bounds.rs` checks exact successful budgets and one-less failures, oversized
payloads, native backend errors, pending-cursor cleanup and partial-write
cancellation. These are engineering regressions, not an official conformance suite.

The actual public OWL/XML reader is tested separately as a real consumer for
**named axioms**: exact output, bounded read-ahead, awaited destination
backpressure, destination-error propagation, one-byte chunks, cancellation and
late parse errors after partial progress. Its unpublished codec revision is
pinned in the integration harness. Ontology/prefix metadata is handled separately
there; this is not a complex OWL/XML or whole-ontology round-trip claim.

The [property chain fixture](integration-tests/owl-xml/README.md#property-chains-through-owl-2-rl)
verifies a chain and named property domain and range axioms from OWL
Functional Syntax and OWL/XML through the bounded mapper, the N-Triples
writer and the published OWL 2 RL runtime.

Header annotations, import resolution, declaration inference, other class/data
expressions and axiom families, datatype evaluation, global OWL DL/profile
validation, graph syntax parsing/rendering and RDF/XML interchange certification
remain outside the implemented slice. Graph syntax and ontology management belong
to their respective projects. The first release is prepared as Cargo version 0.0.1. The tested-main workflow publishes only after its prepared revision passes all checks.

## Related projects

- [OWL structural model](https://github.com/legra-ai/owl-structural-model)
- [OWL/XML codec](https://github.com/legra-ai/owl-xml-codec)
- [OWL Functional-Style Syntax codec](https://github.com/legra-ai/owl-functional-codec)
- [OWL Manchester Syntax codec](https://github.com/legra-ai/owl-manchester-codec)
- [OWL profile validator](https://github.com/legra-ai/owl-profile-validator)

See the [OWL ecosystem map](https://github.com/legra-ai/owl-structural-model/blob/main/ECOSYSTEM.md).

The locked OWL/XML integration harness also checks a complete document through the model, RDF mapping, reverse mapping and XML writer, preserving nested annotations, all four supported restriction forms, ordered repeated chains and ontology identity.

## Quad index

`index::QuadIndexWriter` and `index::QuadIndex` form the pluggable contract
for whole-graph reverse mapping. A writer accepts quads in any order (plain
RDF documents use the default graph; `GraphScope::Union` merges a dataset)
and seals them into a run sorted by (graph, phase rank, subject): named
`rdf:type` triples first, then every other triple. `roots(graph)` streams one
graph in that order and `group(graph, subject)` seeks one subject's edges,
including the `owl:annotatedSource` backlinks of its reification
descriptors; `outgoing` serves the group without them and `backlinks` only
them. Every entry also has a number: `entry_count()` is the number of
stored entries, `ordinals(graph)` the contiguous range of one graph's
entries, and `entry_at(ordinal)` resolves a number back to its entry. The
reverse mapping keeps one consumed mark per number and walks the numbers at
the end to report left-over triples, so an index must number densely and
serve by number. `spill_directory()` names where a disk-resident index lets
those marks spill; an in-memory index returns `None` and the marks stay in
memory beside it. An index is therefore more than subject-clustered
storage: see "Which route should I implement?" above. `MemoryQuadIndex` is the in-memory implementation: every
distinct term is interned once, entries are fixed-size keys of term ids
renumbered into the run order, and a group seek is a hash lookup of the
subject plus a lookup of its key range (per rank, the first key of every
subject id when the index holds one graph). Its image stores each term as a
tag byte and length-prefixed UTF-8 parts under a BLAKE3 digest. Use it for
documents known to fit in memory; it serves entries in exactly the order a
run file does.

`GovernedQuadIndexWriter` is the default implementation. Its sort is planned
and admitted by a process-wide `sort_governor::SorterHandle` (in memory when
small, spilled otherwise); sealing streams the sorted keys into a run file
with a sparse offset index (one sample per 64 records) for `O(log n)` subject
seeks, written under a temporary name and renamed into place. A run is
derived data and is not synced; its footer carries a BLAKE3 digest of the
body, checked on open, so a run a crash left torn is rejected and rebuilt.
A sealed run of at most `ResidencyLimit` records is loaded into a
`MemoryQuadIndex` when opened, larger runs are served from disk.

`cache::IndexCache` keeps sealed runs in a configurable directory under a
BLAKE3 key over a cheap `InputFingerprint` (canonical path, size, nanosecond
mtime and ctime, device and inode, owner, group and mode, the first and last
1000 bytes) plus the mapper and index format versions. A hit skips parsing
and sorting; eviction keeps the directory within a `CacheBudget` of entries
and bytes, scanning the directory only when the tracked occupancy may
exceed it. Every document entry, a memory index image and its declaration
table, is one record of a single pack file, `documents.pack`, keyed by the
same fingerprint key. The cache scans the record headers once, at its first
document lookup; a lookup is then a map probe and a read is one positional
read through a reused handle, and a publication appends one record. A
record frames the table before the image under a header check, and each
section carries its own BLAKE3 digest, so a lookup of the declarations
reads only the header and the table. A tail torn by a crash ends the scan
and is cut off, and a record whose header or section fails its check is
forgotten and rebuilt. Eviction counts each record as an entry, oldest
first among records and files alike, and rewrites the pack without the
evicted records; a pack whose forgotten and superseded records take as
much room as the live ones is rewritten too.

`index::IndexedGraph` serves one graph of any `QuadIndex` as an `RdfRead`:
subject-bound patterns seek the subject group, `(?, owl:annotatedSource, x)`
seeks the backlinks under `x`, and the full scan streams the graph in index
order. A `QuadIndex` serves each entry as a `ServedEntry` at its ordinal:
`MemoryQuadIndex` lends the terms it interned, so a served row is three
references into the document's term tables; a disk-resident run shares the
triple it decoded. `index::GraphDocumentReader` runs the whole-document reverse mapping
over it and tags each entry with its source graph (`GraphEntry`), so quad
readers (TriG, N-Quads, JSON-LD datasets) can feed the index directly; index a
dataset with `GraphScope::Union` to map the union of its graphs.

The reverse mapping also reads `owl:inverseOf`, `owl:equivalentProperty`,
`owl:propertyDisjointWith`, `owl:sameAs`, `owl:differentFrom`, and the
`owl:AllDisjointProperties` and `owl:AllDifferent` descriptors (Mapping
Tables 16 and 17), typing property operands by their declarations.
Forward mapping writes `SameIndividual` as `owl:sameAs` and
`DifferentIndividuals` as `owl:differentFrom` (two operands) or an
`owl:AllDifferent` descriptor with `owl:members` (more), following Table 1.
`SameIndividual` over n > 2 operands becomes the pairwise chain
`a1 owl:sameAs a2 . … an-1 owl:sameAs an`, each main triple reified with the
axiom annotations; it reads back as n-1 binary axioms, not the n-ary one.
Property relations map the same way: `InverseObjectProperties` to
`owl:inverseOf`, equivalent object and data properties to the
`owl:equivalentProperty` pairwise chain, and disjoint object and data
properties to `owl:propertyDisjointWith` (two operands) or an
`owl:AllDisjointProperties` descriptor with `owl:members` (more). Equivalent
properties over n > 2 operands read back as n-1 binary axioms.

## FIBO to Manchester syntax

`examples/fibo_to_manchester` maps a whole ontology closure. Pass 1 parses
each RDF/XML document once (`rdf-xml-codec`) into its declaration table and,
for a document up to 64 MiB, its `MemoryQuadIndex`; both are cached as
one checked record of the cache's pack file. A larger document is indexed by the sort
governor into a cached governed run. Pass 2 loads each index, maps it typed
by the united table through `CoveringDeclarations`, and writes it with
`owl-manchester-codec`. Documents run in parallel on half the hardware
threads, largest first. An
annotation assertion about an entity whose frame the writer has closed
reopens the frame with the entity's declaration. `benches/fibo/SOURCE.md`
pins the corpus; `benches/fibo/fetch.sh` rebuilds and verifies it.

### Performance

FIBO `master_2026Q3` with its OMG Commons, LCC and MVF closure: 557 RDF/XML
documents, 89 MB. Apple M3 Max, 16 cores, 128 GiB, macOS; the machine was
shared with other builds (load average 12-19 during the runs), which
makes wall time noisy: compare instructions retired across runs, and wall
time only within a round. Each figure is the median of five rounds; a round
runs our cold case, our warm case and horned-owl back to back, on the
same thread pool, under
`/usr/bin/time -l` (wall time, peak resident set, instructions retired,
which count kernel work too). OWLAPI ran twice, earlier, at load average
23-61. Our figures include the OWL 2 DL consumption check (Mapping §3):
every triple an item's decode reads is marked in a bit per index entry,
unused blank class expressions and data ranges are translated, and one walk
over the marks reports each leftover triple as `MappingError::Unconsumed`;
it finds no leftover on this corpus.

| Converter | Wall | Peak RSS | Instructions | Written |
|---|---:|---:|---:|---:|
| owl-rdf-mapping, warm cache | 0.13 s | 49 MiB | 7.4 G | 271,818 items |
| owl-rdf-mapping, cold cache | 0.21 s | 57 MiB | 12.4 G | 271,818 items |
| horned-owl 7.1 (`--horned`, parse + Manchester) | 0.20 s | 60 MiB | 13.2 G | 158,768 items |
| OWLAPI 5.5.1, Java 22 (`benches/fibo/owlapi`) | 22-47 s | 2.4-3.8 GiB | 405 G | 260,817 axioms |

Of the cold run's busy samples, about a quarter (about 3.0 G
instructions) parse RDF/XML in `rdf-xml-codec` 0.0.10 and about a seventh
(about 1.8 G) render Manchester syntax in
`owl-manchester-codec`; the rest is indexing, the cache and the reverse
mapping.

Cold means an empty cache directory: every document is parsed and indexed.
Warm means a second run on the same cache: declaration tables and indexes
are loaded from their images. horned-owl has no cache, so each of its runs
parses everything. OWLAPI's time goes to loading: with the whole closure in
one manager it repeatedly orders the loaded ontologies by their identifiers.
The corpus files stay in the operating system's page cache in every run.

