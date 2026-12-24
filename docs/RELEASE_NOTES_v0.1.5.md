# RuSteam v0.1.5

### Added
- **RuSteam: game tools** in a library game's right-click menu
- **Browse** button for the save backup folder
- Adwaita theme: the full interface of [Adwaita for Steam](https://github.com/tkashkin/Adwaita-for-Steam) (MIT), dark, CSS only
- Glass Dusk and Steam Enhanced presets (colours and rounded controls); `THIRD_PARTY_NOTICES.md`

### Changed
- The year-numbered themes are now called Old VGUI, Classic and Classic Blue
- Freezing updates is refused when the store page cannot be checked for anti-cheat

### Fixed
- Games that name an anti-cheat only on their store page (e.g. Brawlhalla) are now locked
- The feedback, wiki and release links opened the Documents folder instead of the browser
- Refusing to freeze an anti-cheat game is now explained in the panel's language; "TBH" in the language list is "TBA"
- A typed idle time for the download manager was lost if the window was closed right away

### Security
- Theme CSS that loads remote content or can run script is refused
- Save paths from PCGamingWiki can no longer point to a network share or a whole user profile
- "Remove series" and uninstall delete only the collections RuSteam created. Collections made by 0.1.4 and older are not tracked: delete them by hand if you no longer want them
