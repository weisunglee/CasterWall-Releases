!define MUI_LICENSEPAGE_BUTTON "$(privacyAgree)"
!define MUI_LICENSEPAGE_TEXT_TOP "$(privacyTitle)"
!define MUI_LICENSEPAGE_TEXT_BOTTOM "$(privacyPrompt)"

!define CASTERWALL_UNINSTALL_SCRIPT "${__FILEDIR__}/UninstallData.ps1"

Var RemoveCasterwallData

!macro NSIS_HOOK_PREUNINSTALL
  StrCpy $RemoveCasterwallData $DeleteAppDataCheckboxState
  ${If} ${Silent}
  ${OrIf} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    StrCpy $RemoveCasterwallData -1
  ${EndIf}
  StrCpy $DeleteAppDataCheckboxState 0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $RemoveCasterwallData != -1
    InitPluginsDir
    File "/oname=$PLUGINSDIR\UninstallData.ps1" "${CASTERWALL_UNINSTALL_SCRIPT}"
    Push $0
    nsExec::Exec '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\UninstallData.ps1" -LocalData "$LOCALAPPDATA" -RemoveData "$RemoveCasterwallData" -BackupPattern "CasterWall-BeforeRestore-*.zip" -Notice "$(movedDataKept)"'
    Pop $0
    Pop $0
  ${EndIf}
  ${If} $RemoveCasterwallData = 1
    DeleteRegKey HKCU "Software\HannyaStudio\CasterWall\Update"
    DeleteRegValue HKCU "Software\HannyaStudio\CasterWall" "Language"
    DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty SHCTX "${MANUKEY}"
    SetShellVarContext current
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\wall.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\walls.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\layout-locks.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\patrol-audio.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\wall-swap.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\open-walls.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\wall-chat-windows.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\chat-preferences.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\recent-emotes.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\chat-windows.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\player.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\channel-groups.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\guest-recent.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\plugin-settings.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\plugin-data.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\settings-window.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\wall-pane-widths.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\settings-location.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\locale.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\window-diagnostics.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\privacy-notice.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\casterwall-chat-policy.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\eventsub-sessions.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\account.lock"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\dismissed-update.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\plugin-catalog-sequence.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\plugin-catalog-v2-sequence.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\logout-pending"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\plugins.json"
    Delete "$LOCALAPPDATA\HannyaStudio\Casterwall\plugins-adopted.json"
    RMDir /r "$LOCALAPPDATA\HannyaStudio\Casterwall\plugins"
    RMDir /r "$LOCALAPPDATA\HannyaStudio\Casterwall\whispers"
    RMDir /r "$LOCALAPPDATA\HannyaStudio\Casterwall\WebView2"
    RMDir /r "$LOCALAPPDATA\HannyaStudio\Casterwall\fonts"
    RMDir /r "$LOCALAPPDATA\HannyaStudio\Casterwall\logs"
    RMDir /r "$LOCALAPPDATA\HannyaStudio\Casterwall\chat-history"
    RMDir /r "$LOCALAPPDATA\HannyaStudio\Casterwall\larger-slots"
    RMDir "$LOCALAPPDATA\HannyaStudio\Casterwall"
    RMDir "$LOCALAPPDATA\HannyaStudio"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $UpdateMode = 1
    WriteRegStr HKCU "Software\HannyaStudio\CasterWall\Update" "Installer" "$EXEPATH"
    WriteRegStr HKCU "Software\HannyaStudio\CasterWall\Update" "Application" "$INSTDIR\casterwall.exe"
  ${Else}
    WriteRegStr HKCU "Software\HannyaStudio\CasterWall" "Language" "$LANGUAGE"
  ${EndIf}
!macroend
