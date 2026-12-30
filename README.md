# RustDebloat

Cleanup, settings and app installer for Windows 10 and 11. Written in Rust, one exe, nothing to install.

Download `RustDebloat.exe` from [Releases](https://github.com/kuzey1337/RustDebloat/releases/latest). It isn't signed, so SmartScreen warns the first time.

- Windows settings in categories, with what each one does, what it is for and what it breaks. Click an applied one to turn it back
- Windows features such as .NET Framework 3.5, Hyper-V, WSL, Sandbox, DirectPlay and NFS
- Repairs for system files, the network, Windows Update and WinGet, each explained before it starts
- Removes built-in apps and desktop programs together with what they leave behind
- Installs more than 200 apps with progress, speed and cancel, shows which ones are already on the PC and updates them
- A page for NVIDIA driver settings: automatic (performance, best picture, driver default) or row by row
- Startup programs with their impact, disk cleanup, history that can be undone or cleared
- Updates itself from the releases of this project, only when you press the button
- English, Turkish, German, Spanish and French, dark and light themes

## Build

You need the `x86_64-pc-windows-gnu` Rust toolchain and MinGW (`gcc`, `windres`) in PATH.

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

The result is `dist\RustDebloat.exe`. With `-SelfTest` you get `RustDebloat.SelfTest.exe`, which also has the tests:

```powershell
dist\RustDebloat.SelfTest.exe --selftest engine out
```

Test names: `catalog`, `lang`, `engine`, `flow`, `program`, `installed`, `inspect`, `uninstall`, `scan`, `snapshots`, `pages`, `install`, `updates`, `layout`. Results and screenshots are written to the folder given last. Test builds never ask for administrator rights and never install anything. `addresses` is the only one that goes online: it asks WinGet for the address of every app in the catalogue and checks that it answers.

## How it works

- The window runs with normal rights and only reads. Apply starts the same exe once as administrator, it does the work and quits.
- Every value is written to `C:\ProgramData\RustDebloat\journal.json` before it changes. Undo uses this file. Only administrators can write to that folder. Clearing the history hides the entries and leaves this file alone, so settings can still be undone.
- Update watch adds a scheduled task named `RustDebloat Watch`. It looks once after an update or sign-in and tells you if a setting came back.
- The window is drawn with Direct2D, there is no UI library. Menu icons come from the Windows icon font, app icons from the apps themselves. Icons of apps that aren't installed are in `assets\icons` and belong to their owners.
- Animations follow the Windows setting until you pick one in Options. The window draws nothing while nothing moves.
- A setting that was applied before RustDebloat goes back to the value Windows comes with. The value it had is kept in the journal too, so that can be undone as well.
- At start it asks GitHub for the newest release and WinGet for newer versions of your apps. It can be turned off in Options.
- Preferences are in `HKCU\Software\RustDebloat`.
- Screen readers can't read the inside of the window.

## Safety

- Defender, the Store and WebView2 are never removed or turned off. Turning Windows Update off is a separate, risky setting that no preset selects.
- Downloads are never selected on their own and go to the Recycle Bin.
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
| `power.rs`, `nvidia.rs`, `dns.rs`, `features.rs` | Operations beyond the registry |
| `repair.rs`, `firmware.rs`, `panels.rs` | Repairs, BIOS facts, classic Windows tools |
| `journal.rs`, `executor.rs`, `admin.rs` | Journal and the part that runs as administrator |
| `installed.rs`, `leftovers.rs`, `programs.rs` | Desktop programs, their leftovers, Edge and OneDrive |
| `install.rs`, `download.rs` | App catalogue, WinGet and its error codes, downloads |
| `update.rs` | Updates of RustDebloat itself |
| `cleanup.rs`, `impact.rs` | Disk cleanup, startup impact |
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
| `dns\|1.1.1.1,1.0.0.1` | Sets the DNS servers of connected adapters |
| `feature\|<name>\|on` | Turns a Windows feature on or off |

Short forms: `%CV%` is `Software/Microsoft/Windows/CurrentVersion`, `%ADV%` is `%CV%/Explorer/Advanced`, `%POL%` is `Software/Policies/Microsoft`.

## Languages and themes

Texts in the code and the catalogue are English. `assets\lang.tsv` has five columns separated by tabs: English, Turkish, German, Spanish, French. Settings use `@id.name`, `@id.desc`, `@id.breaks` and `@id.use` as the key. Texts that depend on a number are written as `one|many`.

A new language is a new column, a line in `LANGS` and in the table reader in `lang.rs`. A new theme goes into `THEMES` in `theme.rs`. The `lang` test lists missing translations in `missing.tsv` and measures how readable each theme is.

## Libraries

[windows-rs](https://github.com/microsoft/windows-rs) and [serde_json](https://github.com/serde-rs/json), both MIT or Apache-2.0.