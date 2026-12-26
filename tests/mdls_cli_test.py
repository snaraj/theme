#!/usr/bin/env python3
"""macOS download-source contract against the actual theme CLI, which reads the
attribute itself: an mdls on PATH that would answer wrongly must never start.

Only index/list/search/preview are allowed. Cache writes stay in private target
fixtures; all image bytes and source attributes are synthetic. CI also runs the
published tag's copy of this file, so its name has to stay.
"""

import os
from pathlib import Path
import plistlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def png(path, color):
    def chunk(kind, data):
        return (struct.pack("!I", len(data)) + kind + data
                + struct.pack("!I", zlib.crc32(kind + data) & 0xFFFFFFFF))
    rows = b"".join(b"\0" + bytes(color) * 32 for _ in range(24))
    path.write_bytes(b"\x89PNG\r\n\x1a\n"
                     + chunk(b"IHDR", struct.pack("!2I5B", 32, 24, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def attribute(path, name, value):
    subprocess.run(["/usr/bin/xattr", "-wx", name, value.hex(), str(path)],
                   check=True, capture_output=True, timeout=10)


def downloaded(path, urls):
    attribute(path, "com.apple.metadata:kMDItemWhereFroms",
              urls if isinstance(urls, bytes) else plistlib.dumps(urls, fmt=plistlib.FMT_BINARY))


def main():
    require(len(sys.argv) <= 2, "usage: mdls_cli_test.py [theme-binary]")
    if sys.platform != "darwin":
        print("mdls CLI: SKIP (macOS only)")
        return
    repo = Path(__file__).resolve().parents[1]
    binary = Path(sys.argv[1] if len(sys.argv) == 2 else
                  os.environ.get("THEME_BIN", repo / "target/release/theme")).resolve()
    require(binary.is_file(), f"theme binary is missing: {binary}")
    target = repo / "target"
    target.mkdir(exist_ok=True)
    fixture = Path(tempfile.mkdtemp(prefix="mdls-cli-", dir=target))
    try:
        dirs = {name: fixture / name for name in ("library", "config", "kitty", "bin", "tmp")}
        for directory in dirs.values():
            directory.mkdir(mode=0o700)
        labels = {"amber sample.png": "qxvhost", "fern.png": "qjkhost", "river.png": "qzfhost"}
        paths = [dirs["library"] / name for name in labels]
        for path, color in zip(paths, ((44, 65, 110), (60, 90, 30), (30, 95, 150))):
            png(path, color)
            downloaded(path, [f"https://{labels[path.name]}/image", "https://referrer.invalid/"])
        settings = dirs["kitty"] / "kitty.conf"
        settings.write_text("background_opacity 1\n", encoding="utf-8")
        started = fixture / "mdls-started"
        fake = dirs["bin"] / "mdls"
        fake.write_text(f"#!/bin/sh\n: > '{started}'\nprintf '(\\n    \"https://wronghost/\"\\n)'\n",
                        encoding="utf-8")
        fake.chmod(0o700)
        # Preserve the real HOME if present, never redirect it. Every theme
        # configuration/cache/library path is explicitly fixture-owned.
        env = {key: os.environ[key] for key in ("HOME", "USER", "LOGNAME") if key in os.environ}
        env.update(PATH=f"{dirs['bin']}:/usr/bin:/bin", TMPDIR=str(dirs["tmp"]),
                   CONFIG_DIR=str(dirs["config"]), KITTY_CONFIG_DIRECTORY=str(dirs["kitty"]),
                   THEME_WALLPAPER_DIR=str(dirs["library"]), THEME_CACHE_DIR=str(fixture / "cache"),
                   THEME_NO_UPDATE_CHECK="1", THEME_OPACITY="1", THEME_CONTRAST="4.5",
                   THEME_FORMATS="png", THEME_EXCLUDE_FORMATS="", COLUMNS="240",
                   TERM="xterm-256color", TZ="UTC", LANG="C", LC_ALL="C")

        def run(*args):
            require(args[0] in ("list", "search", "index", "preview"),
                    "fixture command outside read-only allowlist")
            result = subprocess.run([str(binary), *args], input=b"", stdout=subprocess.PIPE,
                                    stderr=subprocess.PIPE, timeout=20, env=env)
            require(result.returncode == 0, f"{args}: {result.returncode}: {result.stderr!r}")
            require(not started.exists(), f"{args} started mdls")
            return result.stdout

        def mapped(output, expected):
            text = re.sub(rb"\x1b\[[0-9;:]*m", b"", output).decode("utf-8")
            for path in paths:
                rows = [line for line in text.splitlines() if line.startswith("  " + path.stem + " ")]
                require(len(rows) == 1, f"missing/duplicate row for {path.name}: {text!r}")
                # COLUMNS=240 fixes TITLE at 44 cells and COLORSCHEME at 24.
                require(rows[0][74:84].strip() == expected[path.name],
                        f"wrong source mapping for {path.name}: {rows[0]!r}")

        def found(label, path):
            output = run("search", label, "--all")
            require(path.stem.encode() in output and f"source: {label}".encode() in output
                    and b"1 of 3 wallpapers match" in output, f"{label} lost its match: {output!r}")

        def indexed():
            output = run("index")
            require(b"cached 3 of 3 metadata record(s)" in output, f"index not persisted: {output!r}")

        indexed()
        mapped(run("list", "-v", "--all"), labels)
        require(labels[paths[0].name].encode() in run("preview", "-v", str(paths[0])),
                "preview lost the source")
        for path in paths:
            found(labels[path.name], path)

        # A changed attribute changes the file's identity: no stale answer.
        changed = paths[0]
        downloaded(changed, ["https://qwvhost/image"])
        found("qwvhost", changed)

        # Bytes nobody should trust are an unknown source, and one hostile
        # value never costs the other images their cached records.
        for bad in (b"bplist00", b"\xff" * 200, b"bplist00" + b"\xff" * 60,
                    [], ["https://long.invalid/" + "q" * 70_000]):
            downloaded(changed, bad)
            mapped(run("list", "-v", "--all"), labels | {changed.name: "-"})
        downloaded(changed, ["https://" + "h" * 9000 + "/"])
        indexed()
        record = next((fixture / "cache").glob("library-index-*"))
        before = record.stat().st_ino, record.stat().st_mtime_ns
        found(labels[paths[1].name], paths[1])
        require(before == (record.stat().st_ino, record.stat().st_mtime_ns),
                "one long host made the index unreadable")

        # Our own record wins over the system's.
        attribute(changed, "theme.source", b"https://qxattr/fixture")
        mapped(run("list", "-v", "--all"), labels | {changed.name: "qxattr"})
        require(settings.read_text(encoding="utf-8") == "background_opacity 1\n"
                and list(dirs["config"].iterdir()) == []
                and list(dirs["kitty"].iterdir()) == [settings], "fixture settings changed")
        print("download source: attribute read, hostile values, precedence and index reuse PASS")
    finally:
        shutil.rmtree(fixture)


if __name__ == "__main__":
    main()
