; GitNest Rust (gpui-kit) Windows NSIS 安装包脚本
; 支持自动识别并覆盖升级旧版 Electron（HKLM / HKCU，64 位注册表视图）与新版 Rust 安装，并保留 %APPDATA%\GitNest 用户数据

Unicode true
SetCompressor /SOLID lzma

!ifndef APP_VERSION
  !define APP_VERSION "0.1.0"
!endif
!ifndef APP_EXE
  !error "必须通过 /DAPP_EXE=... 指定 Release 可执行文件路径"
!endif
!ifndef APP_ICON
  !error "必须通过 /DAPP_ICON=... 指定 ICO 图标路径"
!endif
!ifndef OUT_FILE
  !error "必须通过 /DOUT_FILE=... 指定输出安装包路径"
!endif

!define APP_NAME "GitNest"
!define APP_PUBLISHER "GitNest Contributors"
!define APP_EXE_NAME "GitNest.exe"
!define APP_ICON_NAME "gitnest.ico"
!define UNINSTALL_FILENAME "Uninstall GitNest.exe"
!define UNINSTALL_REG_SUBKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\io.gitnest.desktop"
; electron-builder 对 appId=io.gitnest.desktop 生成的固定 GUID 子键
!define LEGACY_ELECTRON_GUID "a1778e82-5bb2-5c6a-b4c4-a5585db53a6a"
!define LEGACY_ELECTRON_INFO_KEY "Software\${LEGACY_ELECTRON_GUID}"
!define LEGACY_ELECTRON_UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${LEGACY_ELECTRON_GUID}"

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "StrFunc.nsh"
!include "x64.nsh"

${StrStr}
${UnStrStr}
${StrCase}
${UnStrCase}

Var InstallScope
Var DetectedVersion
Var DetectedBanner
Var DetectedDirNote
Var HasExistingInstall
Var ExplicitDirOverride

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\GitNest"
; 使用 highest：管理员账户启动时自动 UAC 提权以覆盖 HKLM / Program Files / Public 快捷方式
RequestExecutionLevel highest
ShowInstDetails show
ShowUnInstDetails show

VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey /LANG=2052 "ProductName" "${APP_NAME}"
VIAddVersionKey /LANG=2052 "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey /LANG=2052 "FileDescription" "${APP_NAME} 安装程序"
VIAddVersionKey /LANG=2052 "FileVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=2052 "ProductVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=2052 "LegalCopyright" "Copyright (c) 2026 ${APP_PUBLISHER}"

!define MUI_ICON "${APP_ICON}"
!define MUI_UNICON "${APP_ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE_NAME}"
!define MUI_FINISHPAGE_RUN_TEXT "安装完成后立即启动 ${APP_NAME}"
!define MUI_WELCOMEPAGE_TEXT "欢迎安装 ${APP_NAME} ${APP_VERSION}（Rust 原生版）。$\r$\n$\r$\n$DetectedBanner"
!define MUI_DIRECTORYPAGE_TEXT_TOP "$DetectedDirNote"
!define MUI_UNCONFIRMPAGE_TEXT_TOP "将卸载 ${APP_NAME} 程序及快捷方式。%APPDATA%\GitNest 中的工作区、配置和凭据数据将被保留。"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "SimpChinese"

; 校验候选目录中确实存在 GitNest 可执行文件或卸载器，防止误用失效注册表残留
Function ValidateCandidateDir
  Pop $R0
  ${If} $R0 == ""
    Push ""
    Return
  ${EndIf}
  ; 去除可能存在的末尾反斜杠
  StrCpy $R1 $R0 1 -1
  ${If} $R1 == "\"
    StrCpy $R0 $R0 -1
  ${EndIf}
  ${If} ${FileExists} "$R0\${APP_EXE_NAME}"
  ${OrIf} ${FileExists} "$R0\${UNINSTALL_FILENAME}"
    Push $R0
  ${Else}
    Push ""
  ${EndIf}
FunctionEnd

; 按优先级探测已安装的 Rust 版 / 旧版 Electron 版（HKLM 64 位与 HKCU 64 位）
Function DetectExistingInstallation
  Push $0
  Push $1
  Push $2

  StrCpy $HasExistingInstall "0"
  StrCpy $InstallScope "current"
  StrCpy $DetectedVersion ""

  ; 1. 新版 Rust（HKLM all-users）
  ReadRegStr $0 HKLM "${UNINSTALL_REG_SUBKEY}" "InstallLocation"
  Push $0
  Call ValidateCandidateDir
  Pop $0
  ${If} $0 != ""
    StrCpy $HasExistingInstall "1"
    StrCpy $InstallScope "all"
    ReadRegStr $DetectedVersion HKLM "${UNINSTALL_REG_SUBKEY}" "DisplayVersion"
    Goto _detect_done
  ${EndIf}

  ; 2. 新版 Rust（HKCU current-user）
  ReadRegStr $0 HKCU "${UNINSTALL_REG_SUBKEY}" "InstallLocation"
  Push $0
  Call ValidateCandidateDir
  Pop $0
  ${If} $0 != ""
    StrCpy $HasExistingInstall "1"
    StrCpy $InstallScope "current"
    ReadRegStr $DetectedVersion HKCU "${UNINSTALL_REG_SUBKEY}" "DisplayVersion"
    Goto _detect_done
  ${EndIf}

  ; 3. 旧版 Electron（HKLM all-users，electron-builder 将 InstallLocation 写在 Software\<GUID>）
  ReadRegStr $0 HKLM "${LEGACY_ELECTRON_INFO_KEY}" "InstallLocation"
  Push $0
  Call ValidateCandidateDir
  Pop $0
  ${If} $0 != ""
    StrCpy $HasExistingInstall "1"
    StrCpy $InstallScope "all"
    ReadRegStr $DetectedVersion HKLM "${LEGACY_ELECTRON_UNINSTALL_KEY}" "DisplayVersion"
    Goto _detect_done
  ${EndIf}

  ; 4. 旧版 Electron（HKCU current-user）
  ReadRegStr $0 HKCU "${LEGACY_ELECTRON_INFO_KEY}" "InstallLocation"
  Push $0
  Call ValidateCandidateDir
  Pop $0
  ${If} $0 != ""
    StrCpy $HasExistingInstall "1"
    StrCpy $InstallScope "current"
    ReadRegStr $DetectedVersion HKCU "${LEGACY_ELECTRON_UNINSTALL_KEY}" "DisplayVersion"
    Goto _detect_done
  ${EndIf}

  ; 5. 兜底扫描 Uninstall\*\UninstallString（覆盖未来或变更 appId 的旧安装）
  StrCpy $1 0
  ${Do}
    EnumRegKey $2 HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall" $1
    ${If} $2 == ""
      ${Break}
    ${EndIf}
    ReadRegStr $0 HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\$2" "DisplayName"
    ${StrStr} $0 "$0" "GitNest"
    ${If} $0 != ""
      ReadRegStr $0 HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\$2" "InstallLocation"
      Push $0
      Call ValidateCandidateDir
      Pop $0
      ${If} $0 != ""
        StrCpy $HasExistingInstall "1"
        StrCpy $InstallScope "all"
        ReadRegStr $DetectedVersion HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\$2" "DisplayVersion"
        Goto _detect_done
      ${EndIf}
    ${EndIf}
    IntOp $1 $1 + 1
  ${Loop}

  StrCpy $1 0
  ${Do}
    EnumRegKey $2 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall" $1
    ${If} $2 == ""
      ${Break}
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\$2" "DisplayName"
    ${StrStr} $0 "$0" "GitNest"
    ${If} $0 != ""
      ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\$2" "InstallLocation"
      Push $0
      Call ValidateCandidateDir
      Pop $0
      ${If} $0 != ""
        StrCpy $HasExistingInstall "1"
        StrCpy $InstallScope "current"
        ReadRegStr $DetectedVersion HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\$2" "DisplayVersion"
        Goto _detect_done
      ${EndIf}
    ${EndIf}
    IntOp $1 $1 + 1
  ${Loop}

  StrCpy $0 ""

_detect_done:
  ${If} $HasExistingInstall == "1"
    ${If} $ExplicitDirOverride != "1"
      StrCpy $INSTDIR "$0"
    ${EndIf}
    ${If} $DetectedVersion == ""
      StrCpy $DetectedVersion "未知"
    ${EndIf}
    ${If} $InstallScope == "all"
      StrCpy $DetectedBanner "已检测到本机安装（所有用户）：GitNest $DetectedVersion$\r$\n安装目录：$INSTDIR$\r$\n$\r$\n继续将直接覆盖升级为 Rust 原生版，清理旧版 Electron 运行时文件，并完整保留 %APPDATA%\GitNest 中的工作区、配置和凭据数据。"
      StrCpy $DetectedDirNote "已自动定位到旧版安装目录（所有用户）。保持默认即可覆盖升级并保留 %APPDATA%\GitNest 用户数据。"
    ${Else}
      StrCpy $DetectedBanner "已检测到本机安装（当前用户）：GitNest $DetectedVersion$\r$\n安装目录：$INSTDIR$\r$\n$\r$\n继续将直接覆盖升级为 Rust 原生版，清理旧版 Electron 运行时文件，并完整保留 %APPDATA%\GitNest 中的工作区、配置和凭据数据。"
      StrCpy $DetectedDirNote "已自动定位到旧版安装目录（当前用户）。保持默认即可覆盖升级并保留 %APPDATA%\GitNest 用户数据。"
    ${EndIf}
  ${Else}
    StrCpy $DetectedBanner "未检测到已安装的 GitNest，将在以下默认位置执行全新安装（当前用户）：$\r$\n$INSTDIR$\r$\n$\r$\n若旧版安装在其他目录，可在下一步手动选择该目录进行覆盖安装。%APPDATA%\GitNest 数据将完整保留。"
    StrCpy $DetectedDirNote "请选择 ${APP_NAME} 的安装位置。若选择了旧版 Electron 所在目录，安装程序将自动清理旧版运行时并保留全部用户数据。"
  ${EndIf}

  Pop $2
  Pop $1
  Pop $0
FunctionEnd

; 自动结束正在运行的 GitNest（支持托盘优雅退出 -> 强制结束进程树 -> 文件句柄解锁轮询，兼容交互与 /S 静默模式）
!macro GITNEST_ENSURE_APP_CLOSED UN_PREFIX ACTION_LABEL
Function ${UN_PREFIX}EnsureAppClosed
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4

  ${Do}
    nsExec::ExecToStack '"$SYSDIR\tasklist.exe" /FI "IMAGENAME eq ${APP_EXE_NAME}" /FO CSV /NH'
    Pop $0
    Pop $1
    !if "${UN_PREFIX}" == "un."
      ${UnStrCase} $1 "$1" "L"
      ${UnStrStr} $2 "$1" "gitnest.exe"
    !else
      ${StrCase} $1 "$1" "L"
      ${StrStr} $2 "$1" "gitnest.exe"
    !endif

    ${If} $2 != ""
      DetailPrint "检测到 ${APP_NAME} 正在运行，正在自动请求安全退出..."
      ; 1) 优先向新版 Rust 托盘宿主窗口发送 WM_GITNEST_QUIT (WM_APP + 99 = 0x8063)，移除托盘图标并安全退出
      FindWindow $0 "GitNestTrayHostClass" "GitNestTrayHost"
      ${If} $0 != 0
        SendMessage $0 0x8063 0 0 /TIMEOUT=1500
      ${EndIf}
      ; 同时发送常规窗口关闭请求（兼容旧版 Electron 与普通主窗口）
      nsExec::ExecToStack '"$SYSDIR\taskkill.exe" /IM ${APP_EXE_NAME}'
      Pop $0
      Pop $1

      StrCpy $3 0
      ${DoWhile} $3 < 6
        Sleep 250
        nsExec::ExecToStack '"$SYSDIR\tasklist.exe" /FI "IMAGENAME eq ${APP_EXE_NAME}" /FO CSV /NH'
        Pop $0
        Pop $1
        !if "${UN_PREFIX}" == "un."
          ${UnStrCase} $1 "$1" "L"
          ${UnStrStr} $2 "$1" "gitnest.exe"
        !else
          ${StrCase} $1 "$1" "L"
          ${StrStr} $2 "$1" "gitnest.exe"
        !endif
        ${If} $2 == ""
          ${Break}
        ${EndIf}
        IntOp $3 $3 + 1
      ${Loop}

      ; 2) 若后台托盘旧进程或 Electron 子进程仍驻留，自动强制结束进程树
      ${If} $2 != ""
        DetailPrint "${APP_NAME} 仍在后台驻留，正在自动结束进程树..."
        nsExec::ExecToStack '"$SYSDIR\taskkill.exe" /F /T /IM ${APP_EXE_NAME}'
        Pop $0
        Pop $1
        StrCpy $3 0
        ${DoWhile} $3 < 16
          Sleep 250
          nsExec::ExecToStack '"$SYSDIR\tasklist.exe" /FI "IMAGENAME eq ${APP_EXE_NAME}" /FO CSV /NH'
          Pop $0
          Pop $1
          !if "${UN_PREFIX}" == "un."
            ${UnStrCase} $1 "$1" "L"
            ${UnStrStr} $2 "$1" "gitnest.exe"
          !else
            ${StrCase} $1 "$1" "L"
            ${StrStr} $2 "$1" "gitnest.exe"
          !endif
          ${If} $2 == ""
            ${Break}
          ${EndIf}
          IntOp $3 $3 + 1
        ${Loop}
      ${EndIf}
    ${EndIf}

    ; 3) 等待目标可执行文件句柄彻底释放，防止进程刚退出时覆盖失败
    StrCpy $4 "0"
    ${If} $2 == ""
      ${If} ${FileExists} "$INSTDIR\${APP_EXE_NAME}"
        StrCpy $3 0
        ${DoWhile} $3 < 12
          ClearErrors
          FileOpen $0 "$INSTDIR\${APP_EXE_NAME}" a
          ${IfNot} ${Errors}
            FileClose $0
            StrCpy $4 "1"
            ${Break}
          ${EndIf}
          Sleep 250
          IntOp $3 $3 + 1
        ${Loop}
      ${Else}
        StrCpy $4 "1"
      ${EndIf}
    ${EndIf}

    ${If} $4 == "1"
      ${Break}
    ${EndIf}

    ${If} ${Silent}
      Pop $4
      Pop $3
      Pop $2
      Pop $1
      Pop $0
      SetErrorLevel 2
      Abort
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "无法自动结束正在运行的 ${APP_NAME}（可能由更高权限账户启动或文件仍被占用）。请手动关闭 ${APP_NAME} 后点击“重试”，或点击“取消”退出${ACTION_LABEL}。" IDRETRY +7
    Pop $4
    Pop $3
    Pop $2
    Pop $1
    Pop $0
    Abort
  ${Loop}

  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd
!macroend

!insertmacro GITNEST_ENSURE_APP_CLOSED "" "安装"
!insertmacro GITNEST_ENSURE_APP_CLOSED "un." "卸载"

; 清理指向同一安装目录的旧版 Electron 卸载登记项（同时兼容 HKLM / HKCU 64 位视图）
Function RemoveLegacyElectronUninstallKeys
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5

  ; 移除 electron-builder 的固定 GUID 安装信息与卸载键（仅当指向当前 $INSTDIR 时）
  ReadRegStr $3 SHCTX "${LEGACY_ELECTRON_INFO_KEY}" "InstallLocation"
  StrCpy $5 "$INSTDIR"
  ${If} $3 == "$5"
  ${OrIf} $3 == "$5\"
    DetailPrint "移除旧版 Electron 安装信息登记项：${LEGACY_ELECTRON_GUID}"
    DeleteRegKey SHCTX "${LEGACY_ELECTRON_INFO_KEY}"
    DeleteRegKey SHCTX "${LEGACY_ELECTRON_UNINSTALL_KEY}"
  ${EndIf}

  ; 若 UninstallString 指向当前目录也清理
  ReadRegStr $3 SHCTX "${LEGACY_ELECTRON_UNINSTALL_KEY}" "UninstallString"
  ${StrStr} $4 "$3" "$INSTDIR\"
  ${If} $4 != ""
    DetailPrint "移除旧版 Electron 卸载登记项：${LEGACY_ELECTRON_GUID}"
    DeleteRegKey SHCTX "${LEGACY_ELECTRON_UNINSTALL_KEY}"
    DeleteRegKey SHCTX "${LEGACY_ELECTRON_INFO_KEY}"
  ${EndIf}

  ; 兜底清理 SHCTX 下其他指向当前 $INSTDIR 的 GitNest 卸载键
  StrCpy $0 0
  ${Do}
    EnumRegKey $1 SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall" $0
    ${If} $1 == ""
      ${Break}
    ${EndIf}
    ${If} $1 == "io.gitnest.desktop"
      IntOp $0 $0 + 1
      ${Continue}
    ${EndIf}
    ReadRegStr $2 SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\$1" "DisplayName"
    ReadRegStr $3 SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\$1" "UninstallString"
    ${StrStr} $4 "$2" "GitNest"
    ${If} $4 != ""
      ${StrStr} $4 "$3" "$INSTDIR\"
      ${If} $4 != ""
        DetailPrint "移除旧版卸载登记项：$1 ($2)"
        DeleteRegKey SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\$1"
        ${Continue}
      ${EndIf}
    ${EndIf}
    IntOp $0 $0 + 1
  ${Loop}

  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

; 仅当检测到 resources\app.asar（Electron 打包特征）时，清理旧版 Electron 运行时残留文件
Function CleanupLegacyElectronPayload
  ${IfNot} ${FileExists} "$INSTDIR\resources\app.asar"
    Return
  ${EndIf}
  DetailPrint "检测到旧版 Electron 打包文件，正在清理冗余运行时..."
  RMDir /r "$INSTDIR\locales"
  RMDir /r "$INSTDIR\resources"
  Delete "$INSTDIR\chrome_100_percent.pak"
  Delete "$INSTDIR\chrome_200_percent.pak"
  Delete "$INSTDIR\d3dcompiler_47.dll"
  Delete "$INSTDIR\dxcompiler.dll"
  Delete "$INSTDIR\dxil.dll"
  Delete "$INSTDIR\ffmpeg.dll"
  Delete "$INSTDIR\icudtl.dat"
  Delete "$INSTDIR\LICENSE.electron.txt"
  Delete "$INSTDIR\LICENSES.chromium.html"
  Delete "$INSTDIR\resources.pak"
  Delete "$INSTDIR\snapshot_blob.bin"
  Delete "$INSTDIR\v8_context_snapshot.bin"
  Delete "$INSTDIR\vk_swiftshader_icd.json"
  Delete "$INSTDIR\vk_swiftshader.dll"
  Delete "$INSTDIR\vulkan-1.dll"
  Delete "$INSTDIR\elevate.exe"
FunctionEnd

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "${APP_NAME} 仅支持 64 位 Windows（x64）。"
    Abort
  ${EndIf}

  ; 必须切换到 64 位注册表视图，否则 32 位 NSIS 会被重定向到 WOW6432Node
  SetRegView 64

  ; 若命令行显式传入 /D=... 则不覆盖用户指定路径
  StrCpy $ExplicitDirOverride "0"
  ${If} $INSTDIR != "$LOCALAPPDATA\Programs\GitNest"
    StrCpy $ExplicitDirOverride "1"
  ${EndIf}

  Call DetectExistingInstallation

  ${If} $InstallScope == "all"
    SetShellVarContext all
    UserInfo::GetAccountType
    Pop $0
    ${If} $0 != "Admin"
      ${If} ${Silent}
        SetErrorLevel 5
        Abort
      ${EndIf}
      MessageBox MB_OK|MB_ICONSTOP "检测到现有 ${APP_NAME} 为所有用户安装（$INSTDIR），需要管理员权限才能覆盖升级。请右键安装包选择“以管理员身份运行”。"
      Abort
    ${EndIf}
  ${Else}
    SetShellVarContext current
  ${EndIf}
FunctionEnd

Function un.onInit
  SetRegView 64
  ; 判断卸载项所属范围（HKLM 所有用户 / HKCU 当前用户）
  ReadRegStr $0 HKLM "${UNINSTALL_REG_SUBKEY}" "UninstallString"
  ${If} $0 != ""
    SetShellVarContext all
  ${Else}
    SetShellVarContext current
  ${EndIf}
FunctionEnd

Section "${APP_NAME}" SecMain
  SectionIn RO

  Call EnsureAppClosed

  SetOutPath "$INSTDIR"
  Call RemoveLegacyElectronUninstallKeys
  Call CleanupLegacyElectronPayload

  File "/oname=${APP_EXE_NAME}" "${APP_EXE}"
  File "/oname=${APP_ICON_NAME}" "${APP_ICON}"

  WriteUninstaller "$INSTDIR\${UNINSTALL_FILENAME}"

  ; 快捷方式（随 InstallScope 写入 All Users 或 Current User）
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE_NAME}" "" "$INSTDIR\${APP_ICON_NAME}" 0 "" "" "${APP_NAME}"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE_NAME}" "" "$INSTDIR\${APP_ICON_NAME}" 0 "" "" "${APP_NAME}"

  ; 写入对应范围（HKLM / HKCU）64 位视图的卸载登记项
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0

  WriteRegStr SHCTX "${UNINSTALL_REG_SUBKEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr SHCTX "${UNINSTALL_REG_SUBKEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr SHCTX "${UNINSTALL_REG_SUBKEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr SHCTX "${UNINSTALL_REG_SUBKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr SHCTX "${UNINSTALL_REG_SUBKEY}" "DisplayIcon" "$INSTDIR\${APP_ICON_NAME}"
  WriteRegStr SHCTX "${UNINSTALL_REG_SUBKEY}" "UninstallString" '"$INSTDIR\${UNINSTALL_FILENAME}"'
  WriteRegStr SHCTX "${UNINSTALL_REG_SUBKEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALL_FILENAME}" /S'
  WriteRegStr SHCTX "${UNINSTALL_REG_SUBKEY}" "InstallScope" "$InstallScope"
  WriteRegDWORD SHCTX "${UNINSTALL_REG_SUBKEY}" "NoModify" 1
  WriteRegDWORD SHCTX "${UNINSTALL_REG_SUBKEY}" "NoRepair" 1
  WriteRegDWORD SHCTX "${UNINSTALL_REG_SUBKEY}" "EstimatedSize" "$0"
SectionEnd

Section "Uninstall"
  Call un.EnsureAppClosed

  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}.lnk"

  Delete "$INSTDIR\${APP_EXE_NAME}"
  Delete "$INSTDIR\${APP_ICON_NAME}"
  Delete "$INSTDIR\${UNINSTALL_FILENAME}"
  RMDir "$INSTDIR"

  DeleteRegKey SHCTX "${UNINSTALL_REG_SUBKEY}"
SectionEnd
