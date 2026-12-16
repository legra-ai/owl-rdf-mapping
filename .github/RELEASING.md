# Release policy

Cargo is the version authority. The active [CI workflow](workflows/ci.yml)
uses the shared tested-main release writer and publisher, pinned to the same
reviewed revision used by the OWL structural model.

The first publishable Cargo version is 0.0.1. The shared planner preserves the
current version when no release tag exists; it does not invent the initial
version. This patch initializes the former 0.0.0 unpublished scaffold. Later
alpha releases plan and prepare patch bumps automatically, including features
and breaking changes. Keep accurate Conventional Commit breaking markers.
Minor and major releases require explicit owner approval of the exact version
and scope; do not request them for ordinary alpha maintenance.

Preparation is read-only outside main. On main, the release writer selects the
revision and Cargo version; CI checks that revision, including the XML consumer, OWL RL pipeline, and freshly extracted Cargo
package. The unpublished integration workspace member uses the root
`Cargo.lock` so the release writer updates the mapper version for both checks
in the same commit. The mapper is the default workspace member and the only
crate selected for packaging and publication.
Only after those checks pass may the publisher tag that same revision and
publish the same crate version. The GitHub release remains a draft until
registry publication succeeds. No manual tagging or direct Cargo publishing
replaces this workflow.

Required standard organization secrets are CRATES_IO_TOKEN,
RELEASE_WRITER_APP_ID and RELEASE_WRITER_APP_KEY, selected for this repository.
Their values are never copied into source or logs. The release-writer App must
also cover this repository.
