; Uninstalling removes the elevated helpers' tasks and their copies under Program Files
; (elevated.rs: the CPU temperature reading and force quit), the way turning each off does:
; Zephyr itself runs the removal, after Windows asks for permission. Declining leaves them
; behind; the helpers then quit on their own, since Zephyr is gone. Updates don't uninstall
; first, so they leave the helpers be.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$PROGRAMFILES64\Zephyr CPU Temperature\*.*"
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --cpu-temp-helper --remove'
  ${EndIf}
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$PROGRAMFILES64\Zephyr Force Quit\*.*"
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --force-quit-helper --remove'
  ${EndIf}
!macroend
