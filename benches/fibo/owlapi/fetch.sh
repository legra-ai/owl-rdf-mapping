#!/usr/bin/env bash
# Download OWLAPI 5.5.1 and the runtime dependencies the FIBO loader uses
# from Maven Central into <dir>, each verified against jars.sha256.
#
# Usage: benches/fibo/owlapi/fetch.sh <dir>
set -u -o pipefail

readonly CENTRAL="https://repo1.maven.org/maven2"
# group:artifact:version of every jar on the loader's class path.
readonly JARS=(
    net.sourceforge.owlapi:owlapi-distribution:5.5.1
    javax.inject:javax.inject:1
    com.github.ben-manes.caffeine:caffeine:3.1.8
    com.google.guava:guava:33.0.0-jre
    com.google.guava:failureaccess:1.0.2
    org.slf4j:slf4j-api:2.0.11
    org.slf4j:slf4j-nop:2.0.11
    commons-io:commons-io:2.15.1
    org.apache.commons:commons-rdf-api:0.5.0
    org.tukaani:xz:1.9
    com.github.vsonnier:hppcrt:0.7.5
    org.eclipse.rdf4j:rdf4j-model:5.0.2
    org.eclipse.rdf4j:rdf4j-model-api:5.0.2
    org.eclipse.rdf4j:rdf4j-model-vocabulary:5.0.2
    org.eclipse.rdf4j:rdf4j-rio-api:5.0.2
    org.eclipse.rdf4j:rdf4j-rio-languages:5.0.2
    org.eclipse.rdf4j:rdf4j-rio-datatypes:5.0.2
    org.eclipse.rdf4j:rdf4j-common-annotation:5.0.2
    org.eclipse.rdf4j:rdf4j-common-exception:5.0.2
    org.eclipse.rdf4j:rdf4j-common-io:5.0.2
    org.eclipse.rdf4j:rdf4j-common-iterator:5.0.2
    org.eclipse.rdf4j:rdf4j-common-text:5.0.2
    org.eclipse.rdf4j:rdf4j-common-xml:5.0.2
)

here=$(cd "$(dirname "$0")" && pwd) || { printf 'cannot resolve script directory\n' >&2; exit 1; }
readonly MANIFEST="$here/jars.sha256"

fail() {
    printf 'owlapi/fetch.sh: %s\n' "$1" >&2
    exit 1
}

# The Maven Central path of group:artifact:version.
jar_path() {
    local group artifact version
    IFS=: read -r group artifact version <<<"$1" || return 1
    printf '%s/%s/%s/%s-%s.jar\n' "${group//.//}" "$artifact" "$version" "$artifact" "$version"
}

main() {
    if (( $# != 1 )); then
        printf 'usage: %s <dir>\n' "$0" >&2
        return 2
    fi
    local dir=$1 coordinate path name
    mkdir -p "$dir" || fail "creating $dir failed"
    for coordinate in "${JARS[@]}"; do
        path=$(jar_path "$coordinate") || fail "bad coordinate $coordinate"
        name=${path##*/}
        if [[ -f "$dir/$name" ]]; then
            continue
        fi
        curl -sSfL -o "$dir/$name.partial" "$CENTRAL/$path" || fail "downloading $coordinate failed"
        mv "$dir/$name.partial" "$dir/$name" || fail "placing $name failed"
    done
    if [[ ! -f "$MANIFEST" ]]; then
        fail "$MANIFEST is missing"
    fi
    if ! (cd "$dir" && shasum -a 256 --quiet -c "$MANIFEST"); then
        fail "jars differ from $MANIFEST"
    fi
    printf '%s: %d jars verified\n' "$dir" "${#JARS[@]}"
}

main "$@"
