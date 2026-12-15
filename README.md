# owl-rdf-mapping

Implement both directions of [OWL 2 Mapping to RDF Graphs, Second Edition](https://www.w3.org/TR/owl2-mapping-to-rdf/). Verify RDF/XML interchange against [OWL 2 Conformance](https://www.w3.org/TR/owl2-conformance/). Keep graph syntax and ontology management in their respective projects.

## Available forward mapping

`map_named_axiom` maps unannotated declarations of all six OWL entity kinds,
subclass axioms between named classes, and positive class and object-property
assertions on named individuals. Inverse object-property assertions reverse
the endpoints of the named predicate. It follows Table 1 of the
[11 December 2012 Mapping Recommendation](https://www.w3.org/TR/2012/REC-owl2-mapping-to-rdf-20121211/#Mapping_from_the_Structural_Specification_to_RDF_Graphs).
It returns one shared RDF triple and a caller-supplied origin token. The
caller chooses a destination graph. Equal triples from different ontology
sources can retain distinct origins.

This operation is synchronous and axiom-local. It returns a typed refusal
for annotations, complex class operands, anonymous individuals, and other
axiom families. No blank-node allocation is needed for the supported inputs.
Reverse mapping, ontology headers, restrictions, and annotation reification
require further mapping slices.

## Standards and conformance targets

The shared RDF stack targets full [RDF 1.1](https://www.w3.org/TR/rdf11-concepts/) and
[RDF 1.2](https://www.w3.org/TR/rdf12-concepts/) support. Each RDF codec will
track applicable syntax, processing and round-trip evidence separately by
revision. Use pinned specification snapshots and official test suites, and
record draft revisions and unsupported cases explicitly. OWL codecs and
validators follow their OWL 2 specifications. The mapper owns conversion
between OWL structural values and RDF graphs.

These are implementation targets. Conformance will be reported with test evidence.

## Related projects

- [rdf-line-codec](https://github.com/legra-ai/rdf-line-codec)
- [rdf-turtle-codec](https://github.com/legra-ai/rdf-turtle-codec)
- [rdf-xml-codec](https://github.com/legra-ai/rdf-xml-codec)
- [rdf-jsonld-codec](https://github.com/legra-ai/rdf-jsonld-codec)
- [rdf-rdfa-codec](https://github.com/legra-ai/rdf-rdfa-codec)
- [owl-functional-codec](https://github.com/legra-ai/owl-functional-codec)
- [owl-xml-codec](https://github.com/legra-ai/owl-xml-codec)
- [owl-manchester-codec](https://github.com/legra-ai/owl-manchester-codec)
- [owl-profile-validator](https://github.com/legra-ai/owl-profile-validator)

See the [OWL ecosystem map](https://github.com/legra-ai/owl-structural-model/blob/main/ECOSYSTEM.md).
