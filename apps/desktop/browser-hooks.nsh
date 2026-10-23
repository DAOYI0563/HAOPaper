!macro NSIS_HOOK_POSTINSTALL
  nsExec::ExecToLog '"$INSTDIR\binaries\haopaper-browser-host.exe" --register "$INSTDIR\haopaper.exe"'
  Pop $0
  ${If} $0 != 0
    DetailPrint "浏览器连接组件可在应用设置中重新注册。"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog '"$INSTDIR\binaries\haopaper-browser-host.exe" --unregister'
  Pop $0
!macroend
