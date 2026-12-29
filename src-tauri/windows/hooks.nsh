; The setup's own steps, added to Tauri's installer through bundle.windows.nsis.installerHooks in tauri.conf.json.
;
; Before installing or uninstalling: refuse while the app runs, so the setup never closes a trading app (Tauri's own
; check, which follows, would offer to end it). Then stop this app's own database if a crash left it running, with
; this copy's pg_ctl and data folder only; another PostgreSQL is never touched. Before installing, also make sure that
; Microsoft's Visual C++ runtime, which PostgreSQL needs, is there and new enough: if not, download Microsoft's own
; installer and run it (Windows asks for permission). After installing: the Start menu entry that resets an admin
; password, and no shortcuts under an earlier name of the app. Removing the app also ends its start with Windows. The data folder is never deleted, also not by the uninstaller.

!include LogicLib.nsh

; The same name as DATA_FOLDER in src-tauri/src/state.rs, where a test compares the two.
!define APP_DATA_FOLDER "TradeMirroring"

; The runtime counts by its version: PostgreSQL can crash with one that is older than the compiler it was built
; with (decision 0105). The version and the address are the same as in crates/engine/src/platform/vc_runtime.rs, where the
; app says it in words; a test in src-tauri/src/state.rs compares them. Sysnative is how a 32-bit setup reaches the
; System32 that 64-bit programs use. The two files can be set from outside, to try this out.
!define APP_VC_RUNTIME_MAJOR 14
!define APP_VC_RUNTIME_MINOR 44
!define APP_VC_RUNTIME_URL "https://aka.ms/vs/17/release/vc_redist.x64.exe"
!ifndef APP_VC_RUNTIME_FILE
  !define APP_VC_RUNTIME_FILE "$WINDIR\Sysnative\msvcp140.dll"
!endif
!ifndef APP_CURL
  !define APP_CURL "$WINDIR\Sysnative\curl.exe"
!endif
; The way GetDLLVersion gives the first two numbers of a version: in one number.
!define /math APP_VC_RUNTIME_MAJOR_SHIFTED ${APP_VC_RUNTIME_MAJOR} * 65536
!define /math APP_VC_RUNTIME_NEEDED ${APP_VC_RUNTIME_MAJOR_SHIFTED} + ${APP_VC_RUNTIME_MINOR}

; Under MANUPRODUCTKEY: the name the shortcuts were made with.
!define APP_SHORTCUT_NAME_VALUE "ShortcutName"

Var AppOldName
Var AppHadDesktopShortcut

!macro APP_REFUSE_WHILE_RUNNING
  ${If} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    ${Do}
      ; A running program's file cannot be opened for writing; opening it changes nothing.
      ClearErrors
      FileOpen $R0 "$INSTDIR\${MAINBINARYNAME}.exe" a
      ${IfNot} ${Errors}
        FileClose $R0
        ${Break}
      ${EndIf}
      ; A silent setup (/S) takes Cancel.
      ${IfNot} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${PRODUCTNAME} is running. Quit it from its icon near the clock first, then press Retry." /SD IDCANCEL IDRETRY`
        Abort "${PRODUCTNAME} is running: quit it from its icon near the clock first, then run this again."
      ${EndIf}
    ${Loop}
  ${EndIf}
!macroend

!macro APP_STOP_OWN_DATABASE
  ${If} ${FileExists} "$INSTDIR\postgresql\bin\pg_ctl.exe"
  ${AndIf} ${FileExists} "$APPDATA\${APP_DATA_FOLDER}\database\postmaster.pid"
    DetailPrint "Stopping the app's own database, left running"
    nsExec::ExecToLog '"$INSTDIR\postgresql\bin\pg_ctl.exe" stop -w -t 60 -m fast -D "$APPDATA\${APP_DATA_FOLDER}\database"'
    Pop $R0
  ${EndIf}
!macroend

; $R0: the first two numbers of the runtime's version in one number, 0 when it is not there.
!macro APP_READ_VC_RUNTIME
  ClearErrors
  GetDLLVersion "${APP_VC_RUNTIME_FILE}" $R0 $R1
  ${If} ${Errors}
    StrCpy $R0 0
  ${EndIf}
!macroend

; $R2: how Microsoft's installer ended.
!macro APP_RUN_VC_RUNTIME_INSTALLER ACTION
  ClearErrors
  ExecWait '"$PLUGINSDIR\vc_redist.x64.exe" ${ACTION} /passive /norestart' $R2
  ${If} ${Errors}
    StrCpy $R2 "it did not start"
  ${EndIf}
  DetailPrint "Microsoft's Visual C++ runtime installer (${ACTION}) ended with code $R2"
!macroend

!macro APP_VC_RUNTIME
  !insertmacro APP_READ_VC_RUNTIME
  ${If} $R0 < ${APP_VC_RUNTIME_NEEDED}
    DetailPrint "Downloading Microsoft's Visual C++ runtime, which PostgreSQL needs (25 MB)"
    InitPluginsDir
    ; Windows' own curl, because NSISdl leaves out the encryption of an https address, and this file is run.
    nsExec::ExecToLog '"${APP_CURL}" --fail --silent --show-error --location --proto =https --proto-redir =https --connect-timeout 20 --max-time 600 --output "$PLUGINSDIR\vc_redist.x64.exe" "${APP_VC_RUNTIME_URL}"'
    Pop $R2
    ${If} $R2 == 0
      !insertmacro APP_RUN_VC_RUNTIME_INSTALLER "/install"
      !insertmacro APP_READ_VC_RUNTIME
      ; The installer goes by its own list, not by the file: when another program put an older file in its place, it has
      ; nothing to install, and only a repair brings the file back.
      ${If} $R2 == 0
      ${AndIf} $R0 < ${APP_VC_RUNTIME_NEEDED}
        !insertmacro APP_RUN_VC_RUNTIME_INSTALLER "/repair"
        !insertmacro APP_READ_VC_RUNTIME
      ${EndIf}
      Delete "$PLUGINSDIR\vc_redist.x64.exe"
    ${Else}
      DetailPrint "Microsoft's Visual C++ runtime could not be downloaded ($R2)"
    ${EndIf}
    ${If} $R0 < ${APP_VC_RUNTIME_NEEDED}
      ; 3010: installed, but another program holds the old file until Windows starts again.
      ${If} $R2 == 3010
        MessageBox MB_OK|MB_ICONEXCLAMATION "Restart Windows before you open ${PRODUCTNAME}: Microsoft's Visual C++ runtime, which its database needs, was updated and is used after a restart." /SD IDOK
      ${Else}
        MessageBox MB_OK|MB_ICONEXCLAMATION "The database of ${PRODUCTNAME} needs Microsoft's Visual C++ runtime ${APP_VC_RUNTIME_MAJOR}.${APP_VC_RUNTIME_MINOR} or newer, and it could not be installed ($R2).$\r$\n$\r$\nInstall it from ${APP_VC_RUNTIME_URL}, then open ${PRODUCTNAME}." /SD IDOK
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro APP_RESET_SHORTCUT NAME RESULT
  StrCpy ${RESULT} "$SMPROGRAMS\Reset ${NAME} admin password.lnk"
!macroend

; An update under a new name takes the old name's shortcuts away; the desktop one comes back with the new name.
!macro APP_REPLACE_OLD_SHORTCUTS
  ReadRegStr $AppOldName SHCTX "${MANUPRODUCTKEY}" "${APP_SHORTCUT_NAME_VALUE}"
  ${If} $AppOldName != ""
  ${AndIf} $AppOldName != "${PRODUCTNAME}"
    StrCpy $AppHadDesktopShortcut 0
    ${If} ${FileExists} "$DESKTOP\$AppOldName.lnk"
      StrCpy $AppHadDesktopShortcut 1
    ${EndIf}
    Delete "$SMPROGRAMS\$AppOldName.lnk"
    Delete "$DESKTOP\$AppOldName.lnk"
    !insertmacro APP_RESET_SHORTCUT "$AppOldName" $R0
    Delete "$R0"
    ${If} $AppHadDesktopShortcut = 1
      Call CreateOrUpdateDesktopShortcut
    ${EndIf}
  ${EndIf}
  WriteRegStr SHCTX "${MANUPRODUCTKEY}" "${APP_SHORTCUT_NAME_VALUE}" "${PRODUCTNAME}"
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro APP_REFUSE_WHILE_RUNNING
  !insertmacro APP_STOP_OWN_DATABASE
  !insertmacro APP_VC_RUNTIME
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro APP_REPLACE_OLD_SHORTCUTS
  ; For the day no admin can log in: opens the app on the page that sets a new password for an admin.
  !insertmacro APP_RESET_SHORTCUT "${PRODUCTNAME}" $R0
  CreateShortcut "$R0" "$INSTDIR\${MAINBINARYNAME}.exe" "--reset-admin-password"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro APP_REFUSE_WHILE_RUNNING
  !insertmacro APP_STOP_OWN_DATABASE
  ${If} $UpdateMode <> 1
    !insertmacro APP_RESET_SHORTCUT "${PRODUCTNAME}" $R0
    Delete "$R0"
    ; The start with Windows, which the app keeps under its neutral name. An update leaves it as it is.
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_DATA_FOLDER}"
  ${EndIf}
!macroend
