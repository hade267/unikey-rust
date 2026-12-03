"""Regenerate immutable Rust lookup tables from the bundled x-unikey source."""
import argparse
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "x-unikey-1.0.4/src/vnconv/data.cpp"
OUTPUT = ROOT / "rust/encoding/src/tables.rs"
COUNT = 213
TOKEN = re.compile(r"'(?:\\.|[^'\\])'|0[xX][0-9a-fA-F]+|[0-9]+")


def read_arrays():
    source = re.sub(r"/\*.*?\*/|//[^\n]*", "", SOURCE.read_text(encoding="latin-1"), flags=re.S)
    yield "// Derived from x-unikey 1.0.4 src/vnconv/data.cpp."
    yield "// Copyright (C) 1998-2004 Pham Kim Long and the UniKey project."
    yield "// See the original source and COPYING for license terms."
    yield "// Regenerate with rust/tools/import_tables.py."
    yield ""
    groups = [
        ("SingleByteTables", ["TCVN3", "VPS", "VISCII", "BKHCM1", "VIETWARE_F", "ISC"], "u16", 2),
        ("DoubleByteTables", ["VNI_WIN", "BKHCM2", "VIETWARE_X", "VNI_MAC"], "u16", 4),
        ("UnicodeTable", ["UNICODE"], "u16", 4),
        ("UnicodeComposite", ["COMPOSITE"], "u32", 8),
        ("VIQRTable", ["VIQR"], "u32", 6),
        ("WinCP1258", ["CP1258"], "u16", 4),
        ("WinCP1258Pre", ["CP1258_PRE"], "u16", 4),
        ("StdVnRootChar", ["ROOT"], "usize", 2),
    ]
    for source_name, names, typ, digits in groups:
        body = re.search(rf"\b{source_name}\s*(?:\[[^\]]*\])+\s*=\s*\{{(.*?)\}};", source, re.S)[1]
        tokens = TOKEN.findall(body)
        if len(tokens) != len(names) * COUNT:
            raise ValueError(f"unexpected token count for {source_name}: {len(tokens)}")
        for row, name in enumerate(names):
            values = []
            for token in tokens[row * COUNT:(row + 1) * COUNT]:
                if token.startswith("'"):
                    code = token[1:-1]
                    if len(code) > 1:
                        code = bytes(code, "latin-1").decode("unicode_escape")
                    values.append(ord(code))
                else:
                    values.append(int(token, 0))
            if len(values) != COUNT:
                raise ValueError(f"unexpected length for {name}: {len(values)}")
            yield "#[rustfmt::skip]"
            yield f"pub(crate) const {name}: [{typ}; {COUNT}] = ["
            for index in range(0, COUNT, 10):
                yield "    " + "".join(f"0x{v:0{digits}x}, " for v in values[index:index + 10]).rstrip()
            yield "];"
            yield ""


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    generated = "\n".join(read_arrays())
    if args.check:
        if OUTPUT.read_text(encoding="utf-8") != generated:
            raise SystemExit("generated Rust tables differ from source")
    else:
        OUTPUT.write_text(generated, encoding="utf-8")


if __name__ == "__main__":
    main()
