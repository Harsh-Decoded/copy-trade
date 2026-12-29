; The setup's own steps, added to Tauri's installer through bundle.windows.nsis.installerHooks in tauri.conf.json.
;
; Before installing or uninstalling: refuse while the app runs, so the setup never closes a trading app (Tauri's own
; check, which follows, would offer to end it). Then stop this app's own database if a crash left it running, with
; this copy's pg_ctl and data folder only; another PostgreSQL is never touched. Before installing, also make sure that
; Microsoft's Visual C++ runtime, which PostgreSQL needs, is there: if not, download Microsoft's own installer and run
; it (Windows asks for permission). After installing: the Start menu entry that resets an admin password, and no
; shortcuts under an earlier name of the app. Removing the app also ends its start with Windows. The data folder is never deleted, also not by the uninstaller.

!include LogicLib.nsh

; The same name as DATA_FOLDER in src-tauri/src/state.rs, where a test compares the two.
!define APP_DATA_FOLDER "TradeMirroring"
!define APP_VC_RUNTIME_URL "https://aka.ms/vs/17/release/vc_redist.x64.exe"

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

!macro APP_READ_VC_RUNTIME
  ClearErrors
  ReadRegDWORD $R0 HKLM "SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64" "Installed"
!macroend

!macro APP_VC_RUNTIME
  SetRegView 64
  !insertmacro APP_READ_VC_RUNTIME
  ${If} $R0 <> 1
    SetRegView 32
    !insertmacro APP_READ_VC_RUNTIME
  ${EndIf}
  SetRegView default
  ${If} $R0 <> 1
    DetailPrint "Downloading Microsoft's Visual C++ runtime, which PostgreSQL needs"
    NSISdl::download "${APP_VC_RUNTIME_URL}" "$TEMP\vc_redist.x64.exe"
    Pop $R1
    ${If} $R1 == "success"
      ExecWait '"$TEMP\vc_redist.x64.exe" /install /passive /norestart' $R2
      DetailPrint "Microsoft's Visual C++ runtime installer ended with code $R2"
      Delete "$TEMP\vc_redist.x64.exe"
    ${Else}
      MessageBox MB_OK|MB_ICONEXCLAMATION "Microsoft's Visual C++ runtime, which PostgreSQL needs, could not be downloaded ($R1). Install it from ${APP_VC_RUNTIME_URL}, then start ${PRODUCTNAME}." /SD IDOK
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
