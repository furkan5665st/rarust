<p align="center">
  <img src="assets/logo.png" width="190" alt="RaRust Logo" />
</p>

<h1 align="center">RaRust</h1>

<p align="center">
  <strong>Fast, native, zero-bloat archive manager built from scratch in Rust.</strong><br/>
  Open, create, encrypt, repair, and browse archives effortlessly on Windows &amp; Linux.
</p>

<p align="center">
  <a href="https://github.com/furkan5665st/rarust/releases/tag/v1.0.0"><img src="https://img.shields.io/badge/version-1.0.0-e05d44?style=for-the-badge" alt="Version 1.0.0" /></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/built%20with-Rust-dea584?style=for-the-badge&logo=rust&logoColor=white" alt="Built with Rust" /></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20Linux-4c9be8?style=for-the-badge" alt="Platforms: Windows and Linux" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-4caf50?style=for-the-badge" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/languages-48-8a63d2?style=for-the-badge" alt="48 Languages" />
</p>

---

## Why RaRust?

Hey there! 👋 **RaRust** is a small, quick archive manager we wrote from scratch in Rust. No Electron, no nag screens, no bloat — you double-click an archive and it just opens. That's the whole pitch.

It adapts cleanly to your system's dark or light theme, detects your OS language automatically across **48 languages**, and fits right into your daily file workflow on both Windows and Linux:

- **Full multi-format power**: Native **RAR5** engine alongside **ZIP**, **7Z**, **TAR**, **TAR.GZ**, **TAR.BZ2**, **TAR.XZ**, **TAR.ZST** creation/editing, plus read & extract support for **RAR4**, **GZ**, **BZ2**, **XZ**, **LZMA**, **ZST**, **CAB**, **LZH**, **ARJ**, **ISO**, **UUE**, and split `.001+` volumes.
- **Right-click integration everywhere**: Clean Explorer context menus on Windows and native actions for **Dolphin**, **Nemo**, **Nautilus**, **Thunar**, and **Caja** on Linux (`Open with RaRust`, `Extract Here`, `Extract to folder`, `Add to archive...`, `Add to .rar`, `Add to .zip`).
- **Real OS Copy / Cut / Paste**: Hit `Ctrl+C` or `Ctrl+X` inside an open archive and paste (`Ctrl+V`) straight into a desktop folder — or paste disk files right into an archive.
- **Mouse drag marquee selection**: Click and drag across the file list to select multiple files smoothly (hold `Ctrl` to add to your selection).
- **Drag files straight out**: Select files inside an archive, grab them with the mouse, and drop them on your Desktop or into any Explorer window. No extract step needed.
- **Double-click opens things the normal way**: Double-click a `.png`, `.txt` or any other file inside an archive and it opens in whatever program you usually use for it. Double-click an `.exe` and it runs.
- **Real file icons**: `.exe`, `.ini`, `.txt`, `.dll`, images and friends each get their own proper system icon instead of one generic page.
- **Power tools built in**: AES-256 encryption with optional filename/header hiding, Reed-Solomon recovery records (`-rr`) & `.rev` recovery volumes, archive repair, format conversion, self-extracting executables (**SFX** for Windows & Linux), archive locking, built-in file viewer, and a multithreaded compression benchmark.

---

## Installation

Grab the package for your system from the [**GitHub Releases**](https://github.com/furkan5665st/rarust/releases/latest) page.

### Windows — Installer (`RaRust-Setup-x64.exe`)

1. Download **`RaRust-Setup-x64.exe`** and run it.
2. Choose your install scope:
   - **Per-User** (`%LocalAppData%\Programs\RaRust`) — zero admin rights required!
   - **All Users** (`Program Files\RaRust`) — only shows a friendly elevation prompt when needed.
3. Pick the archive formats to associate, enable Explorer right-click menus (`Open`, `Extract`, `Add to archive...`, `Add to .rar`, `Add to .zip`), and optionally add Desktop / Start Menu shortcuts.
4. Click **Set as Default App** right from the finish screen if you want Windows to open archives with RaRust in one click.

*(Includes a clean graphical and silent `Uninstall.exe` that removes files, shortcuts, and registry entries neatly.)*

### Windows — Portable (`RaRust-windows-x64-portable.zip`)

1. Download **`RaRust-windows-x64-portable.zip`** and extract it anywhere (USB drive, `Tools\`, etc.).
2. Launch **`RaRust.exe`** — the bundled `rarust.ini` automatically keeps all settings portable inside the folder.
3. Want right-click Explorer menus or Windows Default Apps integration later? Open **Settings → Integration** (`Ctrl+S`) inside RaRust — it gives you the exact same per-user or all-users shell integration and Default Apps controls!

### Linux — Debian / Ubuntu (`.deb`)

```bash
sudo apt install ./RaRust-linux-x86_64.deb
```

This installs `RaRust` (and `rarust` alias), `rarust-cli`, `rarust-sfx`, the `.desktop` app launcher, icons, and system-wide **Dolphin** & **Nemo** right-click menus.

Want per-user **Nautilus**, **Caja**, or **Thunar** context menus too? Run once as your regular user:

```bash
RaRust --apply-shell-integration --scope user
```

### Linux — Universal Package (`.tar.gz`)

```bash
tar -xzf RaRust-linux-x86_64.tar.gz
cd RaRust-linux-x86_64
./install.sh --user --set-default
```

A few handy options for `./install.sh`:

| Flag | What it does |
| :--- | :--- |
| `--user` | Installs to `~/.local/bin` and `~/.local/share` without `sudo` (default) |
| `--system` | Installs system-wide to `/usr/local/bin` (run with `sudo`) |
| `--portable` | Keeps binaries & `rarust.ini` right in the extracted folder while registering desktop & file-manager menus |
| `--set-default` | Registers RaRust as your default MIME handler for archive formats |
| `--no-menus` | Skips file-manager context menu installation |

- **Automatic desktop integration**: Writes `rarust.desktop`, installs crisp `64x64` / `128x128` / `256x256` hicolor icons, updates MIME defaults, and configures context menus for **Dolphin** (KIO), **Nemo**, **Nautilus**, **Thunar**, and **Caja**.
- **Clean removal anytime**: Run `./uninstall.sh` (or `sudo ./uninstall.sh --system`) to remove binaries, `.desktop` files, icons, and context menus cleanly.
- **Standalone CLI**: Just need the command-line tool for servers or scripts? Grab **`rarust-cli-linux-x86_64`** directly from Releases.

---

## Highlights & Supported Formats

| Feature | Details |
| :--- | :--- |
| **Create & Modify** | `RAR5`, `ZIP`, `7Z`, `TAR`, `TAR.GZ`, `TAR.BZ2`, `TAR.XZ`, `TAR.ZST`, plus `SFX` (Windows PE & Linux ELF) |
| **Read, Browse & Extract** | `RAR5`, `RAR4`, `ZIP`, `7Z`, `TAR*`, `GZ`, `BZ2`, `XZ`, `LZMA`, `LZ`, `ZST`, `Z`, `CAB`, `LZH`, `ARJ`, `ISO`, `UUE`, `.001+` |
| **Data Protection** | AES-256 encryption, encrypted file headers, Reed-Solomon recovery records (`-rr`), `.rev` recovery volumes, archive repair & locking |
| **Explorer & File Managers** | Windows Explorer cascaded menus + Linux Dolphin, Nemo, Nautilus, Thunar, Caja actions |
| **Workspace UX** | Native OS clipboard (`Ctrl+C`/`Ctrl+X`/`Ctrl+V`), drag-box marquee select, folder tree (`Ctrl+T`), flat view (`Ctrl+H`), favorites (`Ctrl+F`), Dark/Light auto theme |
| **Tools** | Multithreaded compression benchmark, archive format converter, inside-archive text/hex search (`F3`), HTML/UTF-8/UTF-16LE reports, built-in viewer |
| **Localization** | **48 languages** with automatic OS locale detection (including English, Turkish, German, French, Spanish, Japanese, Chinese, Korean, Arabic, Russian, and more) |

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+O` | Open archive |
| `Ctrl+A` | Select all items |
| `Mouse Drag` | Marquee box-select (`Ctrl+Drag` adds to selection) |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / Cut / Paste files (works between open archives and OS folders!) |
| `Alt+A` | Add files to archive |
| `Alt+E` | Extract to chosen folder |
| `Alt+W` | Extract directly via wizard / quick options |
| `Alt+T` | Test archive integrity |
| `Alt+V` | View selected file |
| `Alt+X` | Convert archive to Self-Extracting (`SFX`) |
| `Alt+Q` | Convert archive format |
| `Alt+R` | Repair damaged archive |
| `Alt+M` | Edit archive comment |
| `Alt+I` | Show archive info & properties |
| `Alt+B` | Open compression benchmark |
| `F2` / `Del` | Rename / Delete selected item |
| `F3` | Find files or text/hex inside archives |
| `+` / `-` | Select / deselect files by wildcard pattern |
| `Ctrl+T` / `Ctrl+H` | Toggle folder tree / toggle flat view |
| `Ctrl+S` / `Ctrl+P` | Open Settings / set default password |
| `Ctrl+F` / `Ctrl+L` | Add to Favorites / view operation log |
| `Enter` / `Double-click` | Open the item with its default program (folders and archives open inside RaRust) |
| `Backspace` | Go up one folder |
| `Drag selected files` | Drop them onto Desktop or Explorer to extract |

---

## Quick CLI Examples (`rarust-cli`)

`rarust-cli` gives you fast, scriptable archive operations with zero interactive prompts when you pass `-y`:

```bash
# Create a RAR5 archive with normal compression and a 5% recovery record
rarust-cli a backup.rar docs/ photos/ -m3 -rr5

# Create an encrypted solid RAR5 archive (prompts for password, hides file names too)
rarust-cli a vault.rar secrets/ -hp -s

# Build a self-extracting ZIP archive
rarust-cli a installer.zip dist_files/ -sfx

# Extract an archive with full directory structure into ./output
rarust-cli x backup.rar -op./output

# Test archive integrity
rarust-cli t backup.rar

# List archive contents (use lt or vt for technical details)
rarust-cli l backup.rar

# Convert an existing archive to 7Z or TAR.ZST
rarust-cli convert -fmt=7z backup.rar

# Run the built-in multithreaded compression benchmark
rarust-cli bench -secs=5 -threads=4
```

Run `rarust-cli --help` anytime to see every command and switch.

---

## Building from Source

Make sure you have [Rust](https://www.rust-lang.org/tools/install) (stable toolchain) installed.

### Linux (Ubuntu / Debian)

Install the GUI, font, and packaging system dependencies first:

```bash
sudo apt-get update
sudo apt-get install -y \
  pkg-config libx11-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libwayland-dev \
  libgl1-mesa-dev libegl1-mesa-dev dpkg
```

Then build and test the workspace:

```bash
cargo build -p rarust-sfx --locked
cargo test --workspace --locked
cargo build --release --locked -p rarust-cli -p rarust-sfx -p rarust-gui
```

To generate the Linux `.tar.gz`, `.deb`, and standalone CLI artifact:

```bash
python3 packaging/linux/package_linux.py --bin-dir target/release --dist-dir dist --version 1.0.0 --arch amd64
```

### Windows (x64 GNU Toolchain)

RaRust targets `stable-x86_64-pc-windows-gnu` (via `rust-toolchain.toml`) with MinGW-w64 (`gcc.exe` + `windres.exe` on `PATH`):

```powershell
cargo build -p rarust-sfx --locked
cargo test --workspace --locked -j 2
.\packaging\windows\build_release.ps1
```

This builds `RaRust.exe`, `rarust-cli.exe`, `rarust-sfx.exe`, and `RaRust-Setup.exe`, then bundles `dist\RaRust-windows-x64-portable.zip` and `dist\RaRust-Setup-x64.exe`.

---

## License

RaRust is open-source software licensed under the **[MIT License](LICENSE)**.

In short: you're free to use, modify, share, and include RaRust in personal or commercial projects — just keep the copyright and license notice intact.

---

<p align="center">
  Made with ❤️ and Rust · <a href="https://github.com/furkan5665st/rarust/releases">Download RaRust v1.0.0</a>
</p>
