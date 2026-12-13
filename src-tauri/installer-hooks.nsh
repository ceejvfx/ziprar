; ZipRAR by CJVFX — NSIS installer hooks
!include "WinVer.nsh"
!include "LogicLib.nsh"
; Windows 10 (1803+) or higher is required (WebView2 evergreen runtime).

!macro NSIS_HOOK_PREINSTALL
  ; Refuse to install on Windows versions older than Windows 10.
  ${If} ${AtMostWin8.1}
    MessageBox MB_OK|MB_ICONSTOP "ZipRAR by CJVFX needs Windows 10 or higher.$\r$\n$\r$\nThis PC is running an older version of Windows, so setup cannot continue."
    Abort
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Context menu + file associations are opt-in inside the app
  ; (Settings > Integration). Nothing is written here so the
  ; install stays clean and reversible.
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Remove opt-in integration entries if the user enabled them.
  DeleteRegKey HKCR "SystemFileAssociations\.zip\shell\ZipRAR"
  DeleteRegKey HKCR "SystemFileAssociations\.rar\shell\ZipRAR"
  DeleteRegKey HKCR "SystemFileAssociations\.7z\shell\ZipRAR"
  DeleteRegKey HKCR "SystemFileAssociations\.tar\shell\ZipRAR"
  DeleteRegKey HKCR "SystemFileAssociations\.gz\shell\ZipRAR"
  DeleteRegKey HKCR "Directory\shell\ZipRAR"
  DeleteRegKey HKCR "*\shell\ZipRAR"
  DeleteRegKey HKCR "ZipRAR.Archive"
!macroend
