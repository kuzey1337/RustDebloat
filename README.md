# RustDebloat

Cleans up Windows 10 and 11, changes the settings you pick and installs your apps. You see what each change does before you apply it.

![RustDebloat](docs/rustdebloat.png)

## Install

### Setup

Download [RustDebloat-Setup.exe](https://github.com/kuzey1337/RustDebloat/releases/latest/download/RustDebloat-Setup.exe) and open it.

### PowerShell

This opens RustDebloat without installing it:

```powershell
irm https://raw.githubusercontent.com/kuzey1337/RustDebloat/main/run.ps1 | iex
```

> [!NOTE]
> The setup isn't signed, so Windows may warn you the first time. Click **More info** and **Run anyway**.

## Features

- Turns off telemetry, ads, Copilot and other things you don't need
- Brings back the Windows 10 right-click menu, and customizes the taskbar, Start, Explorer and the desktop
- Removes preinstalled apps, and uninstalls programs with what they leave behind
- Installs more than 700 apps and keeps them up to date
- Suggests what fits your PC and measures what you gained
- Sets up NVIDIA, AMD and Intel for performance or picture quality with one click
- Sets up each game and pauses background apps while you play
- Shows what slows down your startup and cleans the disk
- Repairs Windows Update, the network and system files
- Compares DNS servers, tests your ping and edits the HOSTS file
- Saves your settings and apps to one file for a fresh Windows install
- Builds a Windows install ISO with your settings in it
- Keeps your own presets and never touches what you protect
- Works from the command line too
- 32 languages, and the setup asks for yours

![RustDebloat next to WinUtil, Win11Debloat and Optimizer](docs/comparison.png)

## Undo

Click an applied setting to turn it back, or undo it in History. Before bigger changes it can make a restore point.

---

[How it works and how to build it](docs/CODE.md)
