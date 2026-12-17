; Extra steps for the OASIS installer (Tauri NSIS hooks). It installs for all users, under Program
; Files (owner 2026-12-16: administrator mode works only from a folder only administrators can
; write to). The Windows startup entry stays per user, under HKCU, the same one the app's "Start
; with Windows" switch writes (value ProjectOASIS, the program in quotes and --tray, so it starts
; quietly in the tray).
;
; The C# OASIS uses the same value name. An entry that is not this copy's is never replaced without
; asking, and a silent install leaves it alone.

; Up to 0.2.7 OASIS installed for the current user only (AppData\Local\OASIS). That copy is removed
; first, silently: its settings, models and history are in the ProjectOASIS folders and stay. A
; sign-in start that ran it now runs this copy, with no question.
!macro NSIS_HOOK_PREINSTALL
  ReadRegStr $R1 HKCU "${UNINSTKEY}" "UninstallString"
  StrCmp $R1 "" oasis_no_old_copy
  ReadRegStr $R2 HKCU "${UNINSTKEY}" "InstallLocation"
  StrCpy $R3 $R2 1
  StrCmp $R3 '"' 0 +2
    StrCpy $R2 $R2 -1 1 ; InstallLocation is written in quotes
  StrCmp $R2 "" oasis_no_old_copy
  StrCmp $R2 $INSTDIR oasis_no_old_copy
  ReadRegStr $R4 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "ProjectOASIS"
  ExecWait '$R1 /S _?=$R2'
  Delete "$R2\uninstall.exe" ; with _?= the uninstaller leaves itself
  RMDir "$R2"
  StrCmp $R4 '"$R2\${MAINBINARYNAME}.exe" --tray' 0 oasis_no_old_copy
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "ProjectOASIS" '"$INSTDIR\${MAINBINARYNAME}.exe" --tray'
  oasis_no_old_copy:
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; The extension popup's fonts were dropped after 0.2.7: an update over an older copy removes them.
  RMDir /r "$INSTDIR\extensions\oasis-youtube\fonts"
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "ProjectOASIS"
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --tray' oasis_skip_autostart
  StrCmp $0 "" oasis_new_autostart oasis_other_autostart
  oasis_new_autostart:
    ; a silent install (/S) answers Yes: OASIS is for a pad that should always be ready
    MessageBox MB_YESNO|MB_ICONQUESTION "Start OASIS automatically when you sign in to Windows?$\r$\n$\r$\nIt starts quietly in the tray, so your pad buttons and voice are ready as soon as you sit down. You can change this later in OASIS, under Settings." /SD IDYES IDNO oasis_skip_autostart
    Goto oasis_set_autostart
  oasis_other_autostart:
    MessageBox MB_YESNO|MB_ICONQUESTION "Windows is already set to start another copy of OASIS when you sign in.$\r$\n$\r$\nStart this one instead?" /SD IDNO IDNO oasis_skip_autostart
  oasis_set_autostart:
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "ProjectOASIS" '"$INSTDIR\${MAINBINARYNAME}.exe" --tray'
  oasis_skip_autostart:
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "ProjectOASIS"
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --tray' 0 oasis_keep_autostart
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "ProjectOASIS"
  oasis_keep_autostart:
!macroend
