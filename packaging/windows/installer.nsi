; The installer for Windows: for the current user, without administrator rights.
;   makensis -DVERSION=3.0.0 -DFILES=<folder with the programs> -DOUT=<setup.exe> installer.nsi
Unicode true
SetCompressor /SOLID lzma
!include MUI2.nsh
!include FileFunc.nsh

!define NAME "vr_hv1's Music Player"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\vr_hv1MusicPlayer"

Name "${NAME}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\vr_hv1 Music Player"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
RequestExecutionLevel user
ManifestDPIAware true
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT licence"

!define MUI_ICON "..\..\assets\icon.ico"
!define MUI_UNICON "..\..\assets\icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\lavanda.exe"
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(DESKTOP_ICON)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION DesktopIcon
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Korean"
!insertmacro MUI_LANGUAGE "Japanese"

LangString DESKTOP_ICON ${LANG_ENGLISH} "Put an icon on the desktop"
LangString DESKTOP_ICON ${LANG_KOREAN} "바탕 화면에 아이콘 만들기"
LangString DESKTOP_ICON ${LANG_JAPANESE} "デスクトップにアイコンを作成する"
LangString STILL_OPEN ${LANG_ENGLISH} "The player is still open. Please close it (also in the corner next to the clock), then try again."
LangString STILL_OPEN ${LANG_KOREAN} "플레이어가 아직 실행 중입니다. (시계 옆의 아이콘도) 닫은 다음 다시 시도해 주세요."
LangString STILL_OPEN ${LANG_JAPANESE} "プレーヤーがまだ開いています。（時計の横のアイコンも）閉じてから、もう一度お試しください。"
LangString NEW_WINDOWS ${LANG_ENGLISH} "The player needs 64-bit Windows 10 or newer."
LangString NEW_WINDOWS ${LANG_KOREAN} "이 플레이어는 64비트 Windows 10 이상이 필요합니다."
LangString NEW_WINDOWS ${LANG_JAPANESE} "このプレーヤーには 64 ビット版の Windows 10 以降が必要です。"

!include WinVer.nsh
!include x64.nsh

Function .onInit
  ${IfNot} ${AtLeastWin10}
  ${OrIfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "$(NEW_WINDOWS)"
    Abort
  ${EndIf}
FunctionEnd

; A program that is running can't be written to.
!macro WaitUntilClosed file
  retry_${file}:
  ${If} ${FileExists} "$INSTDIR\${file}"
    ClearErrors
    FileOpen $0 "$INSTDIR\${file}" a
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(STILL_OPEN)" /SD IDCANCEL IDRETRY retry_${file}
      Abort
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

Section
  !insertmacro WaitUntilClosed lavanda.exe
  !insertmacro WaitUntilClosed vrmusic.exe
  SetOutPath "$INSTDIR"
  File "${FILES}\lavanda.exe"
  File "${FILES}\vrmusic.exe"
  File "${FILES}\LICENSE.txt"
  File "${FILES}\README.txt"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortCut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\lavanda.exe"
  CreateShortCut "$SMPROGRAMS\${NAME} (terminal).lnk" "$INSTDIR\vrmusic.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\lavanda.exe"
  WriteRegStr HKCU "${KEY}" "Publisher" "CodingTort"
  WriteRegStr HKCU "${KEY}" "URLInfoAbout" "https://github.com/CodingTort/vr_hv1-music-player"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" $0
SectionEnd

Function DesktopIcon
  CreateShortCut "$DESKTOP\${NAME}.lnk" "$INSTDIR\lavanda.exe"
FunctionEnd

; Music, playlists and settings stay where they are.
Section "Uninstall"
  !insertmacro WaitUntilClosed lavanda.exe
  !insertmacro WaitUntilClosed vrmusic.exe
  Delete "$INSTDIR\lavanda.exe"
  Delete "$INSTDIR\vrmusic.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$SMPROGRAMS\${NAME} (terminal).lnk"
  Delete "$DESKTOP\${NAME}.lnk"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\CodingTort.MusicPlayer"
SectionEnd
