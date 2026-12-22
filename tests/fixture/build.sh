#!/usr/bin/env bash
# Builds rosetta-fixture.jar: a tiny Fabric mod (one block, one item, two recipes, some Java) for the self-test.
# The stubs only give javac the shapes it needs; they never go in the jar. Needs a JDK 21+.
set -euo pipefail
cd "$(dirname "$0")"
OUT="${1:-build}"
rm -rf "$OUT" && mkdir -p "$OUT/stubs" "$OUT/classes"
javac --release 21 -nowarn -d "$OUT/stubs" $(find stubs -name '*.java')
javac --release 21 -nowarn -cp "$OUT/stubs" -d "$OUT/classes" $(find src -name '*.java')
jar --create --file "$OUT/rosetta-fixture.jar" -C "$OUT/classes" . -C resources .
echo "$OUT/rosetta-fixture.jar"
