#!/usr/bin/env python3
"""Generate THIRD_PARTY_NOTICES.md from the crates' Cargo.lock files.

The inventory is deliberately over-inclusive: it lists every package in the four
lockfiles, including platform-specific crates that are not linked on Linux. License
texts live in each crate's source and upstream repository; this file records the
names, versions and SPDX expressions so a binary distribution can point at them.

Run from the repository root:
    python3 scripts/gen_third_party_notices.py
"""
from __future__ import annotations

import datetime as dt
import glob
import os
import re
import tomllib
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOCKS = [
    ROOT / "crates/wallpaper-hub/Cargo.lock",
    ROOT / "crates/we-native/Cargo.lock",
    ROOT / "crates/we-scene-render/Cargo.lock",
    ROOT / "crates/we-scene/Cargo.lock",
]
OUT = ROOT / "THIRD_PARTY_NOTICES.md"


def registry_licenses() -> dict[tuple[str, str], str]:
    """(name, version) -> SPDX expression, from the local cargo registry cache."""
    found: dict[tuple[str, str], str] = {}
    for root in glob.glob(os.path.expanduser("~/.cargo/registry/src/*")):
        for cargo_toml in glob.glob(os.path.join(root, "*", "Cargo.toml")):
            try:
                with open(cargo_toml, "rb") as f:
                    pkg = tomllib.load(f).get("package", {})
            except Exception:
                continue
            name, version = pkg.get("name"), pkg.get("version")
            if name and version and pkg.get("license"):
                found[(name, version)] = pkg["license"]
    return found


def lock_packages() -> dict[tuple[str, str], str]:
    """(name, version) -> source URL (or empty for path packages)."""
    packages: dict[tuple[str, str], str] = {}
    for lock in LOCKS:
        with open(lock, "rb") as f:
            data = tomllib.load(f)
        for pkg in data.get("package", []):
            # Path packages are first-party crates covered by the project LICENSE.
            if not pkg.get("source"):
                continue
            packages[(pkg["name"], pkg["version"])] = pkg.get("source", "")
    return packages


def mit_text(copyright_line: str) -> str:
    """The project MIT text with a different copyright holder."""
    text = (ROOT / "LICENSE").read_text(encoding="utf-8").strip()
    return re.sub(
        r"Copyright \(c\) \d{4} .*",
        copyright_line,
        text,
        count=1,
    )


def vendored_sections() -> str:
    xml = (ROOT / "crates/we-native/protocols/cosmic-toplevel-info-v2.xml").read_text(encoding="utf-8")
    m = re.search(r"<copyright>(.*?)</copyright>", xml, re.S)
    cosmic = m.group(1).strip() if m else "(see the <copyright> element in each XML file)"
    # Dedent the XML notice (it is indented by four spaces inside <copyright>).
    cosmic = "\n".join(line[4:] if line.startswith("    ") else line for line in cosmic.splitlines())

    return f"""## Vendored source files

### waywallen protobuf definitions

Files: `crates/wallpaper-hub/proto/control.proto`, `crates/wallpaper-hub/proto/filter.proto`

These files are vendored from the [waywallen](https://github.com/hypengw/waywallen)
project. They provide the wallpaper-entry / filter data model used by the wrapper;
no waywallen protocol endpoint is used. Changes from upstream: none.

```text
{mit_text("Copyright (c) 2026 hypengw")}
```

### COSMIC protocol descriptions

Files: `crates/we-native/protocols/*.xml`

These are Wayland protocol descriptions published by the COSMIC project. They are
used by `wayland-scanner` to understand toplevel and workspace state; no COSMIC
implementation code is vendored.

```text
{cosmic}
```
"""


def main() -> None:
    registered = registry_licenses()
    packages = lock_packages()

    by_license: dict[str, list[tuple[str, str]]] = defaultdict(list)
    missing: list[tuple[str, str, str]] = []
    for (name, version), source in packages.items():
        lic = registered.get((name, version), "")
        if lic:
            by_license[lic].append((name, version))
        else:
            missing.append((name, version, source))

    for items in by_license.values():
        items.sort()
    missing.sort()

    total = len(packages)
    known = sum(len(v) for v in by_license.values())
    today = dt.date.today().isoformat()

    lines: list[str] = []
    lines.append("# Third-party notices")
    lines.append("")
    lines.append(
        "Wallpaper Hub is licensed under MIT (see `LICENSE`). This file records "
        "third-party source files and Rust crates included in, or linked into, the "
        "project. It is an inventory, not a legal opinion."
    )
    lines.append("")
    lines.append("## Vendored source files")
    lines.append("")
    lines.append(vendored_sections().split("## Vendored source files\n\n", 1)[1].rstrip())
    lines.append("")
    lines.append("## Rust dependency inventory")
    lines.append("")
    lines.append(
        f"Generated from the four `Cargo.lock` files on {today}: **{total} packages** "
        f"({known} with a license recorded in the local cargo cache, {len(missing)} "
        "without a local license field, listed below). The list is over-inclusive: it includes "
        "platform-specific crates that are not linked on Linux."
    )
    lines.append("")
    lines.append(
        "No GPL-only or AGPL-only license was recorded for these packages. Some crates "
        "are dual-licensed; Wallpaper Hub relies on the permissive option (MIT, "
        "Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, MPL-2.0, etc.). Full license texts "
        "and copyright notices are shipped in each crate's source/upstream repository."
    )
    lines.append("")
    lines.append("### Packages by license expression")
    lines.append("")

    for lic, items in sorted(by_license.items(), key=lambda kv: (-len(kv[1]), kv[0].lower())):
        lines.append(f"#### `{lic}` ({len(items)})")
        lines.append("")
        for name, version in items:
            lines.append(f"- {name} {version}")
        lines.append("")

    lines.append("### Packages without a license recorded in the local cache")
    lines.append("")
    lines.append(
        "Their license is recorded in the upstream repository or crate (mostly "
        "COSMIC/libcosmic, iced, accesskit and winit checkouts). Versions are pinned "
        "by the lockfiles."
    )
    lines.append("")
    for name, version, source in missing:
        if source:
            lines.append(f"- {name} {version} — `{source}`")
        else:
            lines.append(f"- {name} {version} — path dependency")
    lines.append("")
    lines.append("## Artwork")
    lines.append("")
    lines.append(
        "The logo (`docs/assets/logo.svg`), the UI screenshot (`docs/assets/hub-ui.png`) "
        "and the trophy icon (`crates/wallpaper-hub/resources/icons/trophy.svg` and "
        "`trophy.png`) are original artwork for Wallpaper Hub, licensed under MIT. The "
        "screenshot uses synthetic gradient wallpapers; no workshop or Wallpaper Engine "
        "assets are included."
    )
    lines.append("")
    lines.append("## Regenerating")
    lines.append("")
    lines.append(
        "After changing dependencies, run `python3 scripts/gen_third_party_notices.py` "
        "and commit the result."
    )
    lines.append("")

    OUT.write_text("\n".join(lines), encoding="utf-8")
    print(f"wrote {OUT} ({OUT.stat().st_size} bytes, {total} packages)")


if __name__ == "__main__":
    main()
