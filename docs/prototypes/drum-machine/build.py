"""Puts the prototype together as one HTML file: python build.py [path to tern.wasm]

tern.wasm is what `cargo xtask web --pack` writes to target/web.
"""
import base64
import pathlib
import re
import sys

here = pathlib.Path(__file__).parent
repo = here.parents[2]
wasm = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else repo / "target/web/tern.wasm"


def read(name):
    return (here / name).read_text(encoding="utf-8")


page = read("page.html")
for mark, text in [
    ("/*STYLE*/", read("style.css")),
    ("/*ENGINE*/", read("engine.js")),
    ("/*APP*/", read("app.js")),
    ("/*WASM*/", base64.b64encode(wasm.read_bytes()).decode()),
]:
    assert page.count(mark) == 1, mark
    page = page.replace(mark, text)
assert not re.search(r"[A-Za-z]:\\Users", page), "a local path got in"
out = here.parent / "drum-machine.html"
out.write_text(page, encoding="utf-8", newline="\n")
print(out, f"{out.stat().st_size / 1e6:.1f} MB")
