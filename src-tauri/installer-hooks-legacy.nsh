; ZipRAR by CJVFX - NSIS installer hooks (Legacy build)
; The Legacy build supports Windows 7 SP1, 8, 8.1, 10 and 11
; (32-bit and 64-bit) by bundling the WebView2 Fixed Version
; Runtime 109.0.1518.78, the last WebView2 release for Windows 7/8.
!include "WinVer.nsh"
!include "LogicLib.nsh"
!include "nsDialogs.nsh"
;
; Optional RARLAB Rar component: Rar is RARLAB's product (free
; 40-day trial, then a licence is required by RARLAB). ZipRAR
; never bundles or hosts it. When the user leaves the option on
; (default), setup downloads the official Rar installer from
; rarlab.com during setup and runs it silently, so RAR creation
; works right away. The Legacy build uses Rar 7.01, the last
; RARLAB line with Windows 7 support and a 32-bit build.
; ZipRAR itself is free. Uninstalling ZipRAR never removes Rar —
; it is the user's own RARLAB install. Silent installs can pass
; /NORAR to skip the Rar download. ZIPRAR_RAR_URL (environment)
; overrides the download URL (tests).

Var InstallRar      ; 1 = install Rar too (default), 0 = skip
Var RarDetected     ; 1 = Rar already on this PC
Var RarResult       ; ok | failed | skipped
Var RarUrl
Var RarSetup
Var RarCheckbox
Var RarPassive      ; 1 = passive (/P) install

Function DetectRar
  StrCpy $RarDetected "0"
  ${If} ${FileExists} "$PROGRAMFILES64\WinRAR\Rar.exe"
    StrCpy $RarDetected "1"
    Return
  ${EndIf}
  ${If} ${FileExists} "$PROGRAMFILES\WinRAR\Rar.exe"
    StrCpy $RarDetected "1"
    Return
  ${EndIf}
  ${If} ${FileExists} "$PROGRAMFILES32\WinRAR\Rar.exe"
    StrCpy $RarDetected "1"
    Return
  ${EndIf}
  ReadRegStr $R0 HKLM "SOFTWARE\WinRAR" "exe64"
  ${If} $R0 != ""
  ${AndIf} ${FileExists} "$R0"
    StrCpy $RarDetected "1"
    Return
  ${EndIf}
  ReadRegStr $R0 HKLM "SOFTWARE\WinRAR" "exe32"
  ${If} $R0 != ""
  ${AndIf} ${FileExists} "$R0"
    StrCpy $RarDetected "1"
    Return
  ${EndIf}
FunctionEnd

; Download the official Rar installer from rarlab.com and run it
; silently. Any failure (offline, blocked, cancelled) leaves
; ZipRAR's own install untouched - Rar can be installed later
; from rarlab.com or from ZipRAR Settings.
Function InstallRarFromRarlab
  StrCpy $RarResult "failed"
  ReadEnvStr $RarUrl "ZIPRAR_RAR_URL"
  ${If} $RarUrl == ""
    ${If} ${RunningX64}
      StrCpy $RarUrl "https://www.rarlab.com/rar/winrar-x64-701.exe"
    ${Else}
      StrCpy $RarUrl "https://www.rarlab.com/rar/winrar-x32-701.exe"
    ${EndIf}
  ${EndIf}
  StrCpy $RarSetup "$TEMP\ziprar-rar-setup.exe"
  Delete "$RarSetup"
  DetailPrint "Downloading RARLAB Rar from rarlab.com..."
  nsExec::ExecToLog "powershell -NoProfile -ExecutionPolicy Bypass -Command $\"try { [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 } catch {}; (New-Object Net.WebClient).DownloadFile('$RarUrl', '$RarSetup')$\""
  Pop $R0
  ${If} $R0 != 0
    DetailPrint "Rar download failed (no connection?). ZipRAR setup continues without it - Rar can be installed later from rarlab.com."
    Return
  ${EndIf}
  ${IfNot} ${FileExists} "$RarSetup"
    DetailPrint "Rar download did not produce an installer. ZipRAR setup continues without it."
    Return
  ${EndIf}
  DetailPrint "Installing RARLAB Rar..."
  ExecWait '"$RarSetup" /S' $R0
  Delete "$RarSetup"
  Call DetectRar
  ${If} $RarDetected == "1"
    StrCpy $RarResult "ok"
    DetailPrint "RARLAB Rar installed. RAR creation is ready in ZipRAR."
  ${Else}
    DetailPrint "The Rar installer finished but Rar was not detected. You can install Rar later from rarlab.com."
  ${EndIf}
FunctionEnd

; Interactive option page (shown after the files page, before
; Finish). Silent/passive installs skip the page; the default
; (install Rar) is applied in NSIS_HOOK_POSTINSTALL instead.
Function RarOptionPageCreate
  ${If} ${Silent}
    Abort
  ${EndIf}
  ${If} $RarPassive = 1
    Abort
  ${EndIf}
  ${If} $InstallRar != "1"
    Abort
  ${EndIf}
  ${If} $RarDetected == "1"
    Abort
  ${EndIf}
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}
  ${NSD_CreateLabel} 0 0 100% 52u "ZipRAR can create .rar files when RARLAB's Rar is on this PC. Rar is RARLAB's product (free 40-day trial, then a licence is required by RARLAB). ZipRAR itself is free and never bundles Rar - setup downloads the official installer from rarlab.com."
  Pop $0
  ${NSD_CreateCheckbox} 0 58u 100% 14u "Also install RARLAB Rar (free trial) - enables creating .rar files"
  Pop $RarCheckbox
  ${NSD_Check} $RarCheckbox
  ${NSD_CreateLabel} 0 78u 100% 24u "Needs an internet connection. If the download fails, ZipRAR still finishes installing and Rar can be added later from rarlab.com or from ZipRAR Settings. Uninstalling ZipRAR never removes Rar."
  Pop $0
  nsDialogs::Show
FunctionEnd

Function RarOptionPageLeave
  ${NSD_GetState} $RarCheckbox $R0
  ${If} $R0 != ${BST_CHECKED}
    StrCpy $RarResult "skipped"
    Return
  ${EndIf}
  Banner::show /NOUNLOAD "Downloading RARLAB Rar from rarlab.com..."
  Call InstallRarFromRarlab
  Banner::destroy
  ${If} $RarResult == "ok"
    MessageBox MB_OK|MB_ICONINFORMATION "RARLAB Rar is installed. RAR creation is ready in ZipRAR."
  ${Else}
    MessageBox MB_OK|MB_ICONINFORMATION "Rar could not be downloaded or installed (for example, no internet connection). ZipRAR is installed and fully working for ZIP and 7z. You can install Rar later from rarlab.com, or use Settings > RAR creation > Install Rar now inside ZipRAR."
  ${EndIf}
FunctionEnd

!macro NSIS_HOOK_PREFINISHPAGE
  Page custom RarOptionPageCreate RarOptionPageLeave
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; Refuse Windows versions older than Windows 7.
  ${If} ${AtMostWinVista}
    MessageBox MB_OK|MB_ICONSTOP "ZipRAR by CJVFX (Legacy) needs Windows 7 SP1 or higher.$\r$\n$\r$\nThis PC is running an older version of Windows, so setup cannot continue."
    Abort
  ${EndIf}
  StrCpy $InstallRar "1"
  StrCpy $RarResult "skipped"
  ${GetOptions} $CMDLINE "/NORAR" $R0
  ${IfNot} ${Errors}
    StrCpy $InstallRar "0"
  ${EndIf}
  StrCpy $RarPassive "0"
  ${GetOptions} $CMDLINE "/P" $R0
  ${IfNot} ${Errors}
    StrCpy $RarPassive "1"
  ${EndIf}
  Call DetectRar
!macroend

; Explorer right-click verbs (v0.2.2): direct "via ZipRAR" entries
; registered per-user (HKCU) so the app Settings toggle can always
; add/remove them without admin rights.
!macro ZipRARVerb KEY LABEL CMD
  WriteRegStr HKCU "Software\Classes\${KEY}" "MUIVerb" "${LABEL}"
  WriteRegStr HKCU "Software\Classes\${KEY}" "Icon" '"$INSTDIR\ZipRAR.exe",0'
  WriteRegStr HKCU "Software\Classes\${KEY}" "MultiSelectModel" "Player"
  WriteRegStr HKCU "Software\Classes\${KEY}\command" "" '${CMD}'
!macroend

!macro ZipRARExtVerbs EXT
  !insertmacro ZipRARVerb "SystemFileAssociations\${EXT}\shell\ZipRARExtractHere" "Extract here via ZipRAR" '"$INSTDIR\ZipRAR.exe" extract-here --gui "%1"'
  !insertmacro ZipRARVerb "SystemFileAssociations\${EXT}\shell\ZipRARExtractToFolder" "Extract to folder via ZipRAR" '"$INSTDIR\ZipRAR.exe" extract-to --gui "%1"'
  !insertmacro ZipRARVerb "SystemFileAssociations\${EXT}\shell\ZipRAROpen" "Open with ZipRAR" '"$INSTDIR\ZipRAR.exe" "%1"'
  !insertmacro ZipRARVerb "SystemFileAssociations\${EXT}\shell\ZipRARTest" "Test archive via ZipRAR" '"$INSTDIR\ZipRAR.exe" test --gui "%1"'
!macroend

Function RegisterZipRARContextMenu
  SetShellVarContext current
  !insertmacro ZipRARExtVerbs ".zip"
  !insertmacro ZipRARExtVerbs ".rar"
  !insertmacro ZipRARExtVerbs ".7z"
  !insertmacro ZipRARExtVerbs ".tar"
  !insertmacro ZipRARExtVerbs ".gz"
  !insertmacro ZipRARExtVerbs ".bz2"
  !insertmacro ZipRARExtVerbs ".xz"
  !insertmacro ZipRARExtVerbs ".tgz"
  !insertmacro ZipRARVerb "*\shell\ZipRARAdd" "Add to archive via ZipRAR" '"$INSTDIR\ZipRAR.exe" add "%1"'
  !insertmacro ZipRARVerb "Directory\shell\ZipRARAdd" "Add to archive via ZipRAR" '"$INSTDIR\ZipRAR.exe" add "%1"'
FunctionEnd

!macro ZipRARDeleteVerbs ROOT PREFIX
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.zip\shell\ZipRARExtractHere"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.zip\shell\ZipRARExtractToFolder"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.zip\shell\ZipRAROpen"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.zip\shell\ZipRARTest"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.rar\shell\ZipRARExtractHere"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.rar\shell\ZipRARExtractToFolder"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.rar\shell\ZipRAROpen"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.rar\shell\ZipRARTest"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.7z\shell\ZipRARExtractHere"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.7z\shell\ZipRARExtractToFolder"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.7z\shell\ZipRAROpen"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.7z\shell\ZipRARTest"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.tar\shell\ZipRARExtractHere"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.tar\shell\ZipRARExtractToFolder"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.tar\shell\ZipRAROpen"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.tar\shell\ZipRARTest"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.gz\shell\ZipRARExtractHere"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.gz\shell\ZipRARExtractToFolder"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.gz\shell\ZipRAROpen"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.gz\shell\ZipRARTest"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.bz2\shell\ZipRARExtractHere"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.bz2\shell\ZipRARExtractToFolder"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.bz2\shell\ZipRAROpen"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.bz2\shell\ZipRARTest"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.xz\shell\ZipRARExtractHere"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.xz\shell\ZipRARExtractToFolder"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.xz\shell\ZipRAROpen"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.xz\shell\ZipRARTest"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.tgz\shell\ZipRARExtractHere"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.tgz\shell\ZipRARExtractToFolder"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.tgz\shell\ZipRAROpen"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.tgz\shell\ZipRARTest"
  DeleteRegKey ${ROOT} "${PREFIX}*\shell\ZipRARAdd"
  DeleteRegKey ${ROOT} "${PREFIX}Directory\shell\ZipRARAdd"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.zip\shell\ZipRAR"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.rar\shell\ZipRAR"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.7z\shell\ZipRAR"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.tar\shell\ZipRAR"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.gz\shell\ZipRAR"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.bz2\shell\ZipRAR"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.xz\shell\ZipRAR"
  DeleteRegKey ${ROOT} "${PREFIX}SystemFileAssociations\.tgz\shell\ZipRAR"
  DeleteRegKey ${ROOT} "${PREFIX}*\shell\ZipRAR"
  DeleteRegKey ${ROOT} "${PREFIX}Directory\shell\ZipRAR"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  Call RegisterZipRARContextMenu
  ; Context menu + file associations are opt-in inside the app
  ; (Settings > Integration). Nothing is written here so the
  ; install stays clean and reversible.
  ;
  ; Silent/passive installs have no option page, so the default
  ; (also install Rar) is applied here. Interactive installs ask
  ; on the Rar option page after this step. /NORAR skips Rar.
  ${If} $InstallRar == "1"
  ${AndIf} $RarDetected != "1"
    ${If} ${Silent}
      Call InstallRarFromRarlab
    ${ElseIf} $RarPassive = 1
      Call InstallRarFromRarlab
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Remove opt-in integration entries if the user enabled them.
  ; RARLAB Rar is never touched: it is the user's own install.
  SetShellVarContext current
  !insertmacro ZipRARDeleteVerbs HKCU "Software\Classes\"
  !insertmacro ZipRARDeleteVerbs HKCR ""
!macroend
