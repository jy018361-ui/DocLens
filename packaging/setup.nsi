Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"
!include "WinVer.nsh"
!define RUNTIMEKEY "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
!define APPKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\DocLens.OCR"
!define MUI_ICON "..\src-tauri\icons\icon.ico"
!define MUI_UNICON "..\src-tauri\icons\icon.ico"
Name "DocLens 文档助手"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\DocLens"
RequestExecutionLevel user
SetCompressor /FINAL zlib
SetDatablockOptimize on
ShowInstDetails show
VIProductVersion "${APPVERSION}.0"
VIAddVersionKey "ProductName" "DocLens"
VIAddVersionKey "FileDescription" "DocLens 文档助手 · Windows x64"
VIAddVersionKey "FileVersion" "${APPVERSION}"
VIAddVersionKey "LegalCopyright" "DocLens"
!define MUI_WELCOMEPAGE_TITLE "安装 DocLens 文档助手"
!define MUI_WELCOMEPAGE_TEXT "在本机读取文档、表格与图片，直接提问或核对，支持导出 Excel 和 Word。$\r$\n$\r$\n安装程序将为当前用户安装 DocLens，创建桌面快捷方式。若缺少 WebView2，将安装随附的 Microsoft WebView2 运行库。$\r$\n$\r$\nOCR 无需联网。智能分析使用的 Qwen 模型约 20.54 GB，可在应用内按需下载或导入。$\r$\n$\r$\n安装前请退出已打开的 DocLens。"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\DocLens.exe"
!define MUI_FINISHPAGE_RUN_TEXT "启动 DocLens"
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "卸载程序将移除 DocLens 和快捷方式。已下载的模型、本地会话、识别缓存与自定义模板将保留。"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
Var ExtractOnly
Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "此版本仅适用于 Windows 10/11 x64。"
    Abort
  ${EndIf}
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "请使用 Windows 10 或 11。"
    Abort
  ${EndIf}
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/EXTRACTONLY" $1
  ${IfNot} ${Errors}
    StrCpy $ExtractOnly 1
  ${EndIf}
FunctionEnd
Function FindWebView
  SetRegView 32
  ReadRegStr $0 HKLM "${RUNTIMEKEY}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ReadRegStr $0 HKCU "${RUNTIMEKEY}" "pv"
  ${EndIf}
  SetRegView 64
FunctionEnd
Section
  SetShellVarContext current
  Call FindWebView
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    StrCpy $1 1
  ${Else}
    StrCpy $1 0
  ${EndIf}
  ${If} $1 == 1
  ${OrIf} $ExtractOnly == 1
    InitPluginsDir
    SetOutPath "$PLUGINSDIR"
    SetCompress off
    File /oname=WebView2.exe "${WEBVIEW}"
    SetCompress auto
    ${If} $ExtractOnly == 1
      CreateDirectory "$INSTDIR"
      CopyFiles /SILENT "$PLUGINSDIR\WebView2.exe" "$INSTDIR\"
    ${Else}
      DetailPrint "正在安装 Microsoft Edge WebView2 运行库…"
      ExecWait '"$PLUGINSDIR\WebView2.exe" /silent /install' $2
      Call FindWebView
      ${If} $0 == ""
      ${OrIf} $0 == "0.0.0.0"
         MessageBox MB_OK|MB_ICONSTOP "WebView2 安装失败（$2），请联系管理员安装 Microsoft WebView2 后重试。" /SD IDOK
         SetErrorLevel 1
         Abort
      ${EndIf}
    ${EndIf}
  ${EndIf}
  SetOutPath "$INSTDIR"
  File /r "${PAYLOAD}\*"
  ${If} $ExtractOnly != 1
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    Delete "$DESKTOP\DocLens 文档摘录.lnk"
    Delete "$SMPROGRAMS\DocLens 文档摘录.lnk"
    CreateShortcut "$DESKTOP\DocLens 文档助手.lnk" "$INSTDIR\DocLens.exe"
    CreateShortcut "$SMPROGRAMS\DocLens 文档助手.lnk" "$INSTDIR\DocLens.exe"
    WriteRegStr HKCU "${APPKEY}" "DisplayName" "DocLens 文档助手"
    WriteRegStr HKCU "${APPKEY}" "DisplayVersion" "${APPVERSION}"
    WriteRegStr HKCU "${APPKEY}" "DisplayIcon" "$INSTDIR\DocLens.exe"
    WriteRegStr HKCU "${APPKEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${APPKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegDWORD HKCU "${APPKEY}" "NoModify" 1
    WriteRegDWORD HKCU "${APPKEY}" "NoRepair" 1
  ${EndIf}
SectionEnd
Section "Uninstall"
  SetShellVarContext current
  SetRegView 64
  !include "${FILELIST}"
  Delete "$DESKTOP\DocLens 文档助手.lnk"
  Delete "$SMPROGRAMS\DocLens 文档助手.lnk"
  DeleteRegKey HKCU "${APPKEY}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
