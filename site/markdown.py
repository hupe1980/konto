"""Write llms.txt, llms-full.txt and a Markdown copy of every guide into site/static, for
agents and readers who want the text without the page. Standard library only; run from the repository root."""

import re
import tomllib
from pathlib import Path

SITE = Path(__file__).parent
DOCS = SITE / "content" / "docs"
OUT = SITE / "static"
CONFIG = tomllib.loads((SITE / "config.toml").read_text())


def split(path):
    text = path.read_text()
    _, front, body = text.split("+++", 2)
    return tomllib.loads(front), body.strip()


def plain_links(body):
    # Zola's internal links point at content files; the copies point at each other.
    body = re.sub(r"\(@/docs/([a-z0-9-]+)\.md(#[^)]*)?\)", lambda m: f"({m.group(1)}.md{m.group(2) or ''})", body)
    return re.sub(r"\(@/_index\.md(#[^)]*)?\)", lambda m: f"(../{m.group(1) or ''})", body)


def main():
    guides = []
    for path in sorted(DOCS.glob("*.md")):
        if path.name == "_index.md":
            continue
        front, body = split(path)
        copy = f"# {front['title']}\n\n> {front['description']}\n\n{plain_links(body)}\n"
        guides.append((front, path.stem, copy))
        (OUT / "docs").mkdir(parents=True, exist_ok=True)
        (OUT / "docs" / path.name).write_text(copy)

    topics = CONFIG["extra"]["doc_topics"]
    lines = [
        "# konto",
        "",
        f"> {CONFIG['description']}",
        "",
        "Every guide is also available as Markdown at the address below; all of them in one "
        "file: [llms-full.txt](llms-full.txt).",
        "",
    ]
    full = []
    for topic in topics:
        lines += [f"## {topic}", ""]
        for front, slug, copy in sorted((g for g in guides if g[0]["extra"]["topic"] == topic), key=lambda g: g[0]["weight"]):
            lines.append(f"- [{front['title']}](docs/{slug}.md): {front['description']}")
            full.append(copy)
        lines.append("")
    lines += ["## Optional", "", "- [OpenAPI document](openapi.json): every kontod route and its roles", ""]
    (OUT / "llms.txt").write_text("\n".join(lines))
    (OUT / "llms-full.txt").write_text("\n".join(full))


if __name__ == "__main__":
    main()
