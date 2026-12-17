# FIBO benchmark corpus

`examples/fibo_to_manchester` converts every RDF/XML document of a FIBO
release, together with its imports closure, to Manchester syntax.

## FIBO

- Release: `master_2026Q3`
- Commit: `2d73435a4419b66b7c9f44cb9763e35fe8ac7890`
- Source: <https://codeload.github.com/edmcouncil/fibo/tar.gz/2d73435a4419b66b7c9f44cb9763e35fe8ac7890>
- 296 `.rdf` documents

## Imports closure

FIBO imports the OMG Commons, LCC and MVF ontologies
(<https://www.omg.org/spec/Commons/>, <https://www.omg.org/spec/LCC/>,
<https://www.omg.org/spec/MVF/>). The measured run placed their current
releases beside FIBO: 26 Commons, 231 LCC (`Countries`, `Languages`; the
older `1.x` snapshots left out) and 5 MVF documents, 557 documents in all.
Without them the closure's declarations are missing and some 40,000 roots
are refused for want of typing.

## Running

```sh
cargo run --release --example fibo_to_manchester -- <corpus-dir> <out-dir> <cache-dir>
cargo run --release --example fibo_to_manchester -- <corpus-dir> <out-dir> <cache-dir> --horned
```

The first run of a cache directory is cold (every document parsed and
indexed); later runs are warm (indexes and declaration tables served from
the cache).
