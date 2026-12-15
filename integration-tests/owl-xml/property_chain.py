# /// script
# requires-python = ">=3.13,<3.14"
# dependencies = ["owlrl-turbo>=0.2.0a14,<0.3"]
# ///
"""Verify OWL 2 RL property chain inference through two OWL document codecs."""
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


def mapped_schema(syntax):
    return check_output(
        [
            "cargo", "run", "--quiet", "--locked", "--manifest-path", str(MANIFEST),
            "--example", "property_chain", "--", syntax,
        ],
        text=True,
    )


def closes(schema, edges):
    dataset = Dataset().parse(data=schema + edges, format="nt")
    assert not bool(dataset.query(QUERY)), "goal accidentally asserted in fixture"
    return bool(expand(dataset, inference="owlrl").query(QUERY))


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


if __name__ == "__main__":
    main()
