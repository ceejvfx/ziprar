; ZipRAR by CJVFX — NSIS installer hooks (Legacy build)
; The Legacy build supports Windows 7 SP1, 8, 8.1, 10 and 11
; (32-bit and 64-bit) by bundling the WebView2 Fixed Version
; Runtime 109.0.1518.78, the last WebView2 release for Windows 7/8.
!include "WinVer.nsh"
!include "LogicLib.nsh"

!macro NSIS_HOOK_PREINSTALL
  ; Refuse Windows versions older than Windows 7.
  ${If} ${AtMostWinVista}
    MessageBox MB_OK|MB_ICONSTOP "ZipRAR by CJVFX (Legacy) needs Windows 7 SP1 or higher.$\r$\n$\r$\nThis PC is running an older version of Windows, so setup cannot continue."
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
