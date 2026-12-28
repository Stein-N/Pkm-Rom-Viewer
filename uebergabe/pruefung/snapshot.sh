#!/bin/bash
# snapshot.sh <probe.exe> <out folder> <small|switch|3ds>
# Writes asset list and data export of every finished game, plus hashes, to compare two builds.
probe=$1; out=$2; part=$3
G=${GAMES:-/e/PkmViewer/Games}  # folder with gb, gba, nds, switch and 3ds
mkdir -p "$out"
one() {
  probe=$1; out=$2; game=$3
  n=$(basename "$game" | sed 's/[^A-Za-z0-9._-]/_/g')
  "$probe" assets "$game" > "$out/$n.assets" 2> "$out/$n.assets.err" || echo "assets failed: $n"
  mkdir -p "$out/$n.data"
  "$probe" data-export "$game" "$out/$n.data" > "$out/$n.log" 2>&1 || echo "no data: $n: $(tail -1 "$out/$n.log")"
  (cd "$out/$n.data" && find . -type f -print0 | sort -z | xargs -0 -r sha256sum) > "$out/$n.sha"
  echo "$n: $(wc -l < "$out/$n.assets") assets, $(wc -l < "$out/$n.sha") files"
}
export -f one
case $part in
  small) find $G/gb $G/gba $G/nds -type f -print0 | xargs -0 -P 1 -I{} bash -c 'one "$@"' _ "$probe" "$out" {} ;;
  # Large games one after another because of the memory
  switch) for g in "$G"/switch/*/; do one "$probe" "$out" "${g%/}"; done ;;
  3ds) for g in "$G"/3ds/*.cci; do one "$probe" "$out" "$g"; done ;;
esac
