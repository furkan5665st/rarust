#!/bin/sh
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

MODE="auto"
SET_DEFAULT=0
PORTABLE=0
INSTALL_MENUS=1

for arg in "$@"; do
    case "$arg" in
        --system) MODE="system" ;;
        --user) MODE="user" ;;
        --portable) PORTABLE=1 ;;
        --set-default) SET_DEFAULT=1 ;;
        --no-menus) INSTALL_MENUS=0 ;;
        -h|--help)
            cat <<'EOF'
RaRust Linux Installer
Usage: ./install.sh [OPTIONS]
  --user         Install for current user (~/.local/bin, no sudo required)
  --system       Install system-wide (/usr/local/bin, requires root/sudo)
  --portable     Keep binaries in current folder, create rarust.ini portable marker,
                 and register desktop/file-manager integration pointing here
  --set-default  Register RaRust as default MIME handler for archive formats
  --no-menus     Skip file-manager context menu installation
EOF
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 1
            ;;
    esac
done

if [ "$MODE" = "auto" ]; then
    if [ "$(id -u)" -eq 0 ] && [ "$PORTABLE" -eq 0 ]; then
        MODE="system"
    else
        MODE="user"
    fi
fi

if [ "$MODE" = "system" ] && [ "$(id -u)" -ne 0 ]; then
    echo "System-wide installation requires root privileges. Re-run with sudo or use --user." >&2
    exit 1
fi

ARCHIVE_MIMES="application/vnd.rar;application/x-rar;application/x-rar-compressed;application/zip;application/x-zip-compressed;application/x-7z-compressed;application/x-tar;application/gzip;application/x-compressed-tar;application/x-bzip2;application/x-bzip-compressed-tar;application/x-bzip2-compressed-tar;application/x-xz;application/x-xz-compressed-tar;application/zstd;application/x-zstd-compressed-tar;application/vnd.ms-cab-compressed;application/x-lha;application/x-arj;application/x-iso9660-image;application/vnd.efi.iso;application/x-lzip;application/x-lzip-compressed-tar;text/x-uuencode;application/x-compress;"

if [ "$PORTABLE" -eq 1 ]; then
    RARUST_BIN="$SCRIPT_DIR/RaRust"
    DATA_ROOT="${XDG_DATA_HOME:-$HOME/.local/share}"
    CONFIG_ROOT="${XDG_CONFIG_HOME:-$HOME/.config}"
    if [ ! -f "$SCRIPT_DIR/rarust.ini" ] && [ ! -f "$SCRIPT_DIR/RaRust.ini" ]; then
        printf '{}\n' > "$SCRIPT_DIR/rarust.ini"
    fi
    echo "Configured portable RaRust in $SCRIPT_DIR"
elif [ "$MODE" = "system" ]; then
    BIN_DIR="/usr/local/bin"
    LIB_DIR="/usr/local/lib/rarust"
    DATA_ROOT="/usr/share"
    CONFIG_ROOT=""
    mkdir -p "$BIN_DIR" "$LIB_DIR"
    install -m 0755 "$SCRIPT_DIR/RaRust" "$BIN_DIR/RaRust"
    ln -sf "$BIN_DIR/RaRust" "$BIN_DIR/rarust"
    install -m 0755 "$SCRIPT_DIR/rarust-cli" "$BIN_DIR/rarust-cli"
    [ -f "$SCRIPT_DIR/rarust-sfx" ] && install -m 0755 "$SCRIPT_DIR/rarust-sfx" "$LIB_DIR/rarust-sfx"
    [ -f "$SCRIPT_DIR/RarFiles.lst" ] && install -m 0644 "$SCRIPT_DIR/RarFiles.lst" "$LIB_DIR/RarFiles.lst"
    RARUST_BIN="$BIN_DIR/RaRust"
    echo "Installed RaRust binaries to $BIN_DIR"
else
    BIN_DIR="$HOME/.local/bin"
    LIB_DIR="$HOME/.local/lib/rarust"
    DATA_ROOT="${XDG_DATA_HOME:-$HOME/.local/share}"
    CONFIG_ROOT="${XDG_CONFIG_HOME:-$HOME/.config}"
    mkdir -p "$BIN_DIR" "$LIB_DIR"
    install -m 0755 "$SCRIPT_DIR/RaRust" "$BIN_DIR/RaRust"
    ln -sf "$BIN_DIR/RaRust" "$BIN_DIR/rarust"
    install -m 0755 "$SCRIPT_DIR/rarust-cli" "$BIN_DIR/rarust-cli"
    [ -f "$SCRIPT_DIR/rarust-sfx" ] && install -m 0755 "$SCRIPT_DIR/rarust-sfx" "$LIB_DIR/rarust-sfx"
    [ -f "$SCRIPT_DIR/RarFiles.lst" ] && install -m 0644 "$SCRIPT_DIR/RarFiles.lst" "$LIB_DIR/RarFiles.lst"
    RARUST_BIN="$BIN_DIR/RaRust"
    echo "Installed RaRust binaries to $BIN_DIR"
fi

for sz in 64 128 256; do
    ICON_SRC="$SCRIPT_DIR/icons/rarust-${sz}.png"
    if [ -f "$ICON_SRC" ]; then
        mkdir -p "$DATA_ROOT/icons/hicolor/${sz}x${sz}/apps"
        install -m 0644 "$ICON_SRC" "$DATA_ROOT/icons/hicolor/${sz}x${sz}/apps/rarust.png"
    fi
done

mkdir -p "$DATA_ROOT/applications"
cat > "$DATA_ROOT/applications/rarust.desktop" <<EOF
[Desktop Entry]
Version=1.0
Type=Application
Name=RaRust
GenericName=Archive Manager
Comment=Create, extract, test and manage RAR5, ZIP, 7Z and TAR archives
Exec="$RARUST_BIN" %F
Icon=rarust
Terminal=false
Categories=Utility;Archiving;Compression;
MimeType=$ARCHIVE_MIMES
StartupNotify=true
StartupWMClass=RaRust
Keywords=archive;rar;zip;7z;tar;extract;compress;
EOF

if [ "$INSTALL_MENUS" -eq 1 ]; then
    KIO_DIR="$DATA_ROOT/kio/servicemenus"
    mkdir -p "$KIO_DIR"
    cat > "$KIO_DIR/rarust_archive.desktop" <<EOF
[Desktop Entry]
Type=Service
MimeType=$ARCHIVE_MIMES
Actions=rarust_open;rarust_extract;rarust_extract_here;rarust_extract_folder;rarust_test;rarust_convert;
X-KDE-Submenu=RaRust
Icon=rarust
X-KDE-Priority=TopLevel

[Desktop Action rarust_open]
Name=Open with RaRust
Icon=rarust
Exec="$RARUST_BIN" --ctx-open %f

[Desktop Action rarust_extract]
Name=Extract files...
Icon=rarust
Exec="$RARUST_BIN" --ctx-extract %f

[Desktop Action rarust_extract_here]
Name=Extract Here
Icon=rarust
Exec="$RARUST_BIN" --ctx-extract-here %f

[Desktop Action rarust_extract_folder]
Name=Extract to folder
Icon=rarust
Exec="$RARUST_BIN" --ctx-extract-to-folder %f

[Desktop Action rarust_test]
Name=Test archive
Icon=rarust
Exec="$RARUST_BIN" --ctx-test %f

[Desktop Action rarust_convert]
Name=Convert archive...
Icon=rarust
Exec="$RARUST_BIN" --ctx-convert %F
EOF
    chmod 0755 "$KIO_DIR/rarust_archive.desktop"

    cat > "$KIO_DIR/rarust.desktop" <<EOF
[Desktop Entry]
Type=Service
MimeType=all/all;inode/directory;
Actions=rarust_add;rarust_add_quick;rarust_add_zip;
X-KDE-Submenu=RaRust
Icon=rarust
X-KDE-Priority=TopLevel

[Desktop Action rarust_add]
Name=Add to archive...
Icon=rarust
Exec="$RARUST_BIN" --ctx-add %F

[Desktop Action rarust_add_quick]
Name=Add to .rar
Icon=rarust
Exec="$RARUST_BIN" --ctx-add-quick %F

[Desktop Action rarust_add_zip]
Name=Add to .zip
Icon=rarust
Exec="$RARUST_BIN" --ctx-add-quick-zip %F
EOF
    chmod 0755 "$KIO_DIR/rarust.desktop"

    NEMO_DIR="$DATA_ROOT/nemo/actions"
    mkdir -p "$NEMO_DIR"
    write_nemo() {
        cat > "$NEMO_DIR/$1" <<EOF
[Nemo Action]
Active=true
Name=$2
Comment=$3
Exec="$RARUST_BIN" $4 %F
Icon-Name=rarust
Selection=$5
Extensions=$6
Quote=double
EOF
    }
    ARC_EXTS="rar;zip;7z;tar;gz;tgz;bz2;tbz2;xz;txz;zst;tzst;cab;lzh;arj;iso;lz;uue;"
    write_nemo "rarust_open.nemo_action" "RaRust: Open with RaRust" "Open archive in RaRust" "--ctx-open" "s" "$ARC_EXTS"
    write_nemo "rarust_extract_files.nemo_action" "RaRust: Extract files..." "Extract files with RaRust" "--ctx-extract" "s" "$ARC_EXTS"
    write_nemo "rarust_extract_here.nemo_action" "RaRust: Extract Here" "Extract archive here" "--ctx-extract-here" "s" "$ARC_EXTS"
    write_nemo "rarust_extract_folder.nemo_action" "RaRust: Extract to folder" "Extract archive into its own folder" "--ctx-extract-to-folder" "s" "$ARC_EXTS"
    write_nemo "rarust_test.nemo_action" "RaRust: Test archive" "Test archive integrity" "--ctx-test" "s" "$ARC_EXTS"
    write_nemo "rarust_convert.nemo_action" "RaRust: Convert archive..." "Convert archives" "--ctx-convert" "notnone" "$ARC_EXTS"
    write_nemo "rarust_add_archive.nemo_action" "RaRust: Add to archive..." "Create archive with RaRust" "--ctx-add" "notnone" "any;"
    write_nemo "rarust_add_rar.nemo_action" "RaRust: Add to .rar" "Quick compress to RAR5" "--ctx-add-quick" "notnone" "any;"
    write_nemo "rarust_add_zip.nemo_action" "RaRust: Add to .zip" "Quick compress to ZIP" "--ctx-add-quick-zip" "notnone" "any;"

    if [ -n "$CONFIG_ROOT" ]; then
        write_fm_scripts() {
            OUT_DIR="$1"
            ENV_VAR="$2"
            mkdir -p "$OUT_DIR"
            make_single() {
                cat > "$OUT_DIR/$1" <<EOF
#!/bin/sh
set -eu
if [ -n "\${$ENV_VAR:-}" ]; then
  printf '%s\n' "\$$ENV_VAR" | while IFS= read -r f; do
    [ -n "\$f" ] && "$RARUST_BIN" $2 "\$f"
  done
elif [ \$# -gt 0 ]; then
  for f in "\$@"; do
    "$RARUST_BIN" $2 "\$f"
  done
fi
EOF
                chmod 0755 "$OUT_DIR/$1"
            }
            make_multi() {
                cat > "$OUT_DIR/$1" <<EOF
#!/bin/sh
set -eu
if [ -n "\${$ENV_VAR:-}" ]; then
  OLD_IFS="\$IFS"
  IFS='
'
  set -f
  set -- \$$ENV_VAR
  set +f
  IFS="\$OLD_IFS"
fi
[ \$# -gt 0 ] && exec "$RARUST_BIN" $2 "\$@"
EOF
                chmod 0755 "$OUT_DIR/$1"
            }
            make_single "Open with RaRust" "--ctx-open"
            make_single "Extract files..." "--ctx-extract"
            make_single "Extract Here" "--ctx-extract-here"
            make_single "Extract to folder" "--ctx-extract-to-folder"
            make_single "Test archive" "--ctx-test"
            make_multi "Convert archive..." "--ctx-convert"
            make_multi "Add to archive..." "--ctx-add"
            make_multi "Add to .rar" "--ctx-add-quick"
            make_multi "Add to .zip" "--ctx-add-quick-zip"
        }
        write_fm_scripts "$DATA_ROOT/nautilus/scripts/RaRust" "NAUTILUS_SCRIPT_SELECTED_FILE_PATHS"
        write_fm_scripts "$CONFIG_ROOT/caja/scripts/RaRust" "CAJA_SCRIPT_SELECTED_FILE_PATHS"

        THUNAR_UCA="$CONFIG_ROOT/Thunar/uca.xml"
        mkdir -p "$CONFIG_ROOT/Thunar"
        if command -v python3 >/dev/null 2>&1; then
            python3 - "$THUNAR_UCA" "$RARUST_BIN" <<'PY' || true
import os, re, sys
from xml.sax.saxutils import escape

uca_path, bin_path = sys.argv[1], sys.argv[2]
if os.path.isfile(uca_path):
    txt = open(uca_path, "r", encoding="utf-8").read()
    txt = re.sub(r"<action>\s*(?:(?!</action>).)*?<unique-id>rarust-ctx-[^<]*</unique-id>(?:(?!</action>).)*?</action>\r?\n?", "", txt, flags=re.S)
else:
    txt = '<?xml version="1.0" encoding="UTF-8"?>\n<actions>\n</actions>\n'

arc_pats = "*.rar;*.zip;*.7z;*.tar;*.gz;*.tgz;*.bz2;*.tbz2;*.xz;*.txz;*.zst;*.tzst;*.cab;*.lzh;*.arj;*.iso;*.lz;*.uue"
arc_flags = "\t<other-files/>\n"
all_flags = "\t<directories/>\n\t<audio-files/>\n\t<image-files/>\n\t<other-files/>\n\t<text-files/>\n\t<video-files/>\n"
cmd_q = '"' + bin_path.replace('\\', '\\\\').replace('"', '\\"') + '"'

actions = [
    ("rarust-ctx-open", "Open with RaRust", f"{cmd_q} --ctx-open %f", "Open archive in RaRust", arc_pats, arc_flags),
    ("rarust-ctx-extract", "Extract files...", f"{cmd_q} --ctx-extract %f", "Extract archive files with RaRust", arc_pats, arc_flags),
    ("rarust-ctx-extract-here", "Extract Here", f"{cmd_q} --ctx-extract-here %f", "Extract archive into current folder", arc_pats, arc_flags),
    ("rarust-ctx-extract-folder", "Extract to folder", f"{cmd_q} --ctx-extract-to-folder %f", "Extract archive into named folder", arc_pats, arc_flags),
    ("rarust-ctx-test", "Test archive", f"{cmd_q} --ctx-test %f", "Test archive integrity", arc_pats, arc_flags),
    ("rarust-ctx-convert", "Convert archive...", f"{cmd_q} --ctx-convert %F", "Convert archives with RaRust", arc_pats, arc_flags),
    ("rarust-ctx-add", "Add to archive...", f"{cmd_q} --ctx-add %F", "Add selected items to archive", "*", all_flags),
    ("rarust-ctx-add-quick", "Add to .rar", f"{cmd_q} --ctx-add-quick %F", "Quick compress selected items to RAR5 archive", "*", all_flags),
    ("rarust-ctx-add-quick-zip", "Add to .zip", f"{cmd_q} --ctx-add-quick-zip %F", "Quick compress selected items to ZIP archive", "*", all_flags),
]
blocks = []
for uid, name, cmd, desc, pats, flags in actions:
    blocks.append(
        "<action>\n"
        "\t<icon>rarust</icon>\n"
        f"\t<name>{escape(name)}</name>\n"
        "\t<submenu>RaRust</submenu>\n"
        f"\t<unique-id>{escape(uid)}</unique-id>\n"
        f"\t<command>{escape(cmd)}</command>\n"
        f"\t<description>{escape(desc)}</description>\n"
        f"\t<patterns>{escape(pats)}</patterns>\n"
        f"{flags}"
        "</action>\n"
    )
idx = txt.rfind("</actions>")
if idx != -1:
    merged = txt[:idx] + "".join(blocks) + txt[idx:]
    open(uca_path, "w", encoding="utf-8").write(merged)
PY
        elif [ -x "$RARUST_BIN" ]; then
            "$RARUST_BIN" --apply-shell-integration --scope user >/dev/null 2>&1 || true
        fi
    fi
fi

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DATA_ROOT/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$DATA_ROOT/icons/hicolor" >/dev/null 2>&1 || true
fi

if [ "$SET_DEFAULT" -eq 1 ] && [ "$MODE" != "system" ] && command -v xdg-mime >/dev/null 2>&1; then
    OLD_IFS="$IFS"
    IFS=';'
    for m in $ARCHIVE_MIMES; do
        [ -n "$m" ] && xdg-mime default rarust.desktop "$m" >/dev/null 2>&1 || true
    done
    IFS="$OLD_IFS"
    echo "Registered RaRust as default MIME handler for archive formats"
fi

echo "RaRust installation complete!"
echo "Launch with: $RARUST_BIN"
