#!/bin/sh
set -eu

MODE="auto"
for arg in "$@"; do
    case "$arg" in
        --system) MODE="system" ;;
        --user) MODE="user" ;;
        -h|--help)
            cat <<'EOF'
RaRust Linux Uninstaller
Usage: ./uninstall.sh [--user|--system]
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
    if [ "$(id -u)" -eq 0 ]; then
        MODE="system"
    else
        MODE="user"
    fi
fi

remove_scope() {
    BIN_DIR="$1"
    LIB_DIR="$2"
    DATA_ROOT="$3"
    CONFIG_ROOT="$4"

    if [ -x "$BIN_DIR/RaRust" ]; then
        if [ "$MODE" = "system" ]; then
            "$BIN_DIR/RaRust" --apply-shell-integration --scope machine --remove >/dev/null 2>&1 || true
        else
            "$BIN_DIR/RaRust" --apply-shell-integration --scope user --remove >/dev/null 2>&1 || true
        fi
    fi

    rm -f "$BIN_DIR/RaRust" "$BIN_DIR/rarust" "$BIN_DIR/rarust-cli"
    rm -rf "$LIB_DIR"
    rm -f "$DATA_ROOT/applications/rarust.desktop"
    for sz in 64 128 256; do
        rm -f "$DATA_ROOT/icons/hicolor/${sz}x${sz}/apps/rarust.png"
    done
    rm -f "$DATA_ROOT/kio/servicemenus/rarust.desktop" "$DATA_ROOT/kio/servicemenus/rarust_archive.desktop"
    rm -f "$DATA_ROOT/kservices5/ServiceMenus/rarust.desktop" "$DATA_ROOT/kservices5/ServiceMenus/rarust_archive.desktop"
    rm -f "$DATA_ROOT/nemo/actions"/rarust_*.nemo_action

    if [ -n "$CONFIG_ROOT" ]; then
        rm -rf "$DATA_ROOT/nautilus/scripts/RaRust"
        rm -rf "$CONFIG_ROOT/caja/scripts/RaRust"
        if [ -f "$CONFIG_ROOT/Thunar/uca.xml" ] && command -v python3 >/dev/null 2>&1; then
            python3 - "$CONFIG_ROOT/Thunar/uca.xml" <<'PY' || true
import re, sys
p = sys.argv[1]
txt = open(p, "r", encoding="utf-8").read()
cleaned = re.sub(r"<action>\s*(?:(?!</action>).)*?<unique-id>rarust-ctx-[^<]*</unique-id>(?:(?!</action>).)*?</action>\r?\n?", "", txt, flags=re.S)
open(p, "w", encoding="utf-8").write(cleaned)
PY
        fi
        if [ -f "$CONFIG_ROOT/mimeapps.list" ] && command -v python3 >/dev/null 2>&1; then
            python3 - "$CONFIG_ROOT/mimeapps.list" <<'PY' || true
import sys
p = sys.argv[1]
out = []
for line in open(p, "r", encoding="utf-8"):
    if "=" in line and "rarust.desktop" in line:
        k, v = line.rstrip("\r\n").split("=", 1)
        items = [x.strip() for x in v.split(";") if x.strip() and x.strip() != "rarust.desktop"]
        if items:
            suffix = ";" if v.strip().endswith(";") or len(items) > 1 else ""
            out.append(f"{k}={';'.join(items)}{suffix}\n")
    else:
        out.append(line)
open(p, "w", encoding="utf-8").writelines(out)
PY
        fi
    fi

    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$DATA_ROOT/applications" >/dev/null 2>&1 || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -f -t "$DATA_ROOT/icons/hicolor" >/dev/null 2>&1 || true
    fi
}

if [ "$MODE" = "system" ]; then
    if [ "$(id -u)" -ne 0 ]; then
        echo "System uninstall requires root/sudo." >&2
        exit 1
    fi
    remove_scope "/usr/local/bin" "/usr/local/lib/rarust" "/usr/share" ""
    echo "Removed system-wide RaRust installation."
else
    DATA_ROOT="${XDG_DATA_HOME:-$HOME/.local/share}"
    CONFIG_ROOT="${XDG_CONFIG_HOME:-$HOME/.config}"
    remove_scope "$HOME/.local/bin" "$HOME/.local/lib/rarust" "$DATA_ROOT" "$CONFIG_ROOT"
    rm -f "${XDG_DESKTOP_DIR:-$HOME/Desktop}/RaRust.desktop"
    echo "Removed user RaRust installation."
fi
