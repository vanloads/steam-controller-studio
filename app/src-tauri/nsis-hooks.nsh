; Uninstalling (not updating): remove the SDL variables a killed or crashed Studio may have left, so
; games see the real controller again. See src/features/pad_hints.rs.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --cleanup-hints'
  ${EndIf}
!macroend
