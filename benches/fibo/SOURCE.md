# FIBO benchmark corpus

`examples/fibo_to_manchester` converts every RDF/XML document of a FIBO
release, together with its imports closure, to Manchester syntax.
`fetch.sh <dest>` rebuilds the corpus and checks all 557 documents against
`corpus.sha256` (SHA-256 per file, paths relative to `<dest>`).

## Sources

| Part | Repository | Commit | Documents |
|---|---|---|---|
| FIBO `master_2026Q3` | `edmcouncil/fibo` (public) | `2d73435a4419b66b7c9f44cb9763e35fe8ac7890` | 296 |
| OMG Commons `20250801` | `ObjectManagementGroup/Commons` (private) | `a5b6f85bcca76c363e3259f88519e7b7e1fdff8c` | 24 |
| OMG LCC `20211101` | `ObjectManagementGroup/LCC` (private) | `fe9b03e281dff6fe30c477e1a0da433c7a460bfb` | 232 |
| OMG MVF `20251101` | `ObjectManagementGroup/MVF` (private) | `3f3da8839ccf3a25751c045de3f87e536aaf5714` | 5 |

- FIBO is the whole repository tree at the commit, from
  <https://codeload.github.com/edmcouncil/fibo/tar.gz/2d73435a4419b66b7c9f44cb9763e35fe8ac7890>
  (archive SHA-256 `3afaa6c1906b4721d79c3629bd9916399c33401af93eab5659d02b22f9769a6a`).
- The OMG ontologies are placed under `omg/Commons`, `omg/LCC` and `omg/MVF`.
  LCC's frozen `1.0`, `1.1` and `1.2` snapshot directories are left out:
  FIBO imports only the current release.

FIBO imports Commons, LCC and MVF. Without them the closure's declarations
are missing and some 40,000 roots are refused for want of typing.

## What is not publicly scriptable

No public source serves the OMG part to a script:

- The three OMG GitHub repositories are private. `fetch.sh` uses
  `gh api repos/ObjectManagementGroup/<name>/tarball/<commit>` when the
  caller's GitHub account can read them.
- The same files are published under <https://www.omg.org/spec/Commons/>,
  <https://www.omg.org/spec/LCC/> and <https://www.omg.org/spec/MVF/>
  (version IRIs `.../Commons/20250801/`, `.../LCC/20211101/`,
  `.../MVF/20251101/`), but www.omg.org answers scripted clients with a
  Cloudflare `403` challenge (checked 2026-12-17, with and without a browser
  user agent and `Accept: application/rdf+xml`).
- The EDM Council FIBO bundles on spec.edmcouncil.org (`prod.rdf.zip`,
  `dev.rdf.zip` of `master/2026Q3`) contain FIBO only, not the OMG imports.

Without GitHub access, download the three specifications from www.omg.org in
a browser into `<omg-download>/{Commons,LCC,MVF}` with the repository layout
above and run `fetch.sh <dest> <omg-download>`. The manifest decides: every
document must match byte for byte.

## Running

```sh
benches/fibo/fetch.sh <corpus-dir>
cargo run --release --example fibo_to_manchester -- <corpus-dir> <out-dir> <cache-dir>
cargo run --release --example fibo_to_manchester -- <corpus-dir> <out-dir> <cache-dir> --horned
```

The first run of a cache directory is cold: every document is parsed once,
into its declaration table and its in-memory index, and both are cached.
Later runs are warm: both are loaded from the cache.

## OWLAPI 5

`owlapi/fetch.sh <jar-dir>` downloads OWLAPI 5.5.1 and the jars it needs
from Maven Central, verified against `owlapi/jars.sha256`.
`owlapi/FiboToManchester.java` loads every document into one
`OWLOntologyManager`, resolving imports from the corpus only (an
`AutoIRIMapper` over it; every other IRI is refused, so nothing is fetched),
and saves each ontology in Manchester syntax.

```sh
benches/fibo/owlapi/fetch.sh <jar-dir>
javac -d <class-dir> -cp '<jar-dir>/*' benches/fibo/owlapi/FiboToManchester.java
java -cp '<jar-dir>/*:<class-dir>' FiboToManchester <corpus-dir> <out-dir>
```
