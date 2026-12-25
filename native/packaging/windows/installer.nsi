; Semaphore Chat native client: Windows installer (NSIS 3, Unicode).
;
; Built by native/scripts/package-windows.sh, which passes every input as a define and the
; output name as a full path:
;
;   makensis -WX \
;     -DVERSION=0.10.0 -DVERSION_QUAD=0.10.0.0 \
;     -DAPP_EXE=<built semaphore-app.exe> \
;     -DLICENCES=<THIRD-PARTY-LICENCES.txt> \
;     -DPROJECT_LICENCE=<LICENSE.md> \
;     -DOUT_FILE=<.../Semaphore-Chat-Native-Setup-0.10.0-x64.exe> \
;     packaging/windows/installer.nsi
;
; What it does, matching frontend/electron-builder.yml's NSIS configuration:
;   - per-user install (RequestExecutionLevel user, no elevation), default
;     %LOCALAPPDATA%\Programs\Semaphore, directory page to change it. Not "Programs\Semaphore
;     Chat": that is the Electron app's folder, and versions 0.10 to 0.14 shared it;
;   - Start menu and desktop shortcuts named "Semaphore Chat", or "Semaphore" where a shortcut
;     of that name already starts something else (the Electron app);
;   - semaphore:// registered in HKCU\Software\Classes with -- "%1", as the app's own
;     registration does (crates/semaphore-platform-desktop/src/links.rs): the -- ends the
;     app's options, so a link can never add one;
;   - an Add/Remove Programs entry (display name, version, publisher, icon, uninstall and
;     quiet-uninstall strings, estimated size) under HKCU;
;   - an uninstaller that removes the files, shortcuts and registry values written here, and
;     leaves the user's data directory alone (Electron's default: deleteAppDataOnUninstall off);
;   - the running app is closed (asked first when interactive, silently when /S);
;   - an upgrade runs no uninstaller: it writes the new files, points the shortcuts and registry
;     at them, and only then deletes the previous copy's files by name. A copy recorded in the
;     old shared folder, or beside the Electron app, moves to the default folder. The shared
;     folder's "Uninstall Semaphore Chat.exe" is deleted only when its version resource says it
;     is ours; otherwise it may be Electron's and is left alone;
;   - /S /RELAUNCH is how the app's updater runs it ("Restart to update" on an installed copy,
;     crates/semaphore-platform-desktop/src/update/installer.rs): it first gives the app that
;     started it time to quit on its own, and once the install succeeded it starts the installed
;     app again, as this user (the installer is per-user, never elevated). If the install fails it
;     starts whatever copy is still installed and leaves an "install-failed" marker beside itself
;     (the app's update cache), which the app reports on its next start. /RELAUNCH without /S
;     does nothing extra: the interactive finish page has its own Run box.
;
; Everything is stock NSIS: no third-party plug-ins, so no extra licence terms. The script is
; checked mechanically by native/scripts/test-package-windows.sh.

!ifndef VERSION
  !error "VERSION is required (-DVERSION=0.10.0)"
!endif
!ifndef VERSION_QUAD
  !error "VERSION_QUAD is required, four numeric parts (-DVERSION_QUAD=0.10.0.0)"
!endif
!ifndef APP_EXE
  !error "APP_EXE is required (the built semaphore-app.exe)"
!endif
!ifndef LICENCES
  !error "LICENCES is required (THIRD-PARTY-LICENCES.txt)"
!endif
!ifndef PROJECT_LICENCE
  !error "PROJECT_LICENCE is required (the repository's LICENSE.md)"
!endif
; Where makensis writes the installer. package-windows.sh passes a full path; on its own the
; script still derives the artifact name from VERSION, in the current directory.
!ifndef OUT_FILE
  !define OUT_FILE "Semaphore-Chat-Native-Setup-${VERSION}-x64.exe"
!endif
; Default: the Windows icon scripts/brand-assets.sh renders from branding/ (the same file as
; frontend/build/icon.ico, which electron-builder uses, and the exe's own icon resource).
!ifndef ICON
  !define ICON "semaphore-chat.ico"
!endif

; ---- Identity -------------------------------------------------------------------------------

!define APP_NAME "Semaphore Chat"
; The native client's stable id (native/docs/packaging.md), used as the registry key name.
; Deliberately not the Electron app id (com.semaphorechat.app): both can be installed at once.
!define APP_ID "app.semaphorechat.semaphore"
!define APP_EXE_NAME "semaphore-app.exe"
; The folder and uninstaller name. Electron (electron-builder, productName "Semaphore Chat")
; owns "Programs\Semaphore Chat", "Uninstall Semaphore Chat.exe" and "Semaphore Chat.exe".
!define SHORT_NAME "Semaphore"
!define UNINSTALLER_NAME "Uninstall ${SHORT_NAME}.exe"
; What native 0.10 to 0.14 called it: the same name as Electron's.
!define OLD_UNINSTALLER_NAME "Uninstall ${APP_NAME}.exe"
; Tells our old uninstaller from Electron's: the FileDescription of every native version's.
!define FILE_DESCRIPTION "${APP_NAME} installer"
!define ELECTRON_EXE_NAME "${APP_NAME}.exe"
!define PUBLISHER "Semaphore Chat Team"
!define APP_DESCRIPTION "Self-hosted voice and text chat"

!define INSTALL_KEY "Software\${APP_ID}"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_ID}"
!define PROTOCOL_BASE "Software\Classes\semaphore"
!define START_MENU_LINK "$SMPROGRAMS\${APP_NAME}.lnk"
!define DESKTOP_LINK "$DESKTOP\${APP_NAME}.lnk"
; Used instead where the name above already starts something that is not us.
!define START_MENU_ALT_LINK "$SMPROGRAMS\${SHORT_NAME}.lnk"
!define DESKTOP_ALT_LINK "$DESKTOP\${SHORT_NAME}.lnk"
!define DEFAULT_INSTALL_DIR "$LOCALAPPDATA\Programs\${SHORT_NAME}"
!define OLD_DEFAULT_INSTALL_DIR "$LOCALAPPDATA\Programs\${APP_NAME}"

; ---- Compiler settings ----------------------------------------------------------------------

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE_NAME}"
!define MUI_FINISHPAGE_RUN_TEXT "Run ${APP_NAME}"

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"

; Set by .onInit from /RELAUNCH (GetOptions), in silent mode only: start the app at the end.
Var Relaunch
; Where the copy being upgraded is (InstallLocation before this run), or empty.
Var PreviousDir

Name "${APP_NAME}"
OutFile "${OUT_FILE}"
Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel user
BrandingText "${APP_NAME} ${VERSION}"
ShowInstDetails nevershow
ShowUninstDetails nevershow

VIProductVersion "${VERSION_QUAD}"
VIAddVersionKey /LANG=1033 "ProductName" "${APP_NAME}"
VIAddVersionKey /LANG=1033 "FileDescription" "${FILE_DESCRIPTION}"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "CompanyName" "${PUBLISHER}"
; The year the installer was compiled, as the exe's own resource takes it from its build.
!define /date BUILD_YEAR "%Y"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Copyright (c) ${BUILD_YEAR} ${PUBLISHER}"

!ifndef BUILD_UNINSTALLER
  ; Per-user by default; a previous install's own directory wins (upgrade in place), and /D=
  ; still overrides both because NSIS applies it last.
  InstallDir "${DEFAULT_INSTALL_DIR}"
  InstallDirRegKey HKCU "${INSTALL_KEY}" "InstallLocation"
!endif

; ---- Pages ----------------------------------------------------------------------------------
; Electron's assisted installer (oneClick: false) shows the directory page, progress and a
; finish page with a "Run" checkbox; there is no licence page (electron-builder.yml comments
; the licence option out) and no all-users page here (per-user only, no elevation).

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_WELCOME
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

!insertmacro MUI_LANGUAGE "English"

LangString AppRunning ${LANG_ENGLISH} "${APP_NAME} is running. Click OK to close it and continue, or Cancel to abort."
LangString AppClosing ${LANG_ENGLISH} "Closing ${APP_NAME}..."
LangString AppCannotBeClosed ${LANG_ENGLISH} "${APP_NAME} could not be closed. Close it yourself, then click Retry."
LangString WriteFailed ${LANG_ENGLISH} "${APP_NAME} could not be written to $INSTDIR. Close it and run this installer again."
LangString ElectronFolder ${LANG_ENGLISH} "$INSTDIR holds the older ${APP_NAME} desktop app. This app will be installed in ${DEFAULT_INSTALL_DIR} instead."

; ---- The running app ------------------------------------------------------------------------
; Electron's CHECK_APP_RUNNING asks before closing an interactive install and closes without
; asking in silent mode (/S). Only processes of the current user are matched, by image name;
; the stock plugins (nsExec + tasklist/taskkill) do what electron-builder does with nsProcess.

!macro AppIsRunning SUFFIX
  nsExec::Exec `"$SYSDIR\cmd.exe" /S /C ""$SYSDIR\tasklist.exe" /FI "USERNAME eq %USERNAME%" /FI "IMAGENAME eq ${APP_EXE_NAME}" /FO CSV /NH | "$SYSDIR\findstr.exe" /B /I /C:"\"${APP_EXE_NAME}\"""`
  Pop $R0
!macroend

!macro AppKill FORCE
  !if "${FORCE}" == "1"
    nsExec::Exec `"$SYSDIR\cmd.exe" /S /C ""$SYSDIR\taskkill.exe" /F /IM "${APP_EXE_NAME}" /FI "USERNAME eq %USERNAME%""`
  !else
    nsExec::Exec `"$SYSDIR\cmd.exe" /S /C ""$SYSDIR\taskkill.exe" /IM "${APP_EXE_NAME}" /FI "USERNAME eq %USERNAME%""`
  !endif
  Pop $R0
!macroend

!macro CheckAppRunning SUFFIX
  !insertmacro AppIsRunning ${SUFFIX}
  ${If} $R0 = 0
    ${IfNot} ${Silent}
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(AppRunning)" /SD IDOK IDOK close${SUFFIX}
      SetErrorLevel 2
      Quit
    ${EndIf}
    close${SUFFIX}:
    DetailPrint "$(AppClosing)"
    StrCpy $R1 0
    retry${SUFFIX}:
      IntOp $R1 $R1 + 1
      !insertmacro AppKill 0
      Sleep 500
      !insertmacro AppIsRunning ${SUFFIX}
      ${If} $R0 = 0
        ${If} $R1 >= 3
          !insertmacro AppKill 1
          Sleep 500
          !insertmacro AppIsRunning ${SUFFIX}
          ${If} $R0 = 0
            ${IfNot} ${Silent}
              MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(AppCannotBeClosed)" /SD IDCANCEL IDRETRY retry${SUFFIX}
            ${EndIf}
            SetErrorLevel 2
            Quit
          ${EndIf}
        ${Else}
          Goto retry${SUFFIX}
        ${EndIf}
      ${EndIf}
  ${EndIf}
!macroend

; ---- Shortcuts --------------------------------------------------------------------------------
; The Electron app's shortcuts have the same name as ours, so one is only replaced or deleted
; after reading what it starts.

; Push a .lnk path, pop its target ("" when it can't be read). Stock System plug-in, COM:
; IShellLinkW::GetPath (vtable 3, SLGP_RAWPATH) after IPersistFile::Load (vtable 5).
!macro LinkTargetFunction UN
Function ${UN}LinkTarget
  Exch $0
  Push $1
  Push $2
  Push $3
  Push $4
  StrCpy $4 ""
  System::Call 'ole32::CoCreateInstance(g "{00021401-0000-0000-C000-000000000046}", p 0, i 1, g "{000214F9-0000-0000-C000-000000000046}", *p .r1) i .r2'
  ${If} $2 = 0
    System::Call '$1->0(g "{0000010b-0000-0000-C000-000000000046}", *p .r3) i .r2'
    ${If} $2 = 0
      System::Call '$3->5(w r0, i 0) i .r2'
      ${If} $2 = 0
        System::Call '$1->3(w .r4, i ${NSIS_MAX_STRLEN}, p 0, i 4) i .r2'
      ${EndIf}
      System::Call '$3->2()'
    ${EndIf}
    System::Call '$1->2()'
  ${EndIf}
  StrCpy $0 $4
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Exch $0
FunctionEnd
!macroend
!insertmacro LinkTargetFunction ""
!insertmacro LinkTargetFunction "un."

; Sets $R0 to 1 when LINK exists and starts something other than a copy of this app.
!macro LinkIsForeign LINK
  StrCpy $R0 0
  ${If} ${FileExists} "${LINK}"
    Push "${LINK}"
    Call LinkTarget
    Pop $R1
    ${GetFileName} "$R1" $R2
    ${If} $R2 != "${APP_EXE_NAME}"
      StrCpy $R0 1
    ${EndIf}
  ${EndIf}
!macroend

!macro CreateAppLink LINK
  CreateShortCut "${LINK}" "$INSTDIR\${APP_EXE_NAME}" "" "$INSTDIR\${APP_EXE_NAME}" 0 "" "" "${APP_DESCRIPTION}"
!macroend

; The shortcut under the app's name, or under the short name where that one is someone else's.
!macro PlaceShortcut MAIN ALT
  !insertmacro LinkIsForeign "${MAIN}"
  ${If} $R0 = 0
    !insertmacro CreateAppLink "${MAIN}"
    ; An earlier run's fallback is no longer needed.
    ${If} ${FileExists} "${ALT}"
      !insertmacro LinkIsForeign "${ALT}"
      ${If} $R0 = 0
        Delete "${ALT}"
      ${EndIf}
    ${EndIf}
  ${Else}
    !insertmacro LinkIsForeign "${ALT}"
    ${If} $R0 = 0
      !insertmacro CreateAppLink "${ALT}"
    ${EndIf}
  ${EndIf}
!macroend

; Deletes LINK only when it starts the copy being uninstalled.
!macro RemoveAppLink LINK
  Push "${LINK}"
  Call un.LinkTarget
  Pop $R1
  ${If} $R1 == "$INSTDIR\${APP_EXE_NAME}"
    Delete "${LINK}"
  ${EndIf}
!macroend

; ---- Earlier copies ---------------------------------------------------------------------------

; Push a folder. Deletes its "Uninstall Semaphore Chat.exe" only when that file's version
; resource (LANG 1033, Unicode) says one of our installers wrote it: in the shared folder it may
; be Electron's. It is never run.
Function RemoveOldUninstaller
  Exch $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  StrCpy $0 "$0\${OLD_UNINSTALLER_NAME}"
  System::Call 'version::GetFileVersionInfoSizeW(w r0, p 0) i .r1'
  ${If} $1 > 0
    System::Alloc $1
    Pop $2
    System::Call 'version::GetFileVersionInfoW(w r0, i 0, i r1, p r2) i .r3'
    ${If} $3 <> 0
      System::Call 'version::VerQueryValueW(p r2, w "\StringFileInfo\040904b0\FileDescription", *p .r4, *i .r5) i .r3'
      ${If} $3 <> 0
        System::Call 'kernel32::lstrcpynW(w .r5, p r4, i ${NSIS_MAX_STRLEN})'
        ${If} $5 == "${FILE_DESCRIPTION}"
          Delete "$0"
        ${EndIf}
      ${EndIf}
    ${EndIf}
    System::Free $2
  ${EndIf}
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

; Once the new copy is in place: the previous one's files, by name, then its folder if that left
; it empty. A marker file tells whether the two folders are really one under another spelling.
; The old default folder is checked on every run: a file that was locked during the move goes then.
!macro DeleteCopyIn DIR
  ${IfNot} ${FileExists} "${DIR}\same-folder.tmp"
    Delete "${DIR}\${APP_EXE_NAME}"
    Delete "${DIR}\${APP_EXE_NAME}.new"
    Delete "${DIR}\${APP_EXE_NAME}.old"
    Delete "${DIR}\THIRD-PARTY-LICENCES.txt"
    Delete "${DIR}\SEMAPHORE-LICENSE.md"
    Delete "${DIR}\${UNINSTALLER_NAME}"
  ${EndIf}
!macroend

Function RemovePreviousCopy
  ClearErrors
  FileOpen $0 "$INSTDIR\same-folder.tmp" w
  ${IfNot} ${Errors}
    FileClose $0
    ${If} $PreviousDir != ""
      !insertmacro DeleteCopyIn "$PreviousDir"
    ${EndIf}
    !insertmacro DeleteCopyIn "${OLD_DEFAULT_INSTALL_DIR}"
    Delete "$INSTDIR\same-folder.tmp"
  ${EndIf}
  ${If} $PreviousDir != ""
    Push "$PreviousDir"
    Call RemoveOldUninstaller
    RMDir "$PreviousDir"
  ${EndIf}
  Push "${OLD_DEFAULT_INSTALL_DIR}"
  Call RemoveOldUninstaller
  RMDir "${OLD_DEFAULT_INSTALL_DIR}"
  Push "$INSTDIR"
  Call RemoveOldUninstaller
FunctionEnd

; ---- Install --------------------------------------------------------------------------------

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "${APP_NAME} requires 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
  SetShellVarContext current
  StrCpy $Relaunch 0
  ${If} ${Silent}
    ${GetParameters} $R0
    ClearErrors
    ${GetOptions} $R0 "/RELAUNCH" $R1
    ${IfNot} ${Errors}
      StrCpy $Relaunch 1
    ${EndIf}
  ${EndIf}

  ; A copy in the old shared folder, or beside the Electron app, moves to the default folder.
  ; Only when the folder is the recorded one (InstallDirRegKey): a /D= elsewhere wins.
  ReadRegStr $PreviousDir HKCU "${INSTALL_KEY}" "InstallLocation"
  ${If} $PreviousDir != ""
  ${AndIf} $INSTDIR == $PreviousDir
    ${If} $PreviousDir == "${OLD_DEFAULT_INSTALL_DIR}"
    ${OrIf} ${FileExists} "$PreviousDir\${ELECTRON_EXE_NAME}"
      StrCpy $INSTDIR "${DEFAULT_INSTALL_DIR}"
    ${EndIf}
  ${EndIf}
FunctionEnd

; The updater's run: the app quits right after starting this installer. Check up to 30 times,
; half a second apart (each check also runs tasklist, so 15 s or more in all), for it to be gone
; before CheckAppRunning closes it, so it isn't killed half way through saving.
Function WaitForUpdatingApp
  StrCpy $R3 0
  ${Do}
    !insertmacro AppIsRunning wait
    ${If} $R0 != 0
      ${Break}
    ${EndIf}
    IntOp $R3 $R3 + 1
    ${If} $R3 >= 30
      ${Break}
    ${EndIf}
    Sleep 500
  ${Loop}
FunctionEnd

; /S /RELAUNCH: the install succeeded, so start the installed app again. Exec runs it as the user
; running this per-user installer, without elevation, with no arguments.
Function .onInstSuccess
  ${If} $Relaunch = 1
    Exec '"$INSTDIR\${APP_EXE_NAME}"'
  ${EndIf}
FunctionEnd

; /S /RELAUNCH, and the install failed: the app already quit, so start the copy the registry
; still names (the previous one until the very end of the install), and leave the marker the app
; reads on its next start (Updater::take_install_failure: "install-failed" in the installer's own
; folder, the app's private update cache) to say the update didn't install.
Function .onInstFailed
  ; A full disk can stop the write partway.
  Delete "$INSTDIR\${APP_EXE_NAME}.new"
  ${If} $Relaunch = 1
    ClearErrors
    FileOpen $0 "$EXEDIR\install-failed" w
    ${IfNot} ${Errors}
      FileWrite $0 "${VERSION}"
      FileClose $0
    ${EndIf}
    ReadRegStr $1 HKCU "${INSTALL_KEY}" "InstallLocation"
    ${If} ${FileExists} "$1\${APP_EXE_NAME}"
      Exec '"$1\${APP_EXE_NAME}"'
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Install" INSTALL
  SectionIn RO

  ${If} $Relaunch = 1
    Call WaitForUpdatingApp
  ${EndIf}
  !insertmacro CheckAppRunning inst

  ; Never into the Electron app's folder: its uninstaller deletes everything in it.
  ${If} ${FileExists} "$INSTDIR\${ELECTRON_EXE_NAME}"
    MessageBox MB_OK|MB_ICONINFORMATION "$(ElectronFolder)" /SD IDOK
    StrCpy $INSTDIR "${DEFAULT_INSTALL_DIR}"
  ${EndIf}

  ; The exe is written beside the old one and swapped in, so a failure (a full disk, a locked
  ; file) leaves a copy that still starts.
  SetOutPath "$INSTDIR"
  ClearErrors
  File "/oname=${APP_EXE_NAME}.new" "${APP_EXE}"
  ${If} ${Errors}
    Goto write_failed
  ${EndIf}
  Delete "$INSTDIR\${APP_EXE_NAME}.old"
  ${If} ${FileExists} "$INSTDIR\${APP_EXE_NAME}"
    Rename "$INSTDIR\${APP_EXE_NAME}" "$INSTDIR\${APP_EXE_NAME}.old"
    ${If} ${Errors}
      Delete "$INSTDIR\${APP_EXE_NAME}.new"
      Goto write_failed
    ${EndIf}
  ${EndIf}
  Rename "$INSTDIR\${APP_EXE_NAME}.new" "$INSTDIR\${APP_EXE_NAME}"
  ${If} ${Errors}
    Rename "$INSTDIR\${APP_EXE_NAME}.old" "$INSTDIR\${APP_EXE_NAME}"
    Goto write_failed
  ${EndIf}
  Delete "$INSTDIR\${APP_EXE_NAME}.old"
  File "/oname=THIRD-PARTY-LICENCES.txt" "${LICENCES}"
  File "/oname=SEMAPHORE-LICENSE.md" "${PROJECT_LICENCE}"
  ClearErrors
  WriteUninstaller "$INSTDIR\${UNINSTALLER_NAME}"
  ${If} ${Errors}
    Goto write_failed
  ${EndIf}
  Goto written

  write_failed:
    MessageBox MB_OK|MB_ICONSTOP "$(WriteFailed)" /SD IDOK
    Abort

  written:
  !insertmacro PlaceShortcut "${START_MENU_LINK}" "${START_MENU_ALT_LINK}"
  !insertmacro PlaceShortcut "${DESKTOP_LINK}" "${DESKTOP_ALT_LINK}"

  ; semaphore://: the same values as links.rs::registry_values, so the app's own status check
  ; recognises this registration and leaves it alone.
  WriteRegStr HKCU "${PROTOCOL_BASE}" "" "URL:Semaphore"
  WriteRegStr HKCU "${PROTOCOL_BASE}" "URL Protocol" ""
  WriteRegStr HKCU "${PROTOCOL_BASE}\DefaultIcon" "" '"$INSTDIR\${APP_EXE_NAME}",0'
  WriteRegStr HKCU "${PROTOCOL_BASE}\shell\open\command" "" '"$INSTDIR\${APP_EXE_NAME}" -- "%1"'

  ; Add/Remove Programs. DisplayName carries the version, as electron-builder's default
  ; uninstallDisplayName ("${productName} ${version}") does.
  WriteRegStr HKCU "${INSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${INSTALL_KEY}" "ShortcutName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME} ${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE_NAME},0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Comments" "${APP_DESCRIPTION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\${UNINSTALLER_NAME}"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALLER_NAME}" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0

  Call RemovePreviousCopy
SectionEnd

; ---- Uninstall ------------------------------------------------------------------------------

Function un.onInit
  SetRegView 64
  SetShellVarContext current
  ; The install directory, as the installer recorded it. $EXEDIR is only a last resort (a
  ; hand-moved uninstaller); the section then removes only the files it knows by name.
  ReadRegStr $INSTDIR HKCU "${INSTALL_KEY}" "InstallLocation"
  ${If} $INSTDIR == ""
    StrCpy $INSTDIR "$EXEDIR"
    StrCpy $R9 0
  ${Else}
    StrCpy $R9 1
  ${EndIf}
FunctionEnd

Section "Uninstall"
  SectionIn RO

  !insertmacro CheckAppRunning un

  !insertmacro RemoveAppLink "${DESKTOP_LINK}"
  !insertmacro RemoveAppLink "${DESKTOP_ALT_LINK}"
  !insertmacro RemoveAppLink "${START_MENU_LINK}"
  !insertmacro RemoveAppLink "${START_MENU_ALT_LINK}"

  ; Leave the scheme alone when another Semaphore Chat build (the Electron app, say) owns it.
  ; Ours in either form: the current one (-- "%1"), or the one older builds and installers
  ; wrote ("%1"), which the app rewrites on its next start (links.rs::command_form).
  ReadRegStr $0 HKCU "${PROTOCOL_BASE}\shell\open\command" ""
  ${If} $0 == '"$INSTDIR\${APP_EXE_NAME}" -- "%1"'
  ${OrIf} $0 == '"$INSTDIR\${APP_EXE_NAME}" "%1"'
    DeleteRegKey HKCU "${PROTOCOL_BASE}"
  ${EndIf}

  SetOutPath "$TEMP"
  ; Only the files this installer wrote, then the directory if that left it empty. Never a
  ; recursive delete: the directory page takes any path as-is, so the install directory can be
  ; one the user already kept other things in.
  Delete "$INSTDIR\${APP_EXE_NAME}"
  Delete "$INSTDIR\${APP_EXE_NAME}.new"
  Delete "$INSTDIR\${APP_EXE_NAME}.old"
  Delete "$INSTDIR\THIRD-PARTY-LICENCES.txt"
  Delete "$INSTDIR\SEMAPHORE-LICENSE.md"
  Delete "$INSTDIR\${UNINSTALLER_NAME}"
  RMDir "$INSTDIR"

  ; The user's data directory (settings, session) is not touched: Electron's
  ; deleteAppDataOnUninstall defaults to false.
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${INSTALL_KEY}"
SectionEnd
