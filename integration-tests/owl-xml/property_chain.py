# /// script
# requires-python = ">=3.13,<3.14"
# dependencies = ["owlrl-turbo>=0.2.0a14,<0.3"]
# ///
"""Verify property-chain and domain/range inference through two OWL codecs."""
from pathlib import Path
from subprocess import check_output

from owlrl_turbo import expand
from rdflib_turbo import Dataset


MANIFEST = Path(__file__).with_name("Cargo.toml")
EDGES = (
    "<urn:a> <urn:p> <urn:b> .\n"
    "<urn:b> <urn:q> <urn:c> .\n"
    "<urn:c> <urn:p> <urn:d> .\n"
)
QUERY = "ASK { <urn:a> <urn:out> <urn:d> }"


def mapped_schema(syntax, fixture="chain"):
    return check_output(
        [
            "cargo", "run", "--quiet", "--locked", "--manifest-path", str(MANIFEST),
            "--example", "property_chain", "--", syntax, fixture,
        ],
        text=True,
    )


def closes(schema, edges):
    dataset = Dataset().parse(data=schema + edges, format="nt")
    assert not bool(dataset.query(QUERY)), "goal accidentally asserted in fixture"
    return bool(expand(dataset, inference="owlrl").query(QUERY))


def check_domain_range(syntax):
    schema = mapped_schema(syntax, "domain-range")
    dataset = Dataset().parse(data=schema + "<urn:a> <urn:p> <urn:b> .\n", format="nt")
    expected = (
        "ASK { <urn:a> a <urn:Domain> }",
        "ASK { <urn:b> a <urn:Range> }",
    )
    for query in expected:
        assert not bool(dataset.query(query)), f"{syntax} fixture asserted {query}"
    result = expand(dataset, inference="owlrl")
    for query in expected:
        assert bool(result.query(query)), f"{syntax} failed to infer {query}"
    for reversed_query in (
        "ASK { <urn:b> a <urn:Domain> }",
        "ASK { <urn:a> a <urn:Range> }",
    ):
        assert not bool(result.query(reversed_query)), f"{syntax} inferred {reversed_query}"

    unrelated = Dataset().parse(data=schema + "<urn:a> <urn:q> <urn:b> .\n", format="nt")
    unrelated_result = expand(unrelated, inference="owlrl")
    for query in expected:
        assert not bool(unrelated_result.query(query)), f"{syntax} inferred {query} for unrelated predicate"
    print(f"{syntax}: domain and range goals and negative controls pass")


def main():
    links = EDGES.splitlines(keepends=True)
    for syntax in ("functional", "xml"):
        schema = mapped_schema(syntax)
        assert closes(schema, EDGES), f"{syntax} failed to derive the chain goal"
        for index in range(len(links)):
            incomplete = "".join(links[:index] + links[index + 1 :])
            assert not closes(schema, incomplete), (
                f"{syntax} derived the goal without link {index + 1}"
            )
        print(f"{syntax}: chain goal and all three missing-link controls pass")
        check_domain_range(syntax)


if __name__ == "__main__":
    main()
