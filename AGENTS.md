# Agent instructions

## Phone notifications (ntfy)

The user follows progress on their phone through ntfy.sh, topic `RuSteamDevRaport-nX7D3j9R`.

Send a notification with PowerShell in these cases:

- **Task finished** (after a task or the whole project is done): a one-line summary of what was done.
- **Blocked or needs input** (a question, a permission, or an error you cannot fix): say what is needed.

```powershell
Invoke-RestMethod -Method Post -Uri "https://ntfy.sh/RuSteamDevRaport-nX7D3j9R" -Body "RuSteam: <short message>" -Headers @{ Title = "RuSteam"; Tags = "white_check_mark" } | Out-Null
```

Use `Tags = "warning"` for blocked/error messages. Keep the message short and never include secrets, API keys, or file contents.
