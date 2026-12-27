Unicode true
RequestExecutionLevel user
ManifestDPIAware true
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "nsDialogs.nsh"
!include "hooks.nsh"
!define PRODUCTNAME "ArcRelay"
!define MAINBINARYNAME "arcrelay-desktop"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\ArcRelay"
!define APPID "Software\Classes\AppUserModelId\com.arcrelay.desktop"
Name "ArcRelay"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\ArcRelay"
Var UpdateMode
Var PassiveMode
Var Relaunch
Var DeleteAppDataCheckbox
Var DeleteAppDataCheckboxState
Var ArcRelayPreviousVersion

!define MUI_ICON "..\..\icons\icon.ico"
!define MUI_UNICON "..\..\icons\icon.ico"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_BITMAP "..\assets\header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "..\assets\sidebar.bmp"
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!define MUI_FINISHPAGE_RUN "$INSTDIR\${MAINBINARYNAME}.exe"
!define MUI_FINISHPAGE_TITLE "$(arcrelayFinishTitle)"
!define MUI_FINISHPAGE_TEXT "$(arcrelayFinishText)"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
UninstPage custom un.DataOptions un.SaveDataOptions
!insertmacro MUI_UNPAGE_INSTFILES
!macro Locale language
  !insertmacro MUI_LANGUAGE "${language}"
  !include /CHARSET=UTF8 "languages\${language}.nsh"
!macroend
!insertmacro Locale English
!insertmacro Locale SimpChinese
!insertmacro Locale German
!insertmacro Locale French
!insertmacro Locale Spanish
!insertmacro Locale PortugueseBR
!insertmacro Locale Japanese
!insertmacro Locale Korean

Function .onInit
  SetRegView 64
  SetShellVarContext current
  ReadRegStr $ArcRelayPreviousVersion HKCU "${UNINSTKEY}" "DisplayVersion"
  ReadRegStr $0 HKCU "${UNINSTKEY}" "InstallLocation"
  ; Previous installations stored a quoted path.
  ${If} $0 != ""
    ${If} $0 != $INSTDIR
      StrCpy $1 $0 1
      ${If} $1 == '"'
        StrCpy $0 $0 -1 1
      ${EndIf}
      IfFileExists "$0\${MAINBINARYNAME}.exe" 0 +2
        StrCpy $INSTDIR $0
    ${EndIf}
  ${EndIf}
  ${GetParameters} $1
  ClearErrors
  ${GetOptions} $1 "/P" $0
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $1 "/UPDATE" $0
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
    StrCpy $PassiveMode 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $1 "/R" $0
  ${IfNot} ${Errors}
    StrCpy $Relaunch 1
  ${EndIf}
FunctionEnd

Function SkipIfPassive
  ${If} $PassiveMode = 1
    Abort
  ${EndIf}
FunctionEnd

; Allow the host and its Rune subprocess to exit before touching any files.
!macro CheckRunning
  StrCpy $1 40
  retry:
    IfFileExists "$INSTDIR\${MAINBINARYNAME}.exe" 0 ready
    ClearErrors
    FileOpen $0 "$INSTDIR\${MAINBINARYNAME}.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      Goto ready
    ${EndIf}
    Sleep 250
    IntOp $1 $1 - 1
    IntCmp $1 0 blocked retry retry
  blocked:
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(appRunning)" /SD IDCANCEL IDRETRY retry
    Abort
  ready:
!macroend

Section "ArcRelay"
  !insertmacro CheckRunning
  SetOutPath "$INSTDIR"
  File /r "${STAGE}\*"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "ArcRelay"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\${MAINBINARYNAME}.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "MainBinaryName" "${MAINBINARYNAME}.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  WriteRegStr HKCU "${APPID}" "DisplayName" "ArcRelay"
  WriteRegStr HKCU "${APPID}" "IconUri" "$INSTDIR\${MAINBINARYNAME}.exe"
  CreateShortcut "$SMPROGRAMS\ArcRelay.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  ${If} $ArcRelayPreviousVersion == ""
    CreateShortcut "$DESKTOP\ArcRelay.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  ${EndIf}
  !insertmacro NSIS_HOOK_POSTINSTALL
  ${If} $PassiveMode = 1
    SetAutoClose true
    ${If} $Relaunch = 1
      Exec '"$INSTDIR\${MAINBINARYNAME}.exe"'
    ${EndIf}
  ${EndIf}
SectionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext current
  StrCpy $DeleteAppDataCheckboxState 0
  ${GetParameters} $1
  ClearErrors
  ${GetOptions} $1 "/UPDATE" $0
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
FunctionEnd

Function un.DataOptions
  ${If} $UpdateMode = 1
    Abort
  ${EndIf}
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateCheckbox} 0 10u 100% 32u "$(deleteAppData)"
  Pop $DeleteAppDataCheckbox
  nsDialogs::Show
FunctionEnd

Function un.SaveDataOptions
  ${NSD_GetState} $DeleteAppDataCheckbox $DeleteAppDataCheckboxState
FunctionEnd

Section "Uninstall"
  !insertmacro CheckRunning
  !insertmacro NSIS_HOOK_PREUNINSTALL
  !include /CHARSET=UTF8 "${REMOVE_FILES}"
  Delete "$INSTDIR\uninstall.exe"
  Delete "$SMPROGRAMS\ArcRelay.lnk"
  Delete "$DESKTOP\ArcRelay.lnk"
  DeleteRegKey HKCU "${APPID}"
  DeleteRegKey HKCU "${UNINSTKEY}"
  !insertmacro NSIS_HOOK_POSTUNINSTALL
  RMDir "$INSTDIR"
SectionEnd
