"""Generate src/i18n/catalog.rs from HoverPeek resx files."""
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(r"F:\rust\HoverPeek\src\HoverPeek.Core\Localization")
OUT = Path(r"F:\rust\peek\src\i18n\catalog.rs")
LANGS = [
    ("zh-TW", ROOT / "Strings.resx"),
    ("zh-CN", ROOT / "Strings.zh-CN.resx"),
    ("en", ROOT / "Strings.en.resx"),
    ("ja", ROOT / "Strings.ja.resx"),
    ("ko", ROOT / "Strings.ko.resx"),
    ("ru", ROOT / "Strings.ru.resx"),
]


def esc(text: str) -> str:
    return (
        text.replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("\r", "")
        .replace("\n", "\\n")
        .replace("\t", "\\t")
    )


def load(path: Path) -> list[tuple[str, str]]:
    tree = ET.parse(path)
    items = []
    for data in tree.getroot().findall("data"):
        name = data.attrib.get("name")
        value = data.find("value")
        if not name or value is None or value.text is None:
            continue
        items.append((name, value.text))
    return items


def main() -> None:
    tables = [(code, load(path)) for code, path in LANGS]
    lines = [
        "// Generated from HoverPeek localization resources.",
        "pub fn lookup(lang: &str, key: &str) -> Option<&'static str> {",
        "    match lang {",
    ]
    for code, _ in tables:
        fn = code.replace("-", "_")
        lines.append(f'        "{code}" => {fn}(key),')
    lines += ["        _ => None,", "    }", "}"]
    for code, items in tables:
        fn = code.replace("-", "_")
        lines.append(f"fn {fn}(key: &str) -> Option<&'static str> {{")
        lines.append("    Some(match key {")
        for name, value in items:
            lines.append(f'        "{name}" => "{esc(value)}",')
        lines.append("        _ => return None,")
        lines.append("    })")
        lines.append("}")
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"wrote {OUT} ({OUT.stat().st_size} bytes, {len(lines)} lines)")


if __name__ == "__main__":
    main()
