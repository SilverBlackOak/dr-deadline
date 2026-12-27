; The app keeps its browser data beside itself. Take that away too, and then the empty folder.
!macro NSIS_HOOK_POSTUNINSTALL
  RMDir /r "$INSTDIR\webview-data"
  RMDir "$INSTDIR\plugin\hooks"
  RMDir "$INSTDIR\plugin\.claude-plugin"
  RMDir "$INSTDIR\plugin"
  RMDir "$INSTDIR"
  DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
  DeleteRegKey /ifempty SHCTX "${MANUKEY}"
!macroend