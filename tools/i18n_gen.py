#!/usr/bin/env python3
"""Convert Mages composeResources Android strings.xml files to repame-l10n RON catalogs.

Usage: i18n_gen.py /path/to/composeResources [--out l10n]

Handles <string>, <plurals> and <string-array>. Android positional specifiers
(%1$s, %2$d) become repame-l10n positional placeholders ({0}, {1}), %% becomes
a literal %, literal \\n sequences become real newlines, and Android's \'
apostrophe escape is undone. XML entities are unescaped by the parser.

String arrays are emitted as numbered keys: `name.0`, `name.1`, ...
"""

import argparse
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

CATEGORIES = ["zero", "one", "two", "few", "many", "other"]

PLACEHOLDER = re.compile(r"%([0-9]+)\$[a-z]")


def android_locale(values_dir: Path) -> str:
    name = values_dir.name
    if name == "values":
        return "en"
    assert name.startswith("values-"), name
    return name[len("values-") :].replace("-r", "-")


def normalize_text(text: str) -> str:
    text = text.replace("\\'", "'")
    text = text.replace("\\n", "\n")
    text = PLACEHOLDER.sub(lambda m: "{%d}" % (int(m.group(1)) - 1), text)
    text = text.replace("%%", "%")
    text = re.sub(r"\s*\n\s*", " ", text).strip()
    return text


def ron_escape(text: str) -> str:
    out = []
    for ch in text:
        if ch == "\\":
            out.append("\\\\")
        elif ch == '"':
            out.append('\\"')
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\t":
            out.append("\\t")
        else:
            out.append(ch)
    return "".join(out)


def convert(path: Path) -> dict:
    root = ET.parse(path).getroot()
    messages: dict[str, str] = {}
    plurals: dict[str, dict[str, str]] = {}

    for el in root:
        if el.tag == "string":
            name = el.get("name")
            if not name:
                continue
            messages[name] = normalize_text("".join(el.itertext()))
        elif el.tag == "string-array":
            name = el.get("name")
            if not name:
                continue
            for i, item in enumerate(el.findall("item")):
                messages[f"{name}.{i}"] = normalize_text("".join(item.itertext()))
        elif el.tag == "plurals":
            name = el.get("name")
            if not name:
                continue
            forms = {}
            for item in el.findall("item"):
                quantity = (item.get("quantity") or "").lower()
                if quantity not in CATEGORIES:
                    print(f"warning: {path}: plurals {name!r} has unknown quantity {quantity!r}", file=sys.stderr)
                    continue
                forms[quantity] = normalize_text("".join(item.itertext()))
            if "other" not in forms:
                print(f"warning: {path}: plurals {name!r} has no 'other' form", file=sys.stderr)
            plurals[name] = forms
    return {"messages": messages, "plurals": plurals}


def emit(locale: str, data: dict, out_dir: Path) -> Path:
    out = []
    out.append("(")
    out.append(f'    locale: "{ron_escape(locale)}",')
    out.append("    messages: {")
    for key in sorted(data["messages"]):
        out.append(f'        "{ron_escape(key)}": "{ron_escape(data["messages"][key])}",')
    out.append("    },")
    out.append("    plurals: {")
    for key in sorted(data["plurals"]):
        out.append(f'        "{ron_escape(key)}": {{')
        for quantity in CATEGORIES:
            if quantity in data["plurals"][key]:
                out.append(f'            "{quantity}": "{ron_escape(data["plurals"][key][quantity])}",')
        out.append("        },")
    out.append("    },")
    out.append(")")
    out.append("")
    dest = out_dir / f"{locale}.ron"
    dest.write_text("\n".join(out), encoding="utf-8")
    return dest


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("source", type=Path, help="path to composeResources directory")
    parser.add_argument("--out", type=Path, default=Path("l10n"))
    args = parser.parse_args()

    args.out.mkdir(parents=True, exist_ok=True)
    for values_dir in sorted(args.source.glob("values*")):
        strings = values_dir / "strings.xml"
        if not strings.is_file():
            print(f"skip {values_dir.name}: no strings.xml", file=sys.stderr)
            continue
        locale = android_locale(values_dir)
        data = convert(strings)
        dest = emit(locale, data, args.out)
        print(f"{dest}: {len(data['messages'])} messages, {len(data['plurals'])} plurals")


if __name__ == "__main__":
    main()
