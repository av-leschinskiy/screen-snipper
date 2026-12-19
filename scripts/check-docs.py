"""Search, index and validate documentation atoms with Python 3.10+ and PyYAML."""

import argparse
import json
import re
import sys
import unicodedata
from collections import Counter
from pathlib import Path
from typing import NamedTuple
from urllib.parse import unquote

try:
    import yaml
except ImportError:
    sys.exit(
        "PyYAML is required. Run this command in the project development environment."
    )

FIELDS = {"title", "description", "tags"}
MAX_BODY_LENGTH = 10_000
FENCE = re.compile(r"^ {0,3}(`{3,}|~{3,})")


def strip_fences(lines, *, errors=None, source=None):
    """Return numbered lines, skipping the contents of code blocks."""
    fence = None
    for number, line in enumerate(lines, 1):
        match = FENCE.match(line)
        if fence:
            if (
                match
                and match.group(1)[0] == fence[0]
                and len(match.group(1)) >= len(fence)
                and not line[match.end() :].strip()
            ):
                fence = None
            continue
        if match:
            fence = match.group(1)
            start = number
            continue
        yield number, line
    if fence and errors is not None:
        errors.append(f"{source}:{start}: unclosed code fence")


def split_frontmatter(text):
    """Return the frontmatter lines, the first body line number, and the body lines, or None."""
    lines = text.split("\n")
    if lines[0] != "---":
        return None
    try:
        end = lines.index("---", 1)
    except ValueError:
        return None
    return lines[1:end], end + 2, lines[end + 1 :]


class Atom(NamedTuple):
    path: Path
    title: str
    description: str
    tags: list[str]


def read_atom(path, rel, tags, *, template=False):
    errors = []
    parts = split_frontmatter(path.read_text())
    if parts is None:
        return None, [f"{rel}:1: missing frontmatter (--- … ---)"]
    front_lines, body_start, body = parts
    keys = set()
    for number, line in enumerate(front_lines, 2):
        if not line.strip():
            continue
        # YAML and Obsidian both read single-line values in this block.
        if not re.fullmatch(r"[a-z]+: \S.*", line):
            errors.append(
                f"{rel}:{number}: expected a single-line frontmatter key and value: {line!r}"
            )
        else:
            key = line.split(":", 1)[0]
            if key in keys:
                errors.append(f"{rel}:{number}: duplicate field {key!r}")
            keys.add(key)
    try:
        front = yaml.safe_load("\n".join(front_lines))
    except yaml.YAMLError as error:
        return None, [
            *errors,
            f"{rel}: invalid YAML frontmatter: {error}".replace("\n", " "),
        ]
    if not isinstance(front, dict):
        return None, [*errors, f"{rel}: frontmatter must be a mapping"]
    if extra := front.keys() - FIELDS:
        errors.append(
            f"{rel}: unexpected frontmatter fields {sorted(extra, key=str)}. Allowed fields are {sorted(FIELDS)}."
        )
    for field in ("title", "description"):
        value = front.get(field)
        if not isinstance(value, str) or not value.strip():
            errors.append(f"{rel}: missing nonempty field {field}")
    if front.get("title") and front.get("title") == front.get("description"):
        errors.append(f"{rel}: description duplicates title")
    labels = front.get("tags")
    if not isinstance(labels, list) or not all(isinstance(v, str) for v in labels):
        errors.append(f"{rel}: tags must be a list of strings")
    elif not labels and not template:
        errors.append(f"{rel}: at least one tag is required")
    else:
        for tag in labels:
            if tag not in tags:
                errors.append(f"{rel}: tag {tag!r} is absent from docs/_tags.json")
        if len(set(labels)) != len(labels):
            errors.append(f"{rel}: tag is duplicated")
    if not "\n".join(body).strip():
        errors.append(f"{rel}: empty body")
    if len("\n".join(body)) > MAX_BODY_LENGTH:
        errors.append(f"{rel}: atom is too long. Split it by topic.")
    headings = set()
    for number, line in strip_fences(body):
        if heading := HEADING.match(line):
            name = heading_text(heading[2])
            if name in headings:
                errors.append(
                    f"{rel}:{body_start + number - 1}: duplicate heading {name!r}"
                )
            headings.add(name)
            if heading[1] == "#" or name == front.get("title"):
                errors.append(
                    f"{rel}:{body_start + number - 1}: use the title field for the atom title"
                )
    if errors:
        return None, errors
    return Atom(rel, front["title"], front["description"], labels), []


# See docs/conventions/documentation.md for the allowed directories and root files.
ROOT_DOCS = {"_template.md", "README.md"}
NORMS = "docs/conventions/documentation.md"


def documented_dirs(root):
    norms = (root / NORMS).read_text()
    return set(re.findall(r"`docs/([a-z0-9-]+)/`", norms))


def check_layout(files, docs, root):
    errors = []
    directories = documented_dirs(root)
    for path in files:
        parts = path.relative_to(docs).parts
        if len(parts) == 1 and parts[0] not in ROOT_DOCS:
            errors.append(
                f"{path.relative_to(root)}: move the document out of docs/ and into the directory for its type ({NORMS})"
            )
        elif len(parts) > 1 and parts[0] not in directories:
            errors.append(
                f"{path.relative_to(root)}: docs/{parts[0]}/ is outside the documented layout ({NORMS})"
            )
    return errors


def collection(root, tags):
    docs = root / "docs"
    files = sorted(docs.rglob("*.md"))
    errors = check_layout(files, docs, root)
    if not (docs / "_template.md").is_file():
        errors.append("docs/_template.md: missing atom template")
    records = []
    titles = {}
    for path in files:
        if path == docs / "README.md":
            continue
        template = path == docs / "_template.md"
        atom, issues = read_atom(path, path.relative_to(root), tags, template=template)
        errors.extend(issues)
        if not atom or template:
            continue
        if atom.title in titles:
            errors.append(f"{atom.path}: title is already used in {titles[atom.title]}")
        titles[atom.title] = atom.path
        records.append(atom)
    used = {tag for atom in records for tag in atom.tags}
    for tag in sorted(tags.keys() - used):
        errors.append(f"docs/_tags.json: tag {tag!r} is unused")
    return records, errors


def dictionary(root):
    tags = json.loads((root / "docs/_tags.json").read_text())
    if (
        not isinstance(tags, dict)
        or not tags
        or not all(
            re.fullmatch("[a-z0-9][a-z0-9-]*", k) and isinstance(v, str) and v.strip()
            for k, v in tags.items()
        )
    ):
        raise ValueError(
            "docs/_tags.json must map lowercase tag names to nonempty descriptions"
        )
    return tags


def atoms(root):
    docs = root / "docs"
    tags = dictionary(root)
    records, errors = collection(root, tags)
    for name, content in navigation(tags, records).items():
        path = docs / name
        if not path.exists() or path.read_text() != content:
            errors.append(
                f"{path}: generated output is stale. Run python3 scripts/check-docs.py generate ."
            )
    return errors, f"docs-atoms: {len(records)} atoms"


# --- links ---------------------------------------------------------------

LINK_SOURCES = [
    "docs/**/*.md",
    ".agents/skills/**/*.md",
    "README.md",
    "AGENTS.md",
]
INLINE_CODE = re.compile(r"(`+)(?:(?!\1).)+?\1")
INLINE_LINK = re.compile(
    r"!?\[(?:[^\[\]]|\[[^\[\]]*\])*\]\(\s*(<[^>]*>|[^)\s]+)(?:\s+(?:\"[^\"]*\"|'[^']*'))?\s*\)"
)
REFERENCE = re.compile(r"^ {0,3}\[[^\]]+\]:\s*(<[^>]*>|\S+)")
SCHEME = re.compile(r"^(?:[a-zA-Z][a-zA-Z0-9+.-]*:|//)")
HEADING = re.compile(r"^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$")
HTML_ANCHOR = re.compile(r"<a\s[^>]*(?:name|id)=[\"']([^\"']+)[\"']", re.IGNORECASE)


def heading_text(raw):
    """Return the text a renderer sees after stripping link, code, and HTML markup."""
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", raw)
    text = re.sub(r"<[^>]+>", "", text)
    return text.replace("`", "").replace("*", "")


def slug_github(text):
    # github-slugger lowercases headings and keeps letters from any alphabet,
    # digits, marks, underscores, hyphens, and spaces. Each space becomes a hyphen.
    kept = "".join(
        ch for ch in text.lower() if ch in "_- " or unicodedata.category(ch)[0] in "LNM"
    )
    return kept.replace(" ", "-")


_anchor_cache = {}


def anchors_of(path):
    if path not in _anchor_cache:
        result = set()
        seen = {}
        parts = split_frontmatter(path.read_text())
        lines = parts[2] if parts else path.read_text().split("\n")
        for _, line in strip_fences(lines):
            result.update(HTML_ANCHOR.findall(line))
            match = HEADING.match(line)
            if not match:
                continue
            text = heading_text(match.group(2))
            # Explicit anchors written as {#id} also count.
            if explicit := re.search(r"\{#([^}]+)\}\s*$", text):
                result.add(explicit.group(1))
            slug = slug_github(text)
            count = seen.get(slug, 0)
            seen[slug] = count + 1
            result.add(slug if count == 0 else f"{slug}-{count}")
        _anchor_cache[path] = result
    return _anchor_cache[path]


def link_targets(lines, rel, errors):
    for number, line in strip_fences(
        lines, source=rel, errors=errors if rel.suffix == ".md" else None
    ):
        if match := REFERENCE.match(line):
            yield number, match.group(1)
            continue
        for match in INLINE_LINK.finditer(INLINE_CODE.sub("", line)):
            yield number, match.group(1)


def check_links_in(path, rel, root):
    errors = []
    for number, raw in link_targets(path.read_text().split("\n"), rel, errors):
        target = raw.removeprefix("<").removesuffix(">")
        if not target or SCHEME.match(target):
            continue
        where = f"{rel}:{number}"
        file_part, _, anchor = target.partition("#")
        file_part = unquote(file_part)
        if file_part:
            base = root if file_part.startswith("/") else path.parent
            resolved = (base / file_part.lstrip("/")).resolve()
            if not resolved.is_relative_to(root):
                errors.append(f"{where}: link {target!r} points outside the repository")
                continue
            if not resolved.exists():
                errors.append(f"{where}: link {target!r} points to a missing file")
                continue
        else:
            resolved = path
        if (
            anchor
            and resolved.is_file()
            and resolved.suffix == ".md"
            and unquote(anchor) not in anchors_of(resolved)
        ):
            errors.append(
                f"{where}: link {target!r} points to a missing heading anchor #{anchor} in {resolved.relative_to(root)}"
            )
    return errors


def links(root):
    files = sorted(
        {p for pattern in LINK_SOURCES for p in root.glob(pattern) if p.is_file()}
    )
    if not files:
        raise ValueError("No documents found. Check the project root.")
    errors = [
        e for path in files for e in check_links_in(path, path.relative_to(root), root)
    ]
    return errors, f"doc-links: {len(files)} files"


GENERATED = "<!-- Generated from atoms and the tag dictionary by python3 scripts/check-docs.py generate . -->"


def navigation(tags, records):
    lines = [
        "# Documentation by topic",
        "",
        GENERATED,
        "",
        "List topics and search from the repository root.",
        "",
        "```bash",
        "python3 scripts/check-docs.py search . --tags",
        f"python3 scripts/check-docs.py search . --tag {'docs' if 'docs' in tags else min(tags)}",
        "```",
        "",
        "Repeat `--tag` to rank by matching topics. Omit the flags to list all articles.",
        "For tag selection and maintenance, see the [documentation conventions](conventions/documentation.md).",
    ]
    for tag, meaning in sorted(tags.items()):
        lines.extend(["", f"## {tag}", "", meaning, ""])
        for atom in sorted(
            (atom for atom in records if tag in atom.tags), key=lambda atom: atom.title
        ):
            label = atom.title.replace("[", r"\[").replace("]", r"\]")
            lines.append(f"- [{label}]({atom.path.relative_to('docs').as_posix()})")
    index = "\n".join(lines) + "\n"
    base = {
        "filters": {
            "and": [
                'file.inFolder("docs")',
                'file.ext == "md"',
                'file.path != "docs/_template.md"',
                'file.path != "docs/README.md"',
            ]
        },
        "views": [
            {
                "type": "table",
                "name": tag,
                "filters": f'file.hasTag("{tag}")',
                "order": ["file.name", "description"],
            }
            for tag in sorted(tags)
        ],
    }
    return {
        "README.md": index,
        "docs.base": yaml.safe_dump(base, allow_unicode=True, sort_keys=False),
    }


def search_options(parser):
    group = parser.add_mutually_exclusive_group()
    group.add_argument(
        "--tag",
        action="append",
        default=[],
        help="topic tag. Repeat the option to search for multiple tags",
    )
    group.add_argument(
        "--tags", action="store_true", help="show each tag and its atom count"
    )


def search(root, args, parser):
    known = dictionary(root)
    requested = set(args.tag)
    if unknown := requested - known.keys():
        parser.error(f"unknown tags: {sorted(unknown)}")
    records, errors = collection(root, known)
    if errors:
        raise ValueError("\n".join(errors))
    if args.tags:
        counts = Counter(tag for atom in records for tag in atom.tags)
        for tag, meaning in sorted(known.items()):
            print(f"{tag} ({counts[tag]}) — {meaning}")
        return
    matches = sorted(
        ((len(requested.intersection(atom.tags)), atom) for atom in records),
        key=lambda item: (-item[0], len(item[1].tags), item[1].path),
    )
    previous_count = None
    for count, atom in matches:
        if requested and not count:
            continue
        if len(requested) > 1 and count != previous_count:
            print(f"Matched {count} of {len(requested)} tags")
            previous_count = count
        short = len(requested) > 1 and count == 1
        detail = "" if short else f" — {atom.description}"
        print(f"{atom.path} — {atom.title}{detail}")


def generate(root):
    tags = dictionary(root)
    records, errors = collection(root, tags)
    if errors:
        raise ValueError("\n".join(errors))
    outputs = navigation(tags, records)
    if (root / "docs").is_symlink():
        raise ValueError(
            "Refusing to generate navigation in a symlinked docs/ directory"
        )
    for name in outputs:
        path = root / "docs" / name
        if path.is_symlink():
            raise ValueError(f"Refusing to replace symlink {path}")
        if name == "README.md" and path.exists() and GENERATED not in path.read_text():
            raise ValueError(
                f"Preserve handwritten notes in {path} before generating the index"
            )
    for name, content in outputs.items():
        (root / "docs" / name).write_text(content)


def main():
    parser = argparse.ArgumentParser(
        description=__doc__,
        epilog="Example: python3 scripts/check-docs.py search . --tag docs",
    )
    commands = parser.add_subparsers(dest="mode", required=True)
    for mode, help_text in {
        "search": "list or search articles",
        "generate": "regenerate docs/README.md and docs/docs.base",
        "atoms": "check articles and generated navigation",
        "links": "check local Markdown targets and anchors",
        "check": "run both atom and link checks",
    }.items():
        command = commands.add_parser(mode, help=help_text)
        command.add_argument("root", type=Path, help="repository root")
        if mode == "search":
            search_options(command)
    args = parser.parse_args()
    root = args.root.resolve()
    try:
        if args.mode == "generate":
            generate(root)
        elif args.mode == "search":
            search(root, args, parser)
        else:
            failed = False
            for name, check in (("atoms", atoms), ("links", links)):
                if args.mode in (name, "check"):
                    errors, summary = check(root)
                    for error in errors:
                        print(error, file=sys.stderr)
                    failed |= bool(errors)
                    if not errors:
                        print(f"{summary} — OK")
            if failed:
                sys.exit(1)
    except (OSError, ValueError) as error:
        sys.exit(str(error))


if __name__ == "__main__":
    main()
