# How it works

## Build

You need the `x86_64-pc-windows-gnu` Rust toolchain and MinGW (`gcc`, `windres`) in PATH.

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

The results are `dist\RustDebloat.exe` and `dist\RustDebloat-Setup.exe`. They are the same file: with `setup` in its name it opens the setup. A release needs both, the app updates itself from `RustDebloat.exe`. With `-SelfTest` you get `RustDebloat.SelfTest.exe`, which also has the tests:

```powershell
dist\RustDebloat.SelfTest.exe --selftest engine out
```

Test names: `catalog`, `lang`, `engine`, `flow`, `program`, `installed`, `inspect`, `uninstall`, `scan`, `snapshots`, `pages`, `install`, `updates`, `setup`, `layout`, `own`, `tools`, `kits`, `extras`, `iso`, `cli`. Results and screenshots are written to the folder given last. Test builds never ask for administrator rights and never install anything. `addresses` is the only one that goes online: it asks WinGet for the address of every app in the catalogue and checks that it answers.

GitHub builds every change on `main` with `.github\workflows\build.yml`, then installs and removes the result on a clean Windows. `winget.ps1` writes the WinGet manifest of the setup in `dist`.

## Command line

```powershell
RustDebloat.exe --apply light --restore-point
RustDebloat.exe --apply C:\setup.rustdebloat --quiet --log C:\log.txt
```

`--apply` takes a `.rustdebloat` file, the name of one of your own presets, or `suggested`, `light`, `balanced`, `gaming`, `strong`. `--list` prints every id a file can hold, `--export <file>` saves this PC, `--help` shows the rest. The exit code is 0 when all went well, 1 when something failed, 2 for a wrong command and 3 when permission wasn't given. A script has to wait for it with `Start-Process -Wait` or `start /wait`.

Leftovers of removed programs are only searched in the window, where you see them before they go.

`RustDebloat-Setup.exe --quiet` installs without a window for the account that runs it, `RustDebloat.exe --uninstall --quiet` removes it. Under another file name the setup needs `--setup --quiet`. A desktop shortcut is only kept, not added.

## Parts

- The window runs with normal rights and only reads. Apply starts the same exe once as administrator, it does the work and quits.
- Every value is written to `C:\ProgramData\RustDebloat\journal.json` before it changes. Undo uses this file. Only administrators can write to that folder. Clearing the history hides the entries and leaves this file alone, so settings can still be undone.
- Update watch adds a scheduled task named `RustDebloat Watch`. It looks once after an update or sign-in and tells you if a setting came back.
- The window is drawn with Direct2D, there is no UI library. Menu icons come from the Windows icon font, app icons from the apps themselves. Icons of apps that aren't installed are in `assets\icons` and belong to their owners.
- Animations follow the Windows setting until you pick one in Options. The window draws nothing while nothing moves.
- A setting that was applied before RustDebloat goes back to the value Windows comes with. The value it had is kept in the journal too, so that can be undone as well.
- At start it asks GitHub for the newest release and WinGet for newer versions of your apps. It can be turned off in Options. If GitHub's request limit is reached, the version is read from the release page instead, but the download waits until the checksum can be read.
- Customize groups the settings that change how Windows looks and behaves. Its Windows 10 look button only selects, like a preset.
- The setup copies the exe to `%LOCALAPPDATA%\Programs\RustDebloat`, adds shortcuts and an entry in the list of installed apps. Uninstalling removes all of it and keeps the history.
- `run.ps1` is the PowerShell command. It downloads the exe to `%LOCALAPPDATA%\RustDebloat`, compares its checksum and opens it. If GitHub doesn't answer, it opens the copy that is already there.
- Preferences are in `HKCU\Software\RustDebloat`.
- A `.rustdebloat` file is JSON with the ids of what to apply (`selection`) and what to turn off (`off`). Saving this PC writes the applied settings, changed Windows features, removed apps and the installed apps that are in the catalogue. Opening one only selects, nothing is applied before the review. Your own presets are the same files in `%LOCALAPPDATA%\RustDebloat\presets`.
- Suggested for this PC is the balanced preset plus and minus what the PC says: a battery, the graphics card, installed games, Xbox games, a printer, WSL. The reasons are shown next to it.
- Before and after compares the startup time and the free disk space with the first measurement, which is taken before the first change. RAM is left out, it follows the apps that happen to be open.
- AMD and Intel settings are read and written through the libraries that come with their drivers. A separate process does it, so a crash there doesn't take the window with it.
- A game's own NVIDIA settings go into its driver profile. Pausing apps and the power plan only last while the game runs. What was paused is written down first, so the next start puts it back if something goes wrong. Launchers, drivers, anti-cheat and Windows itself are never paused.
- The ISO tool reads your Windows ISO and writes a new one with an answer file, the app and your settings in it. The original isn't changed. At the first sign-in Windows runs the command line above and then locks `C:\RustDebloat` for everyone but administrators.
- Portable programs are looked for in Desktop, Downloads, Documents and at the top of each drive. Removing one moves it to the Recycle Bin.
- Apps can be removed for everyone or only for you. For everyone also takes them out of the image new accounts are made from.
- Files on a drive are only read after the drive answered. One that dropped off is left out, the window doesn't wait for it.
- Screen readers can't read the inside of the window.

## Safety

- Defender, the Store and WebView2 are never removed or turned off. Turning Windows Update off is a separate, risky setting that no preset selects.
- Downloads are never selected on their own and go to the Recycle Bin.
- What is on the protection list can't be selected, by hand or by a preset, and the administrator part checks the protected folders again before it deletes anything. A program's own uninstaller doesn't know the list.
- Leftover folders go to the Recycle Bin, registry keys are exported first.
- Edge isn't removed if it is the only browser. OneDrive isn't removed while Desktop or Documents are inside it.
- WinGet gives the address and the SHA-256 of an installer, RustDebloat downloads and checks it, WinGet checks it again and installs it. The two apps that are only on GitHub are compared with the SHA-256 digest GitHub gives, and SmartScreen stays on.
- An update of RustDebloat has to come from this project's releases and match the SHA-256 digest GitHub gives. The old exe is deleted at the next start.
- The exe only loads DLLs from System32, so a file next to it in Downloads can't slip in.
- BIOS settings are only shown. There is no documented way to change them that works on every board.

## Code

| File | What it does |
|---|---|
| `scan.rs` | Finds what is on the PC and which settings are applied |
| `engine.rs`, `reg.rs` | Reads, writes and undoes catalogue operations |
| `power.rs`, `nvidia.rs`, `display.rs`, `dns.rs`, `net.rs`, `hosts.rs`, `features.rs` | Operations beyond the registry |
| `insight.rs`, `measure.rs`, `gains.rs` | What fits this PC, before and after |
| `games.rs`, `gaming.rs` | Finding and starting games, settings of one game |
| `tools.rs`, `iso.rs`, `menu.rs`, `roster.rs` | The Tools page, install ISO, right-click menu, program list |
| `portable.rs` | Programs that run without being installed |
| `cli.rs` | The command line |
| `repair.rs`, `firmware.rs`, `panels.rs` | Repairs, BIOS facts, classic Windows tools |
| `journal.rs`, `executor.rs`, `admin.rs` | Journal and the part that runs as administrator |
| `installed.rs`, `leftovers.rs`, `programs.rs` | Desktop programs, their leftovers, Edge and OneDrive |
| `install.rs`, `download.rs` | App catalogue, WinGet and its error codes, downloads |
| `update.rs`, `setup.rs` | Updates, setup and uninstall of RustDebloat itself |
| `cleanup.rs`, `impact.rs` | Disk cleanup, startup impact |
| `profile.rs`, `guard.rs`, `own.rs` | Setup files and own presets, protected folders, what the window does with them |
| `ui.rs`, `screens.rs`, `choices.rs`, `deed.rs` | State of the window, how pages are drawn, names of the buttons |
| `frame.rs`, `render.rs`, `icon.rs` | Buttons, scrolling, text, icons |
| `window.rs` | The Windows window, mouse and keyboard |
| `lang.rs`, `theme.rs`, `prefs.rs` | Translations, colours, preferences |
| `legacy.rs` | Reads the journal and preferences of versions before 0.4 |

## Catalogue

`catalog.json` is built into the exe. Change it and build again.

| List | Fields |
|---|---|
| `categories` | `id`, `name`, `icon` (code in Segoe Fluent Icons), `desc`, `page` (`features` for that page, its own `id` for a page of its own) |
| `settings` | `id`, `category`, `name`, `desc`, `use`, `breaks`, `gain`, `risk`, `presets`, `min`, `max`, `requires`, `group`, `option` (its name on the NVIDIA page), `restart`, `ops`, `default` |
| `features` | `feature` (DISM name) or `on` and `off` operations, `category`, `name`, `desc`, `breaks` |
| `apps` | Built-in apps to remove: `package`, `name`, `desc`, `risk`, `presets` |
| `store` | Apps to install: `id` (WinGet), `tag`, `name`, `desc`, `names`, `codes`, `families` |

`risk` is 0 safe, 1 careful, 2 risky. `presets` holds `l` light, `b` balanced, `g` gaming, `x` strict, `n` NVIDIA performance, `q` NVIDIA best picture. `gain` is an area and a level from 0 to 3, such as `ram2`. Only one setting of a `group` can be selected. `restart` is `explorer`, `session` or `pc`. `min` and `max` are Windows build numbers.

`default` is what an applied setting goes back to, one entry per operation: `d|1`, `s|400`, `b|<hex>` or `null` to delete the value. Without it registry values are deleted and tasks are turned on. `"none"` means it can't be turned back from the page.

| Operation | Meaning |
|---|---|
| `HKCU/path\|name\|d\|1` | Writes a value. `d` DWORD, `s` text, `x` expandable text, `b` binary in hex |
| `HKLM/path\|name\|-` | Deletes a value |
| `service\|Name\|4` | Service start: 2 automatic, 3 manual, 4 off |
| `task\|/Folder/Task` | Turns a scheduled task off |
| `power\|plan\|<guid>` | Selects a power plan |
| `power\|value\|<group>/<setting>\|<n>` | Changes a value of the active plan |
| `nvidia\|<id>\|<value>` | Changes a setting in the NVIDIA base profile, `-` is the driver default |
| `display\|<amd or intel>\|<name>\|<value>` | Changes a setting of the AMD or Intel driver, `-` is the driver default |
| `dns\|1.1.1.1,1.0.0.1` | Sets the DNS servers of connected adapters |
| `feature\|<name>\|on` | Turns a Windows feature on or off |

Short forms: `%CV%` is `Software/Microsoft/Windows/CurrentVersion`, `%ADV%` is `%CV%/Explorer/Advanced`, `%POL%` is `Software/Policies/Microsoft`.

## Languages and themes

Texts in the code and the catalogue are English. Every other language has one file, `assets\lang\<code>.tsv`, with the English text or key, a tab and the translation. Settings use `@id.name`, `@id.desc`, `@id.breaks` and `@id.use` as the key. Texts that depend on a number are written as `one|many`. A text that is missing shows in English.

The build packs the files and the app only unpacks the language you use. The setup asks for the language and suggests the one Windows is in.

A new language is a new file and a line in `LANGS` in `lang.rs`. A new theme goes into `THEMES` in `theme.rs`. The `lang` test lists missing translations in `missing.tsv` and measures how readable each theme is.

## Libraries

[windows-rs](https://github.com/microsoft/windows-rs) and [serde_json](https://github.com/serde-rs/json), both MIT or Apache-2.0.