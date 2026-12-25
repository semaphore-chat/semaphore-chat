#!/usr/bin/env bash
# Tests which stories ui-review.sh renders a second time (ui-review-report.py differing and jobs)
# on stand-in shot files. No image, no Docker, no network.
#
#   native/scripts/test-ui-review-second-render.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail() { echo "test-ui-review-second-render: $*" >&2; exit 1; }

sizes=desktop:2:2,phone:1:2
mkdir -p "$work"/{base,head}/{desktop,phone}
shot() { printf '%s' "$3" >"$work/$1/$2.png"; } # <side> <size/story> <content>
for size in desktop phone; do
  shot base "$size/same" a; shot head "$size/same" a
  shot base "$size/removed" a
  shot head "$size/new" a
done
shot base desktop/one-size a; shot head desktop/one-size a
shot base phone/one-size a; shot head phone/one-size b
shot base desktop/unrendered a
shot base phone/unrendered a
printf '%s\n' same one-size removed unrendered >"$work/base.txt"
printf '%s\n' same one-size new unrendered >"$work/head.txt"

args=(--base-stories "$work/base.txt" --head-stories "$work/head.txt" --sizes "$sizes"
  --base-dir "$work/base" --head-dir "$work/head")
python3 "$here/ui-review-report.py" differing "${args[@]}" --out "$work/again.txt" >/dev/null
[ "$(cat "$work/again.txt")" = one-size ] \
  || fail "expected only one-size to be rendered again, got: $(tr '\n' ' ' <"$work/again.txt")"

# <story> <size> of the jobs that name a second render.
twice() { awk -F'\t' '$5 != "absent" { print $1 " " $2 }' "$work/jobs.tsv" | sort | tr '\n' ';'; }
python3 "$here/ui-review-report.py" jobs "${args[@]}" --head2-dir "$work/head2" \
  --head2-stories "$work/again.txt" --out "$work/jobs.tsv" >/dev/null
[ "$(twice)" = "one-size desktop;one-size phone;" ] || fail "jobs name a second render for: $(twice)"
[ "$(wc -l <"$work/jobs.tsv")" -eq 10 ] || fail "every story still has a job per size"
python3 "$here/ui-review-report.py" jobs "${args[@]}" --head2-dir "$work/head2" \
  --out "$work/jobs.tsv" >/dev/null
[ "$(twice | tr ';' '\n' | grep -c .)" -eq 8 ] || fail "without --head2-stories every head shot is rendered twice"

echo "test-ui-review-second-render: ok"
