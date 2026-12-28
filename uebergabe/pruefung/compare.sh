#!/bin/bash
# compare.sh <old out> <new out>: finished games whose assets or exported data differ
old=$1; new=$2; same=0
for f in "$old"/*.sha; do
  n=$(basename "$f" .sha)
  [ -e "$new/$n.sha" ] || { echo "MISSING $n"; continue; }
  if cmp -s "$old/$n.assets" "$new/$n.assets" && cmp -s "$f" "$new/$n.sha"; then same=$((same + 1)); continue; fi
  echo "DIFFERENT $n: $(diff "$old/$n.assets" "$new/$n.assets" | grep -c '^[<>]') asset lines, $(diff "$f" "$new/$n.sha" | grep -c '^[<>]') file lines"
  diff "$f" "$new/$n.sha" | grep '^[<>]' | head -4
done
echo "$same unchanged"
