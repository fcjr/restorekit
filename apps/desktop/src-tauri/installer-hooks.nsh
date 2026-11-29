; Tauri stages the DLL next to the executable for gnullvm, but its NSIS
; bundler only adds it to the installer for triples ending in -gnu.
!macro NSIS_HOOK_PREINSTALL
  !searchreplace WEBVIEW2_LOADER "${MAINBINARYSRCPATH}" "${MAINBINARYNAME}.exe" "WebView2Loader.dll"
  File "${WEBVIEW2_LOADER}"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Delete "$INSTDIR\WebView2Loader.dll"
!macroend
