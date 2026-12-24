#!/usr/bin/env bash
# Fetch the update manifest of an earlier release, to carry one app's entries over from it.
#
#   scripts/previous-manifest.sh <vX.Y.Z> <desktop|android> <owner/repo> <out-dir> [<public-key.pem>]
#
# Downloads native-latest.json and native-latest.json.sig of that release into <out-dir>, checks
# the signature with the committed release public key, and checks that the version of the app being
# carried over (the second argument) is X.Y.Z, so it is that app's build from that release. Needs
# no secret and no token. Used by
# native-build-release.yml and release.yml; tested by .github/scripts/test-combine-release.sh.
set -euo pipefail

die() { echo "previous-manifest: $*" >&2; exit 1; }
[ $# -ge 4 ] || die "usage: $0 <vX.Y.Z> <desktop|android> <owner/repo> <out-dir> [<public-key.pem>]"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
tag="$1" app="$2" repo="$3" out="$4" key="${5:-$here/../packaging/update-signing-key.pub.pem}"
[[ "$tag" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] \
  || die "tag $(printf %q "$tag") is not vX.Y.Z"
[[ "$app" == desktop || "$app" == android ]] || die "$(printf %q "$app") is not desktop or android"
[[ "$repo" =~ ^[A-Za-z0-9-]+/[A-Za-z0-9._-]+$ ]] || die "repository $(printf %q "$repo") is not owner/name"

mkdir -p "$out"
for name in native-latest.json native-latest.json.sig; do
  curl -fsSL --proto '=https' --connect-timeout 10 --max-time 60 --retry 3 -o "$out/$name" \
    "https://github.com/$repo/releases/download/$tag/$name" || die "can't download $name of $tag"
done
"$here/manifest-signature.sh" verify "$key" "$out/native-latest.json"
python3 -I - "$out/native-latest.json" "${tag#v}" "$app" <<'PYTHON' || die "the $app build in the manifest on $tag is not ${tag#v}"
import json, sys

manifest = json.load(open(sys.argv[1]))
version = manifest["version"]
if sys.argv[3] == "android":
    [apk] = [a for a in manifest["artifacts"] if a.get("kind") == "apk"]
    version = apk.get("version") or version
sys.exit(0 if version == sys.argv[2] else 1)
PYTHON
