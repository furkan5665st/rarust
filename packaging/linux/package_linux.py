#!/usr/bin/env python3
import argparse
import gzip
import hashlib
import io
import math
import os
import shutil
import struct
import sys
import tarfile
import time
import zlib
from pathlib import Path

ARCHIVE_MIMES = (
    "application/vnd.rar;application/x-rar;application/x-rar-compressed;"
    "application/zip;application/x-zip-compressed;"
    "application/x-7z-compressed;application/x-tar;"
    "application/gzip;application/x-compressed-tar;"
    "application/x-bzip2;application/x-bzip-compressed-tar;application/x-bzip2-compressed-tar;"
    "application/x-xz;application/x-xz-compressed-tar;"
    "application/zstd;application/x-zstd-compressed-tar;"
    "application/vnd.ms-cab-compressed;application/x-lha;application/x-arj;"
    "application/x-iso9660-image;application/vnd.efi.iso;"
    "application/x-lzip;application/x-lzip-compressed-tar;"
    "text/x-uuencode;application/x-compress;"
)

ARCHIVE_EXTS = "rar;zip;7z;tar;gz;tgz;bz2;tbz2;xz;txz;zst;tzst;cab;lzh;arj;iso;lz;uue;"


def blend_pixel(buf, w, h, x, y, r, g, b, a):
    if x < 0 or y < 0 or x >= w or y >= h or a <= 0.0:
        return
    idx = (y * w + x) * 4
    a = max(0.0, min(1.0, a))
    inv = 1.0 - a
    buf[idx] = round(r * a + buf[idx] * inv)
    buf[idx + 1] = round(g * a + buf[idx + 1] * inv)
    buf[idx + 2] = round(b * a + buf[idx + 2] * inv)
    oa = a + (buf[idx + 3] / 255.0) * inv
    buf[idx + 3] = round(oa * 255.0)


def fill_rrect(buf, w, h, x0, y0, x1, y1, rad, c1, c2):
    min_x = max(0, math.floor(x0))
    max_x = min(w - 1, math.ceil(x1))
    min_y = max(0, math.floor(y0))
    max_y = min(h - 1, math.ceil(y1))
    ht = max(1.0, y1 - y0)
    for py in range(min_y, max_y + 1):
        cy = py + 0.5
        t = max(0.0, min(1.0, (cy - y0) / ht))
        r = int(c1[0] * (1.0 - t) + c2[0] * t)
        g = int(c1[1] * (1.0 - t) + c2[1] * t)
        b = int(c1[2] * (1.0 - t) + c2[2] * t)
        if cy < y0 + rad:
            qy = y0 + rad - cy
        elif cy > y1 - rad:
            qy = cy - (y1 - rad)
        else:
            qy = 0.0
        for px in range(min_x, max_x + 1):
            cx = px + 0.5
            if cx < x0 + rad:
                qx = x0 + rad - cx
            elif cx > x1 - rad:
                qx = cx - (x1 - rad)
            else:
                qx = 0.0
            if qx > 0.0 and qy > 0.0:
                dist = math.hypot(qx, qy) - rad
            else:
                dist = max(x0 - cx, cx - x1, y0 - cy, cy - y1)
            if dist < 0.7:
                cov = max(0.0, min(1.0, 0.7 - dist))
                blend_pixel(buf, w, h, px, py, r, g, b, cov)


def render_rarust_png(size: int) -> bytes:
    buf = bytearray(size * size * 4)
    s = float(size)
    fill_rrect(buf, size, size, s * 0.14, s * 0.78, s * 0.88, s * 0.90, s * 0.06, (20, 20, 20), (0, 0, 0))
    fill_rrect(buf, size, size, s * 0.10, s * 0.62, s * 0.86, s * 0.86, s * 0.05, (68, 178, 92), (36, 124, 58))
    fill_rrect(buf, size, size, s * 0.22, s * 0.67, s * 0.82, s * 0.81, s * 0.03, (244, 240, 224), (220, 212, 192))
    fill_rrect(buf, size, size, s * 0.14, s * 0.38, s * 0.88, s * 0.61, s * 0.05, (56, 146, 228), (26, 94, 176))
    fill_rrect(buf, size, size, s * 0.26, s * 0.43, s * 0.84, s * 0.56, s * 0.03, (246, 244, 232), (224, 218, 200))
    fill_rrect(buf, size, size, s * 0.12, s * 0.13, s * 0.84, s * 0.37, s * 0.05, (214, 72, 92), (156, 36, 56))
    fill_rrect(buf, size, size, s * 0.24, s * 0.18, s * 0.80, s * 0.32, s * 0.03, (248, 244, 234), (228, 220, 204))
    fill_rrect(buf, size, size, s * 0.42, s * 0.08, s * 0.58, s * 0.90, s * 0.03, (154, 96, 46), (102, 58, 24))
    fill_rrect(buf, size, size, s * 0.38, s * 0.40, s * 0.62, s * 0.59, s * 0.04, (252, 208, 66), (212, 148, 24))
    fill_rrect(buf, size, size, s * 0.44, s * 0.45, s * 0.56, s * 0.54, s * 0.02, (124, 74, 34), (96, 54, 22))

    raw = bytearray()
    stride = size * 4
    for y in range(size):
        raw.append(0)
        raw.extend(buf[y * stride : (y + 1) * stride])

    def png_chunk(ctype: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(ctype + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + ctype + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    idat = zlib.compress(bytes(raw), 9)
    return b"\x89PNG\r\n\x1a\n" + png_chunk(b"IHDR", ihdr) + png_chunk(b"IDAT", idat) + png_chunk(b"IEND", b"")


def verify_linux_elf(path: Path):
    data = path.read_bytes()
    if len(data) < 64 or data[:4] != b"\x7fELF":
        raise SystemExit(f"ERROR: {path} is not a valid ELF binary")
    ei_class = data[4]
    ei_data = data[5]
    e_machine = struct.unpack_from("<H", data, 18)[0]
    if ei_class != 2 or ei_data != 1 or e_machine != 62:
        raise SystemExit(
            f"ERROR: {path} is not x86_64 ELF64 (class={ei_class}, data={ei_data}, machine={e_machine})"
        )


def read_lf(path: Path) -> bytes:
    return path.read_bytes().replace(b"\r\n", b"\n")


def add_tar_bytes(tf: tarfile.TarFile, arcname: str, data: bytes, mode: int, mtime: int):
    info = tarfile.TarInfo(name=arcname)
    info.size = len(data)
    info.mode = mode
    info.mtime = mtime
    info.uid = 0
    info.gid = 0
    info.uname = "root"
    info.gname = "root"
    tf.addfile(info, io.BytesIO(data))


def add_tar_dir(tf: tarfile.TarFile, arcname: str, mode: int, mtime: int):
    info = tarfile.TarInfo(name=arcname)
    info.type = tarfile.DIRTYPE
    info.mode = mode
    info.mtime = mtime
    info.uid = 0
    info.gid = 0
    info.uname = "root"
    info.gname = "root"
    tf.addfile(info)


def add_tar_symlink(tf: tarfile.TarFile, arcname: str, target: str, mtime: int):
    info = tarfile.TarInfo(name=arcname)
    info.type = tarfile.SYMTYPE
    info.linkname = target
    info.mode = 0o777
    info.mtime = mtime
    info.uid = 0
    info.gid = 0
    info.uname = "root"
    info.gname = "root"
    tf.addfile(info)


def ar_entry(name: str, data: bytes, mtime: int) -> bytes:
    hdr = (
        f"{name:<16}"
        f"{mtime:<12}"
        f"{0:<6}"
        f"{0:<6}"
        f"{'100644':<8}"
        f"{len(data):<10}"
        "`\n"
    ).encode("ascii")
    assert len(hdr) == 60
    pad = b"\n" if len(data) % 2 == 1 else b""
    return hdr + data + pad


def dolphin_archive_desktop(bin_path: str) -> bytes:
    return (
        "[Desktop Entry]\n"
        "Type=Service\n"
        f"MimeType={ARCHIVE_MIMES}\n"
        "Actions=rarust_open;rarust_extract;rarust_extract_here;rarust_extract_folder;rarust_test;rarust_convert;\n"
        "X-KDE-Submenu=RaRust\n"
        "Icon=rarust\n"
        "X-KDE-Priority=TopLevel\n\n"
        "[Desktop Action rarust_open]\nName=Open with RaRust\nIcon=rarust\n"
        f'Exec="{bin_path}" --ctx-open %f\n\n'
        "[Desktop Action rarust_extract]\nName=Extract files...\nIcon=rarust\n"
        f'Exec="{bin_path}" --ctx-extract %f\n\n'
        "[Desktop Action rarust_extract_here]\nName=Extract Here\nIcon=rarust\n"
        f'Exec="{bin_path}" --ctx-extract-here %f\n\n'
        "[Desktop Action rarust_extract_folder]\nName=Extract to folder\nIcon=rarust\n"
        f'Exec="{bin_path}" --ctx-extract-to-folder %f\n\n'
        "[Desktop Action rarust_test]\nName=Test archive\nIcon=rarust\n"
        f'Exec="{bin_path}" --ctx-test %f\n\n'
        "[Desktop Action rarust_convert]\nName=Convert archive...\nIcon=rarust\n"
        f'Exec="{bin_path}" --ctx-convert %F\n'
    ).encode("utf-8")


def dolphin_general_desktop(bin_path: str) -> bytes:
    return (
        "[Desktop Entry]\n"
        "Type=Service\n"
        "MimeType=all/all;inode/directory;\n"
        "Actions=rarust_add;rarust_add_quick;rarust_add_zip;\n"
        "X-KDE-Submenu=RaRust\n"
        "Icon=rarust\n"
        "X-KDE-Priority=TopLevel\n\n"
        "[Desktop Action rarust_add]\nName=Add to archive...\nIcon=rarust\n"
        f'Exec="{bin_path}" --ctx-add %F\n\n'
        "[Desktop Action rarust_add_quick]\nName=Add to .rar\nIcon=rarust\n"
        f'Exec="{bin_path}" --ctx-add-quick %F\n\n'
        "[Desktop Action rarust_add_zip]\nName=Add to .zip\nIcon=rarust\n"
        f'Exec="{bin_path}" --ctx-add-quick-zip %F\n'
    ).encode("utf-8")


def nemo_actions(bin_path: str) -> dict:
    specs = [
        ("rarust_open.nemo_action", "RaRust: Open with RaRust", "Open archive in RaRust", "--ctx-open", "s", ARCHIVE_EXTS),
        ("rarust_extract_files.nemo_action", "RaRust: Extract files...", "Extract archive files with RaRust", "--ctx-extract", "s", ARCHIVE_EXTS),
        ("rarust_extract_here.nemo_action", "RaRust: Extract Here", "Extract archive directly here", "--ctx-extract-here", "s", ARCHIVE_EXTS),
        ("rarust_extract_folder.nemo_action", "RaRust: Extract to folder", "Extract archive into named folder", "--ctx-extract-to-folder", "s", ARCHIVE_EXTS),
        ("rarust_test.nemo_action", "RaRust: Test archive", "Test archive integrity", "--ctx-test", "s", ARCHIVE_EXTS),
        ("rarust_convert.nemo_action", "RaRust: Convert archive...", "Convert archives with RaRust", "--ctx-convert", "notnone", ARCHIVE_EXTS),
        ("rarust_add_archive.nemo_action", "RaRust: Add to archive...", "Create archive with RaRust", "--ctx-add", "notnone", "any;"),
        ("rarust_add_rar.nemo_action", "RaRust: Add to .rar", "Quick compress to RAR5 archive", "--ctx-add-quick", "notnone", "any;"),
        ("rarust_add_zip.nemo_action", "RaRust: Add to .zip", "Quick compress to ZIP archive", "--ctx-add-quick-zip", "notnone", "any;"),
    ]
    out = {}
    for fname, name, comment, flag, sel, exts in specs:
        out[fname] = (
            "[Nemo Action]\n"
            "Active=true\n"
            f"Name={name}\n"
            f"Comment={comment}\n"
            f'Exec="{bin_path}" {flag} %F\n'
            "Icon-Name=rarust\n"
            f"Selection={sel}\n"
            f"Extensions={exts}\n"
            "Quote=double\n"
        ).encode("utf-8")
    return out


README_TXT = b"""RaRust for Linux (x86_64)
=========================

Included binaries:
  - RaRust      : Native GUI Archive Manager (RAR5, ZIP, 7Z, TAR/GZ/BZ2/XZ/ZST, CAB, ISO, ...)
  - rarust-cli  : High-speed command-line archiver
  - rarust-sfx  : Linux ELF self-extracting archive stub

Quick Start:
  1. Portable mode (no installation):
       ./RaRust
     To keep settings inside this folder and add desktop/context menus:
       ./install.sh --portable

  2. Per-user installation (~/.local/bin, no sudo needed):
       ./install.sh --user
     Add --set-default to make RaRust your default archive handler:
       ./install.sh --user --set-default

  3. System-wide installation (/usr/local/bin):
       sudo ./install.sh --system

  4. Debian / Ubuntu package (.deb):
       sudo apt install ./RaRust-linux-x86_64.deb
     To also enable per-user Nautilus / Caja / Thunar right-click menus:
       RaRust --apply-shell-integration --scope user

  5. Uninstall:
       ./uninstall.sh          (or sudo ./uninstall.sh --system)
"""


def main():
    parser = argparse.ArgumentParser(description="Build RaRust Linux .tar.gz and .deb packages")
    parser.add_argument("--bin-dir", required=True, type=Path)
    parser.add_argument("--dist-dir", required=True, type=Path)
    parser.add_argument("--version", default="1.0.0")
    parser.add_argument("--arch", default="amd64")
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parents[2]
    pkg_dir = repo_root / "packaging" / "linux"
    bin_dir = args.bin_dir.resolve()
    dist_dir = args.dist_dir.resolve()
    dist_dir.mkdir(parents=True, exist_ok=True)

    gui_bin = bin_dir / "RaRust"
    cli_bin = bin_dir / "rarust-cli"
    sfx_bin = bin_dir / "rarust-sfx"
    for p in (gui_bin, cli_bin, sfx_bin):
        if not p.is_file():
            raise SystemExit(f"ERROR: missing compiled Linux binary: {p}")
        verify_linux_elf(p)

    rarfiles_lst = repo_root / "RarFiles.lst"
    rarfiles_bytes = read_lf(rarfiles_lst) if rarfiles_lst.is_file() else b"*.txt\n*.md\n$default\n"
    desktop_bytes = read_lf(pkg_dir / "rarust.desktop")
    install_sh = read_lf(pkg_dir / "install.sh")
    uninstall_sh = read_lf(pkg_dir / "uninstall.sh")

    icons = {sz: render_rarust_png(sz) for sz in (64, 128, 256)}
    mtime = int(time.time())

    gui_bytes = gui_bin.read_bytes()
    cli_bytes = cli_bin.read_bytes()
    sfx_bytes = sfx_bin.read_bytes()

    standalone_cli = dist_dir / "rarust-cli-linux-x86_64"
    shutil.copyfile(cli_bin, standalone_cli)
    try:
        os.chmod(standalone_cli, 0o755)
    except OSError:
        pass

    tar_path = dist_dir / "RaRust-linux-x86_64.tar.gz"
    root_name = "RaRust-linux-x86_64"
    with tarfile.open(tar_path, "w:gz", format=tarfile.GNU_FORMAT) as tf:
        add_tar_dir(tf, root_name, 0o755, mtime)
        add_tar_dir(tf, f"{root_name}/icons", 0o755, mtime)
        add_tar_bytes(tf, f"{root_name}/RaRust", gui_bytes, 0o755, mtime)
        add_tar_bytes(tf, f"{root_name}/rarust-cli", cli_bytes, 0o755, mtime)
        add_tar_bytes(tf, f"{root_name}/rarust-sfx", sfx_bytes, 0o755, mtime)
        add_tar_bytes(tf, f"{root_name}/RarFiles.lst", rarfiles_bytes, 0o644, mtime)
        add_tar_bytes(tf, f"{root_name}/rarust.desktop", desktop_bytes, 0o644, mtime)
        add_tar_bytes(tf, f"{root_name}/install.sh", install_sh, 0o755, mtime)
        add_tar_bytes(tf, f"{root_name}/uninstall.sh", uninstall_sh, 0o755, mtime)
        add_tar_bytes(tf, f"{root_name}/README.txt", README_TXT, 0o644, mtime)
        for sz, png in icons.items():
            add_tar_bytes(tf, f"{root_name}/icons/rarust-{sz}.png", png, 0o644, mtime)

    data_buf = io.BytesIO()
    md5_lines = []
    installed_bytes = 0

    def put_deb_file(tf, rel_path: str, payload: bytes, mode: int):
        nonlocal installed_bytes
        add_tar_bytes(tf, f"./{rel_path}", payload, mode, mtime)
        md5_lines.append(f"{hashlib.md5(payload).hexdigest()}  {rel_path}\n")
        installed_bytes += len(payload)

    user_menu_helper = (
        "#!/bin/sh\n"
        "set -eu\n"
        "exec /usr/bin/RaRust --apply-shell-integration --scope user \"$@\"\n"
    ).encode("utf-8")

    with tarfile.open(fileobj=data_buf, mode="w:gz", format=tarfile.GNU_FORMAT) as tf:
        for d in [
            "./",
            "./usr",
            "./usr/bin",
            "./usr/lib",
            "./usr/lib/rarust",
            "./usr/share",
            "./usr/share/applications",
            "./usr/share/doc",
            "./usr/share/doc/rarust",
            "./usr/share/icons",
            "./usr/share/icons/hicolor",
            "./usr/share/icons/hicolor/64x64",
            "./usr/share/icons/hicolor/64x64/apps",
            "./usr/share/icons/hicolor/128x128",
            "./usr/share/icons/hicolor/128x128/apps",
            "./usr/share/icons/hicolor/256x256",
            "./usr/share/icons/hicolor/256x256/apps",
            "./usr/share/kio",
            "./usr/share/kio/servicemenus",
            "./usr/share/nemo",
            "./usr/share/nemo/actions",
            "./usr/share/rarust",
        ]:
            add_tar_dir(tf, d, 0o755, mtime)

        put_deb_file(tf, "usr/bin/RaRust", gui_bytes, 0o755)
        add_tar_symlink(tf, "./usr/bin/rarust", "RaRust", mtime)
        put_deb_file(tf, "usr/bin/rarust-cli", cli_bytes, 0o755)
        put_deb_file(tf, "usr/lib/rarust/rarust-sfx", sfx_bytes, 0o755)
        put_deb_file(tf, "usr/lib/rarust/RarFiles.lst", rarfiles_bytes, 0o644)
        put_deb_file(tf, "usr/share/applications/rarust.desktop", desktop_bytes, 0o644)
        for sz, png in icons.items():
            put_deb_file(tf, f"usr/share/icons/hicolor/{sz}x{sz}/apps/rarust.png", png, 0o644)
        put_deb_file(tf, "usr/share/kio/servicemenus/rarust_archive.desktop", dolphin_archive_desktop("/usr/bin/RaRust"), 0o755)
        put_deb_file(tf, "usr/share/kio/servicemenus/rarust.desktop", dolphin_general_desktop("/usr/bin/RaRust"), 0o755)
        for fname, content in nemo_actions("/usr/bin/RaRust").items():
            put_deb_file(tf, f"usr/share/nemo/actions/{fname}", content, 0o644)
        put_deb_file(tf, "usr/share/rarust/install-user-menus.sh", user_menu_helper, 0o755)
        put_deb_file(tf, "usr/share/doc/rarust/README.txt", README_TXT, 0o644)

    installed_kib = max(1, (installed_bytes + 1023) // 1024)
    control_txt = (
        f"Package: rarust\n"
        f"Version: {args.version}\n"
        f"Section: utils\n"
        f"Priority: optional\n"
        f"Architecture: {args.arch}\n"
        f"Installed-Size: {installed_kib}\n"
        f"Depends: libc6 (>= 2.31), libgcc-s1 | libgcc1\n"
        f"Recommends: xdg-utils, desktop-file-utils\n"
        f"Maintainer: RaRust Project <rarust@localhost>\n"
        f"Description: RaRust Archive Manager (RAR5, ZIP, 7Z, TAR/ZST)\n"
        f" High-performance cross-platform archive manager written in Rust.\n"
        f" Supports RAR5, ZIP, 7Z, TAR, GZ, BZ2, XZ, ZST, CAB, ISO and more,\n"
        f" with native GUI, CLI, SFX stub, and desktop file-manager menus.\n"
    ).encode("utf-8")

    postinst = (
        "#!/bin/sh\n"
        "set -e\n"
        "if command -v update-desktop-database >/dev/null 2>&1; then\n"
        "    update-desktop-database -q /usr/share/applications || true\n"
        "fi\n"
        "if command -v gtk-update-icon-cache >/dev/null 2>&1; then\n"
        "    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true\n"
        "fi\n"
    ).encode("utf-8")

    postrm = postinst

    control_buf = io.BytesIO()
    with tarfile.open(fileobj=control_buf, mode="w:gz", format=tarfile.GNU_FORMAT) as tf:
        add_tar_dir(tf, "./", 0o755, mtime)
        add_tar_bytes(tf, "./control", control_txt, 0o644, mtime)
        add_tar_bytes(tf, "./md5sums", "".join(md5_lines).encode("utf-8"), 0o644, mtime)
        add_tar_bytes(tf, "./postinst", postinst, 0o755, mtime)
        add_tar_bytes(tf, "./postrm", postrm, 0o755, mtime)

    deb_path = dist_dir / "RaRust-linux-x86_64.deb"
    with open(deb_path, "wb") as f:
        f.write(b"!<arch>\n")
        f.write(ar_entry("debian-binary", b"2.0\n", mtime))
        f.write(ar_entry("control.tar.gz", control_buf.getvalue(), mtime))
        f.write(ar_entry("data.tar.gz", data_buf.getvalue(), mtime))

    print(f"Built {tar_path} ({tar_path.stat().st_size} bytes)")
    print(f"Built {deb_path} ({deb_path.stat().st_size} bytes)")
    print(f"Built {standalone_cli} ({standalone_cli.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
