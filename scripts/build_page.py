#!/usr/bin/env python3
"""Builds web/cardboard-maker.html, one page that works offline.

    python3 scripts/build_page.py           build
    python3 scripts/build_page.py --check   fail if the page is older than its sources
"""
import base64
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
WEB, OUT = ROOT / "web", ROOT / "web/cardboard-maker.html"
SAMPLES = ("vaisseau", "voiture", "renard")
LANGUAGES = ("en", "fr", "es", "pt", "de", "it", "ru", "zh", "ja", "ar")


def sources():
    found = [ROOT / "scripts/build_page.py", ROOT / "rust-toolchain.toml"]
    for d in ("web/src", "web/samples", "web/lang", "web/fonts", "crates/fm-papercraft/src", "crates/fm-papercraft-wasm/src"):
        found += (ROOT / d).iterdir()
    h = hashlib.sha256()
    for f in sorted(found, key=lambda f: f.relative_to(ROOT).as_posix()):
        h.update(f.relative_to(ROOT).as_posix().encode() + b"\0" + f.read_bytes().replace(b"\r\n", b"\n") + b"\0")
    return h.hexdigest()


def languages():
    """Every language has the words of English, with the same blanks to fill."""
    all_ = {l: json.loads((WEB / f"lang/{l}.json").read_text("utf-8")) for l in LANGUAGES}
    blanks = lambda v: sorted(re.findall(r"\{\w+\}", v)) if isinstance(v, str) else "plural" * ("other" in v)
    for l, words in all_.items():
        for k in all_["en"].keys() | words.keys():
            assert k in words and k in all_["en"] and blanks(words[k]) == blanks(all_["en"][k]), f"{l}.json: {k}"
    return all_


def build():
    env = dict(os.environ, RUSTFLAGS=f"--remap-path-prefix={ROOT}=. --remap-path-prefix={pathlib.Path.home()}=~")
    target = "wasm32-unknown-unknown"
    subprocess.run(["cargo", "build", "--locked", "--release", "--target", target, "-p", "fm-papercraft-wasm"], cwd=ROOT, env=env, check=True)
    wasm = (ROOT / f"target/{target}/release/fm_papercraft_wasm.wasm").read_bytes()
    b64 = lambda b: base64.b64encode(b).decode()
    read = lambda n: (WEB / "src" / n).read_text("utf-8")
    css = read("style.css")
    for f in ("stencil", "barlow-500", "barlow-700", "cyrillic"):
        css = css.replace("{{font:%s}}" % f, b64((WEB / f"fonts/{f}.woff2").read_bytes()))
    samples = {k: {"mesh": json.loads((WEB / f"samples/{k}.json").read_text())} for k in SAMPLES}
    page = read("index.html")
    for mark, text in (
        ("/*{{style.css}}*/", css),
        ("/*{{view3d.js}}*/", read("view3d.js")),
        ("/*{{app.js}}*/", read("app.js")),
        ("{{languages}}", json.dumps(languages(), ensure_ascii=False, separators=(",", ":"))),
        ("{{samples}}", json.dumps(samples, separators=(",", ":"))),
        ("{{wasm}}", b64(wasm)),
    ):
        assert page.count(mark) == 1, mark
        page = page.replace(mark, text)
    OUT.write_text(page + f"<!-- sources {sources()} -->\n", "utf-8")
    print(f"{OUT.relative_to(ROOT)}: {OUT.stat().st_size // 1024} KB")


if "--check" in sys.argv:
    if not OUT.exists() or f"<!-- sources {sources()} -->" not in OUT.read_text("utf-8"):
        sys.exit("web/cardboard-maker.html is stale: run python3 scripts/build_page.py")
else:
    build()
