---
title: Documentation conventions
description: How to find, write, and check the developer documentation atoms under docs/. Read before starting a task or editing documentation.
tags: [docs]
---

## Rule

Keep engineering knowledge in `docs/` as atoms. An atom answers one enduring
question that the code alone cannot explain. Its directory tells readers what
kind of answer to expect.

| Directory | What it explains |
| --- | --- |
| `docs/conventions/` | A rule, where it applies, why it exists, and how to verify it |
| `docs/features/` | Observable behavior, the current model, and the invariants to preserve |

When adding a kind, list its directory here in backticks and add an outline to
the [template](../_template.md). The [checker](../../scripts/check-docs.py)
reads the allowed directories from this file.

Give each question one owner. Frontmatter holds a unique `title`, a
`description` that says what the atom covers and when to read it, and `tags`
from the [dictionary](../_tags.json). Use only these three fields and keep each
on one line. The title supplies the heading, so start sections at level two.
Link to the file or symbol that defines a value, shortcut, or path, and explain
its purpose and consequences. An atom keeps no separate list of the files it
covers. Describe a part that is agreed but missing under `## Not built yet`
before the first other section, and remove it as the work lands.

Keep onboarding in the [README](../../README.md), the instructions that every
task needs in [AGENTS.md](../../AGENTS.md), and decision history in Git. The
user guide in `help/` ships inside the application and stays outside this
collection.

## Finding and maintaining atoms

Run the checker from the repository root inside `nix develop`, which provides
Python and PyYAML.

```sh
python3 scripts/check-docs.py search . --tags
python3 scripts/check-docs.py search . --tag icons --tag packaging
```

The first command lists every tag with its meaning and atom count. Pick the few
tags that name what the task changes and repeat `--tag` for each. Atoms that
match more tags come first, and atoms with fewer tags of their own win ties. An
atom that matches only one of several tags shows its title alone. Search by
that tag to read its description. Omit the flags to list every atom. Read each
atom whose description fits the task and follow its links. The
[topic index](../README.md) shows the same grouping for browsing.

Update an atom in the change that alters its rule or invariant. For a new
topic, copy the template to a kebab-case filename in the directory for its
kind, keep the matching outline, and remove the prompts. Tag an atom for the
work that needs it, not for every area it mentions. Add a dictionary entry
together with its first use. Split an atom by question before it reaches the
body size limit that the checker defines. Repair incoming links after moving or
splitting an atom.

## Rationale

A fresh checkout must explain its own rules before anyone runs the application.
Tags let a task find a rule without knowing its filename. One owner per
question prevents two answers from drifting apart, and values that stay in code
cannot contradict the documentation.

## Verification

```sh
python3 scripts/check-docs.py generate .
python3 scripts/check-docs.py check .
```

`generate` rewrites the topic index and the [Obsidian views](../docs.base) from
frontmatter. Commit both with the change. `check` validates the frontmatter
fields, known and used tags, unique titles and headings, body length, and the
documented layout, and it fails on a stale index. It also resolves local link
targets and anchors in `docs/`, the README, and AGENTS.md. Each passing check
prints a line ending in `OK`. During review, confirm that each atom answers one
question and that the checks it names exist.
