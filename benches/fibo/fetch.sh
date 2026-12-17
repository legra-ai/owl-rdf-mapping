#!/usr/bin/env bash
# Rebuild the FIBO benchmark corpus in <dest> and verify every RDF/XML
# document against corpus.sha256. See SOURCE.md for the sources.
#
# Usage: benches/fibo/fetch.sh <dest> [<omg-download>]
#
# FIBO is fetched from GitHub's public archive of the pinned commit. The OMG
# Commons, LCC and MVF repositories are private; they are fetched through
# `gh api` when the caller's GitHub account can read them, or copied from
# <omg-download>/{Commons,LCC,MVF} when they were downloaded by hand from
# www.omg.org (see SOURCE.md). Either way the result must match the
# manifest byte for byte.
set -u -o pipefail

readonly FIBO_REPO="edmcouncil/fibo"
readonly FIBO_COMMIT="2d73435a4419b66b7c9f44cb9763e35fe8ac7890"
readonly FIBO_ARCHIVE_SHA256="3afaa6c1906b4721d79c3629bd9916399c33401af93eab5659d02b22f9769a6a"
readonly OMG_SOURCES=(
    "Commons a5b6f85bcca76c363e3259f88519e7b7e1fdff8c"
    "LCC fe9b03e281dff6fe30c477e1a0da433c7a460bfb"
    "MVF 3f3da8839ccf3a25751c045de3f87e536aaf5714"
)
# LCC keeps frozen 1.x snapshots beside the current release; FIBO imports
# only the current one.
readonly LCC_SNAPSHOTS=("1.0" "1.1" "1.2")

here=$(cd "$(dirname "$0")" && pwd) || { printf 'cannot resolve script directory\n' >&2; exit 1; }
readonly MANIFEST="$here/corpus.sha256"

fail() {
    printf 'fetch.sh: %s\n' "$1" >&2
    exit 1
}

sha256_of() {
    local digest
    digest=$(shasum -a 256 "$1") || return 1
    printf '%s\n' "${digest%% *}"
}

# Extract a gzip tarball whose single top directory is stripped into $2.
unpack() {
    local archive=$1 target=$2
    rm -rf "$target" || return 1
    mkdir -p "$target" || return 1
    tar -xzf "$archive" -C "$target" --strip-components 1
}

fetch_fibo() {
    local dest=$1 archive="$1/.downloads/fibo.tar.gz" digest
    curl -sSfL -o "$archive" \
        "https://codeload.github.com/$FIBO_REPO/tar.gz/$FIBO_COMMIT" \
        || fail "downloading FIBO $FIBO_COMMIT failed"
    digest=$(sha256_of "$archive") || fail "hashing $archive failed"
    if [[ "$digest" != "$FIBO_ARCHIVE_SHA256" ]]; then
        fail "FIBO archive digest $digest, expected $FIBO_ARCHIVE_SHA256"
    fi
    unpack "$archive" "$dest/fibo" || fail "unpacking FIBO failed"
}

# Fetch one OMG repository at its commit into <dest>/omg/<name>, from
# <omg-download>/<name> when that is given.
fetch_omg() {
    local dest=$1 download=$2 name=$3 commit=$4 archive="$1/.downloads/$3.tar.gz"
    local manual="$download/$name"
    if [[ -n "$download" ]]; then
        [[ -d "$manual" ]] || fail "$manual is missing"
        rm -rf "$dest/omg/$name" || fail "clearing omg/$name failed"
        mkdir -p "$dest/omg" || fail "creating omg failed"
        cp -R "$manual" "$dest/omg/$name" || fail "copying $manual failed"
        return 0
    fi
    if ! gh api "repos/ObjectManagementGroup/$name/tarball/$commit" >"$archive"; then
        fail "ObjectManagementGroup/$name is not readable with gh; download it from www.omg.org and pass the download directory (SOURCE.md)"
    fi
    unpack "$archive" "$dest/omg/$name" || fail "unpacking $name failed"
}

main() {
    if (( $# < 1 || $# > 2 )); then
        printf 'usage: %s <dest> [<omg-download>]\n' "$0" >&2
        return 2
    fi
    local dest=$1 download=${2:-} source snapshot
    mkdir -p "$dest/.downloads" || fail "creating $dest failed"
    fetch_fibo "$dest"
    for source in "${OMG_SOURCES[@]}"; do
        # shellcheck disable=SC2086 # name and commit are two words
        fetch_omg "$dest" "$download" $source
    done
    for snapshot in "${LCC_SNAPSHOTS[@]}"; do
        rm -rf "$dest/omg/LCC/$snapshot" || fail "removing LCC $snapshot failed"
    done
    rm -rf "$dest/.downloads" || fail "removing downloads failed"
    local listed actual
    listed=$(wc -l <"$MANIFEST") || fail "reading $MANIFEST failed"
    actual=$(cd "$dest" && find . -name '*.rdf' | wc -l) || fail "counting documents failed"
    if (( listed != actual )); then
        fail "$actual RDF/XML documents, manifest lists $listed"
    fi
    if ! (cd "$dest" && shasum -a 256 --quiet -c "$MANIFEST"); then
        fail "documents differ from $MANIFEST"
    fi
    printf '%s: %d documents verified\n' "$dest" "$actual"
}

main "$@"
