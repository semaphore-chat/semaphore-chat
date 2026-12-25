#!/usr/bin/env bash
# Check the Windows installer on Linux, without Windows.
#
#   native/scripts/test-package-windows.sh [--in-image]
#
# What it proves, inside native/docker/Dockerfile.nsis (stock Debian NSIS 3.08):
#   - installer.nsi compiles with warnings as errors (-WX) for two versions, one of them a
#     semver prerelease whose file-version resource needs zero-padding;
#   - package-windows.sh names the artifact Semaphore-Chat-Native-Setup-<version>-x64.exe and
#     writes a sha256sum-format .sha256 that verifies;
#   - 7z lists the exe, the third-party licences and the uninstaller inside the installer;
#   - nothing is shared with the Electron app: folder and uninstaller names, the move out of the
#     old folder, no uninstaller ever run, shortcuts read before they are replaced or deleted;
#   - every registry key written by the install section is deleted by the uninstall section,
#     every shortcut created is deleted, each installed file has its own Delete (never a recursive delete),
#     the user's data directory is never touched, and semaphore:// is registered with -- "%1"
#     (the same command as links.rs::open_command), the uninstaller recognising that form and the
#     older "%1" one as its own;
#   - the script uses only stock NSIS plug-ins (no nsProcess/WinShell/StdUtils/SpiderBanner).
#
# It cannot install or run the installer: that needs Windows, and is the checklist in
# native/docs/packaging.md ("Windows installer", "After merge: check on the Windows runner").
# NSIS text is matched literally below, so $VARS must not expand here.
# shellcheck disable=SC2016
set -euo pipefail

NATIVE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT="$(cd "$NATIVE_DIR/.." && pwd)"
SCRIPT="$NATIVE_DIR/packaging/windows/installer.nsi"
PACKAGE="$NATIVE_DIR/scripts/package-windows.sh"
LINKS_RS="$NATIVE_DIR/crates/semaphore-platform-desktop/src/links.rs"

die() { echo "test-package-windows: $*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Compile and check the native client's Windows installer in a Linux container.

Usage: scripts/test-package-windows.sh [--in-image]

  --in-image   Run the checks here; the outer script runs them in
               native/docker/Dockerfile.nsis with no network.
EOF
}

IN_IMAGE=0
case "${1:-}" in
  -h|--help) usage; exit 0 ;;
  --in-image) IN_IMAGE=1 ;;
  # Pulls or builds the NSIS image, prints its tag and tests nothing (native-images.yml).
  --print-image) IN_IMAGE=print ;;
  "") ;;
  *) die "unknown argument '$1' (try --help)" ;;
esac

if [ "$IN_IMAGE" != 1 ]; then
  command -v docker >/dev/null 2>&1 || die "docker is required"
  tag="$(sha256sum "$NATIVE_DIR/docker/Dockerfile.nsis" | cut -c1-12)"
  IMAGE="semaphore-native-nsis:$tag"
  # shellcheck source=image-cache.sh
  . "$NATIVE_DIR/scripts/image-cache.sh"
  if ! native_image_fetch "$IMAGE"; then
    echo "test-package-windows: building $IMAGE (first use of the NSIS image) ..." >&2
    native_image_build "$IMAGE" -f "$NATIVE_DIR/docker/Dockerfile.nsis" "$NATIVE_DIR"
  fi
  if [ "$IN_IMAGE" = print ]; then echo "$IMAGE"; exit 0; fi
  exec docker run --rm --init \
    --network none \
    --user "$(id -u):$(id -g)" \
    -v "$ROOT:$ROOT" \
    -w "$NATIVE_DIR" \
    -e "HOME=/tmp" \
    "$IMAGE" "$NATIVE_DIR/scripts/test-package-windows.sh" --in-image
fi

# ---- Inside the NSIS image ------------------------------------------------------------------

[ -f "$SCRIPT" ] || die "missing $SCRIPT"
[ -x "$PACKAGE" ] || die "missing or not executable: $PACKAGE"
command -v makensis >/dev/null 2>&1 || die "makensis is not installed in this image"
command -v 7z >/dev/null 2>&1 || die "7z is not installed in this image"

failures=0
ok() { printf 'ok   %s\n' "$*"; }
bad() { printf 'FAIL %s\n' "$*" >&2; failures=$((failures + 1)); }
check() { # <description> <command...>
  local what="$1"
  shift
  if "$@"; then ok "$what"; else bad "$what"; fi
}

# The two sections, so a write can only be matched by a removal in the uninstaller.
section_install="$(awk '/^Section "Install"/{f=1} f{print} /^SectionEnd/{if(f)exit}' "$SCRIPT")"
section_uninstall="$(awk '/^Section "Uninstall"/{f=1} f{print} /^SectionEnd/{if(f)exit}' "$SCRIPT")"
[ -n "$section_install" ] || die "no install section in $SCRIPT"
[ -n "$section_uninstall" ] || die "no uninstall section in $SCRIPT"

echo "== installer script"
check "SetCompressor /SOLID lzma" grep -qF 'SetCompressor /SOLID lzma' "$SCRIPT"
check "Unicode installer" grep -qF 'Unicode true' "$SCRIPT"
check "per-user, no elevation" grep -qF 'RequestExecutionLevel user' "$SCRIPT"
check "file-version resource" grep -qF 'VIProductVersion "${VERSION_QUAD}"' "$SCRIPT"
check "artifact name from the packaging script" \
  grep -qF 'NAME="Semaphore-Chat-Native-Setup-$VERSION-x64.exe"' "$PACKAGE"
check "warnings are errors" grep -qF '"$MAKENSIS" -WX' "$PACKAGE"
check "silent uninstall registered" grep -qE 'QuietUninstallString.*/S' "$SCRIPT"
check "upgrade closes the app" grep -qF 'CheckAppRunning inst' "$SCRIPT"
check "uninstall closes the app" grep -qF 'CheckAppRunning un' "$SCRIPT"
check "semaphore:// open command ends options before %1" \
  grep -qF 'WriteRegStr HKCU "${PROTOCOL_BASE}\shell\open\command" "" '"'"'"$INSTDIR\${APP_EXE_NAME}" -- "%1"'"'" "$SCRIPT"
if grep -v '^ *;' "$SCRIPT" | grep -F 'WriteRegStr' | grep -qF '${APP_EXE_NAME}" "%1"'; then
  bad "the installer never writes the old command without --"
else
  ok "the installer never writes the old command without --"
fi
check "the app writes the same command (links.rs::open_command)" \
  grep -qF 'format!("\"{exe}\" -- \"%1\"")' "$LINKS_RS"
check "uninstall recognises the current registration" \
  grep -qF '${If} $0 == '"'"'"$INSTDIR\${APP_EXE_NAME}" -- "%1"'"'" <<<"$section_uninstall"
check "uninstall recognises the old registration as its own" \
  grep -qF '${OrIf} $0 == '"'"'"$INSTDIR\${APP_EXE_NAME}" "%1"'"'" <<<"$section_uninstall"
check "semaphore:// marked as a URL protocol" grep -qF 'URL Protocol' "$SCRIPT"

# /S /RELAUNCH: the updater's run (crates/semaphore-platform-desktop/src/update/installer.rs).
# The flag is read with GetOptions only when silent, the app is waited for before it is closed,
# and the installed exe is started (with Exec: as this user, never elevated) only after a
# successful install, with no arguments.
INSTALLER_RS="$NATIVE_DIR/crates/semaphore-platform-desktop/src/update/installer.rs"
on_init="$(awk '/^Function \.onInit/{f=1} f{print} /^FunctionEnd/{if(f)exit}' "$SCRIPT")"
on_success="$(awk '/^Function \.onInstSuccess/{f=1} f{print} /^FunctionEnd/{if(f)exit}' "$SCRIPT")"
check "the updater passes /S /RELAUNCH and nothing else (installer.rs)" \
  grep -qF 'pub const INSTALLER_ARGS: [&str; 2] = ["/S", "/RELAUNCH"];' "$INSTALLER_RS"
check "/RELAUNCH is read with GetOptions" grep -qF '${GetOptions} $R0 "/RELAUNCH" $R1' <<<"$on_init"
relaunch_when_silent() { grep -A3 -F '${If} ${Silent}' <<<"$on_init" | grep -qF '"/RELAUNCH"'; }
check "/RELAUNCH counts only when silent" relaunch_when_silent
check "relaunch starts the installed exe on success" \
  grep -qxF "    Exec '\"\$INSTDIR\\\${APP_EXE_NAME}\"'" <<<"$on_success"
check "relaunch only when asked" grep -qF '${If} $Relaunch = 1' <<<"$on_success"
# A failed /RELAUNCH install starts what is still installed and leaves the marker the app reads
# (state.rs INSTALL_FAILED_MARKER), in the installer's own folder: the app's update cache.
on_failed="$(awk '/^Function \.onInstFailed/{f=1} f{print} /^FunctionEnd/{if(f)exit}' "$SCRIPT")"
STATE_RS="$NATIVE_DIR/crates/semaphore-platform-desktop/src/update/state.rs"
check "a failed install acts only for the updater's run" grep -qF '${If} $Relaunch = 1' <<<"$on_failed"
check "a failed install leaves the install-failed marker" grep -qF 'FileOpen $0 "$EXEDIR\install-failed" w' <<<"$on_failed"
check "the app reads that marker (state.rs)" grep -qF 'pub const INSTALL_FAILED_MARKER: &str = "install-failed";' "$STATE_RS"
check "a failed install starts the copy the registry names" \
  grep -qF 'ReadRegStr $1 HKCU "${INSTALL_KEY}" "InstallLocation"' <<<"$on_failed"
check "a failed install starts it only if it is still there" \
  grep -qF '${If} ${FileExists} "$1\${APP_EXE_NAME}"' <<<"$on_failed"
check "a failed install's relaunch is the same plain Exec" \
  grep -qxF "      Exec '\"\$1\\\${APP_EXE_NAME}\"'" <<<"$on_failed"
if grep -v '^ *;' "$SCRIPT" | grep -qE 'ExecShell[^;]*runas|UAC\.nsh|RequestExecutionLevel (admin|highest)'; then
  bad "relaunch never elevates"
else
  ok "relaunch never elevates"
fi
check "the updater's run waits for the app before closing it" \
  grep -qF 'Call WaitForUpdatingApp' <<<"$section_install"

if grep -v '^ *;' "$SCRIPT" | grep -qE 'nsProcess|WinShell|StdUtils|SpiderBanner|FileAssociation|UAC\.nsh'; then
  bad "only stock NSIS plug-ins and headers"
else
  ok "only stock NSIS plug-ins and headers"
fi

# Sharing no folder, file or shortcut with the Electron app (productName "Semaphore Chat"), which
# native 0.10 to 0.14 did.
code="$(grep -v '^ *;' "$SCRIPT")"
define_is() { grep -qxF "!define $1 \"$2\"" "$SCRIPT"; }
check "its own default folder" define_is DEFAULT_INSTALL_DIR '$LOCALAPPDATA\Programs\${SHORT_NAME}'
check "its own uninstaller name" define_is UNINSTALLER_NAME 'Uninstall ${SHORT_NAME}.exe'
check "the short name" define_is SHORT_NAME 'Semaphore'
check "knows the old folder" define_is OLD_DEFAULT_INSTALL_DIR '$LOCALAPPDATA\Programs\${APP_NAME}'
on_init_has() { grep -qF "$1" <<<"$on_init"; }
check "a copy in the old folder moves" on_init_has '${If} $PreviousDir == "${OLD_DEFAULT_INSTALL_DIR}"'
check "a copy beside Electron moves" on_init_has '${OrIf} ${FileExists} "$PreviousDir\${ELECTRON_EXE_NAME}"'
check "only the recorded folder is overridden, not /D=" on_init_has '${AndIf} $INSTDIR == $PreviousDir'
check "never installs beside Electron" grep -qF '${If} ${FileExists} "$INSTDIR\${ELECTRON_EXE_NAME}"' <<<"$section_install"
if grep -qE 'ExecWait|old-uninstaller' <<<"$code"; then
  bad "runs no uninstaller"
else
  ok "runs no uninstaller"
fi
check "nothing deletes Electron's exe" bash -c '! grep -E "^ *Delete " "$1" | grep -qF ELECTRON_EXE' _ "$SCRIPT"
# The shared uninstaller name is deleted in one place, behind the version resource check.
check "the old uninstaller name is used once" test "$(grep -cF '${OLD_UNINSTALLER_NAME}' <<<"$code")" -eq 1
old_uninstaller="$(awk '/^Function RemoveOldUninstaller/{f=1} f{print} /^FunctionEnd/{if(f)exit}' "$SCRIPT")"
check "it is deleted only when our installer wrote it" \
  grep -qF '${If} $5 == "${FILE_DESCRIPTION}"' <<<"$old_uninstaller"
check "the installer's FileDescription is that string" \
  grep -qF '"FileDescription" "${FILE_DESCRIPTION}"' "$SCRIPT"
check "every native version so far wrote it" define_is FILE_DESCRIPTION '${APP_NAME} installer'
previous_after_registry() {
  awk '/WriteRegStr HKCU "\$\{INSTALL_KEY\}" "InstallLocation"/{w=NR} /Call RemovePreviousCopy/{r=NR} END{exit !(w && r > w)}' \
    <<<"$section_install"
}
check "the previous copy is removed only after the new one is registered" previous_after_registry
identity="$NATIVE_DIR/crates/semaphore-platform-desktop/src/identity.rs"
check "the app knows both shortcut names (identity.rs)" \
  grep -qF '["Semaphore Chat.lnk", "Semaphore.lnk"]' "$identity"

# Installed files: both File lines carry /oname, and the uninstaller removes the install tree.
files_installed="$(printf '%s\n' "$section_install" | grep -cE '^ *File "/oname=' || true)"
check "three files installed (exe and both licence files)" test "$files_installed" -eq 3
check "the project licence is installed" grep -qF 'File "/oname=SEMAPHORE-LICENSE.md" "${PROJECT_LICENCE}"' <<<"$section_install"
check "it is the repository's LICENSE.md" grep -qF 'PROJECT_LICENCE_ABS="$(absolute "$ROOT/LICENSE.md")"' "$PACKAGE"
delete_copy="$(awk '/^!macro DeleteCopyIn/{f=1} f{print} /^!macroend/{if(f)exit}' "$SCRIPT")"
for installed in 'THIRD-PARTY-LICENCES.txt' 'SEMAPHORE-LICENSE.md'; do
  check "a move deletes the previous copy's $installed" grep -qF "Delete \"\${DIR}\\$installed\"" <<<"$delete_copy"
done
# The licence file's text is written by the Windows job, not by package-windows.sh.
WORKFLOW="$ROOT/.github/workflows/native-package.yml"
check "the Windows licences carry the font licence (OFL)" \
  grep -qF '(Get-Content -Raw -Encoding utf8 crates/semaphore-ui/assets/fonts/LICENSE)' "$WORKFLOW"
check "the Windows licences carry the Lucide licence" \
  grep -qF '(Get-Content -Raw -Encoding utf8 ../design/icons/LICENSE)' "$WORKFLOW"
check "the zip carries SEMAPHORE-LICENSE.md" grep -qF 'Compress-Archive -Path "$out/semaphore-app.exe", "$out/SEMAPHORE-LICENSE.md"' "$WORKFLOW"
check "no line touches a LICENSE.md that isn't ours" bash -c '! grep -qF "\\LICENSE.md" "$1"' _ "$SCRIPT"
check "uninstaller is written into the install tree" grep -qF 'WriteUninstaller "$INSTDIR\${UNINSTALLER_NAME}"' "$SCRIPT"
check "uninstall removes the directory only when empty" grep -qxF '  RMDir "$INSTDIR"' <<<"$section_uninstall"
check "uninstall never deletes recursively" bash -c '! grep -qE "^ *RMDir /r" "$1"' _ "$SCRIPT"
for installed in '${APP_EXE_NAME}' 'THIRD-PARTY-LICENCES.txt' 'SEMAPHORE-LICENSE.md' '${UNINSTALLER_NAME}'; do
  check "uninstall deletes $installed" grep -qF "Delete \"\$INSTDIR\\$installed\"" <<<"$section_uninstall"
done

# The user's data directory must survive an uninstall: Electron's deleteAppDataOnUninstall
# defaults to false, and this installer has no switch for it either.
if printf '%s\n' "$section_uninstall" | grep -v '^ *;' | grep -qi 'appdata'; then
  bad "uninstall leaves the user's data directory alone"
else
  ok "uninstall leaves the user's data directory alone"
fi
if grep -qF -- '--delete-app-data' "$SCRIPT"; then
  bad "no delete-app-data switch"
else
  ok "no delete-app-data switch"
fi

# Registry: every key written by the installer must be removed by the uninstaller, either
# itself or through a parent key (DeleteRegKey removes the subkeys and values with it).
written_keys="$(printf '%s\n' "$section_install" \
  | grep -oE 'WriteReg(Str|ExpandStr|DWORD) HKCU "[^"]+"' \
  | sed -E 's/^WriteReg[A-Za-z]+ HKCU "(.*)"$/\1/' | sort -u)"
removed_keys="$(printf '%s\n' "$section_uninstall" \
  | grep -oE 'DeleteReg(Key|Value) HKCU "[^"]+"' \
  | sed -E 's/^DeleteReg(Key|Value) HKCU "(.*)"$/\2/' | sort -u || true)"
[ -n "$written_keys" ] || bad "the install section writes no registry key"

while IFS= read -r key; do
  [ -n "$key" ] || continue
  covered=0
  while IFS= read -r removed; do
    [ -n "$removed" ] || continue
    if [ "$key" = "$removed" ] || [[ "$key" == "$removed"\\* ]]; then
      covered=1
      break
    fi
  done <<<"$removed_keys"
  if [ "$covered" = 1 ]; then
    ok "registry key removed on uninstall: $key"
  else
    bad "registry key written but never removed: $key"
  fi
done <<<"$written_keys"

# Shortcuts: each one that can be created is removed, and only when it starts this copy (the
# Electron app's have the same name).
check "one place creates shortcuts" test "$(grep -cE '^ *CreateShortCut ' "$SCRIPT")" -eq 1
for link in START_MENU_LINK START_MENU_ALT_LINK DESKTOP_LINK DESKTOP_ALT_LINK; do
  check "uninstall removes $link if it is ours" \
    grep -qF "!insertmacro RemoveAppLink \"\${$link}\"" <<<"$section_uninstall"
done
if grep -qE '^ *Delete "\$\{[A-Z_]*LINK\}"' <<<"$section_uninstall"; then
  bad "uninstall deletes no shortcut unread"
else
  ok "uninstall deletes no shortcut unread"
fi

# Add/Remove Programs values, so a rename cannot silently drop the entry.
for value in DisplayName DisplayVersion Publisher DisplayIcon UninstallString EstimatedSize; do
  if grep -qF "WriteRegStr HKCU \"\${UNINSTALL_KEY}\" \"$value\"" "$SCRIPT" \
    || grep -qF "WriteRegDWORD HKCU \"\${UNINSTALL_KEY}\" \"$value\"" "$SCRIPT"; then
    ok "Add/Remove Programs has $value"
  else
    bad "Add/Remove Programs has $value"
  fi
done

# ---- Compile two versions and inspect the result --------------------------------------------

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# A stand-in for the built exe (NSIS embeds whatever bytes it is given) and the licences.
{ printf 'MZ'; head -c 65536 /dev/zero; } >"$work/semaphore-app.exe"
printf 'Semaphore Chat native client: third-party licences (test fixture).\n' >"$work/THIRD-PARTY-LICENCES.txt"

for version in 0.10.0 1.2.3-rc.1; do
  out="$work/out-$version"
  log="$work/compile-$version.log"
  mkdir -p "$out"
  echo "== compiling version $version"
  if ! "$PACKAGE" --in-image --version "$version" \
      --app-exe "$work/semaphore-app.exe" \
      --licences "$work/THIRD-PARTY-LICENCES.txt" \
      --out-dir "$out" >"$log" 2>&1; then
    cat "$log" >&2
    bad "package-windows.sh failed for $version"
    continue
  fi
  name="Semaphore-Chat-Native-Setup-$version-x64.exe"
  file="$out/$name"
  check "artifact named $name" test -s "$file"
  check "hash file written for $version" test -s "$file.sha256"
  expected="$(sha256sum "$file" | cut -d' ' -f1)"
  if [ "$(cat "$file.sha256")" = "$expected  $name" ]; then
    ok "hash file is sha256sum format with the right digest"
  else
    bad "hash file is wrong: $(cat "$file.sha256")"
  fi
  if ( cd "$out" && sha256sum -c "$name.sha256" >/dev/null 2>&1 ); then
    ok "sha256sum -c verifies the installer"
  else
    bad "sha256sum -c does not verify the installer"
  fi
  check "compiler used solid lzma" grep -qF 'Using lzma (compress whole) compression' "$log"
  check "installer is NSIS 3 Unicode" grep -qF 'SubType = NSIS-3 Unicode' <(7z l "$file")
  listing="$(7z l "$file")"
  for entry in semaphore-app.exe THIRD-PARTY-LICENCES.txt SEMAPHORE-LICENSE.md "Uninstall Semaphore.exe"; do
    if grep -qF "$entry" <<<"$listing"; then
      ok "7z lists $entry"
    else
      bad "7z does not list $entry"
    fi
  done
  echo "-- makensis final lines ($version)"
  tail -n 12 "$log"
done

if [ "$failures" -ne 0 ]; then
  die "$failures check(s) failed"
fi
echo "test-package-windows: all checks passed"
