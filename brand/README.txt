THE NAME AND THE MARK OF THE APP
Updated: 2026-12-28

This folder is the only place that holds the name of the app and its mark (decision 0009).

TO GIVE THE APP A NEW NAME
1. brand.json: change "product".
2. Only for a new mark: change mark.svg, then run "just icons" (makes src-tauri/icons again).
3. "just check", then a new version with a new setup.

The window, every page, the tray, the messages, the setup, the Start menu entries and the Windows app list then show the
new name. The setup of the new name updates an installed copy of the old name in place: users, records, settings and the
database stay, and the old Start menu and desktop shortcuts go away.

WHAT NEVER CHANGES WITH THE NAME
Program id local.trading.mirroring, program file trade-mirroring.exe, program folder and data folder TradeMirroring,
registry key TradeMirroring, key store entry "trade-mirroring database", database mirroring. They say what the app does,
not what it is called. Changing one of them would lose the data of installed copies.

THE CHECK
"cargo test -p devtool" fails when the name stands in any other file of the code, or when brand.json cannot be used.
Documents (*.txt, *.md, docs/) may name the app.
