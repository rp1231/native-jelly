#!/usr/bin/env python3
"""The origin-render gate: a request URL is rendered by `Origin::url_for`, never by hand.

A server can be mounted under a path (AIOStreams serves its Jellyfin API at `/jellyfin`;
`GLOSSARY.md`: *Mount*). `Origin::base()` deliberately never carries that mount — it is the dial
authority, the TLS name source and the cache and persistence key — so a URL written as
`format!("{}{}", origin.base(), path)` silently drops it, and a mounted server then answers that
request from the wrong place. That is the failure the fork's subpath support was written to fix,
and three hand-written renders had already drifted apart before `Origin::url_for` /
`Origin::target_for` (rust-modules/net/src/net/origin.rs) became the one place a request URL is
rendered. This gate keeps it the one place.

It fails when a `format!` call outside origin.rs fills a placeholder with an expression ending in
`.base()` and the format string continues straight into a path (`/`) or another placeholder
(`{`). An origin written ALONE — `format!("origin:{}", o.base())` as a cache key,
`format!("{} refused", o.base())` in a message — is identity, not a request, and passes.

    ci/check-origin-render.py              check the tree (what `make check-python` runs)
    ci/check-origin-render.py --selftest   the matcher against synthetic sources

ci/allow/origin-render.txt may name a file that still holds hand renders, as `path<TAB>count`. It
only shrinks: a file with more than its count fails as a new render, and one with fewer fails as a
stale entry until the count is lowered. It is empty, and a new render is fixed by calling
`url_for` — not by adding a line there.

Honest limits. Only `format!` is read (not `write!`, `concat!`, `+` or `push_str`), and only when
its format string is a plain or raw string literal. An argument is matched by its text, so
`let b = o.base(); format!("{}{}", b, p)` is not seen. Comments are skipped; string contents are
kept, since the format string is what is graded.
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUST = ROOT / "rust-modules"
ALLOW = ROOT / "ci" / "allow" / "origin-render.txt"
# The one file allowed to put `base()` in front of a path: it defines `url_for`.
HOME = Path("rust-modules/net/src/net/origin.rs")

_BASE_ARG = re.compile(r"\.base\(\)\s*$")


def mask_comments(src: str) -> str:
    """`src` with every `//` and `/* */` comment blanked (newlines kept, so line numbers hold).
    String, raw-string and char literals are kept verbatim; a lifetime is not a char literal."""
    out = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j == -1 else j
            out.append(" " * (j - i))
            i = j
        elif src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            out.append("".join(ch if ch == "\n" else " " for ch in src[i:j]))
            i = j
        else:
            j = literal_end(src, i)
            if j is not None:
                out.append(src[i:j])
                i = j
            else:
                out.append(c)
                i += 1
    return "".join(out)


_RAW = re.compile(r"b?r(#*)\"")
_CHAR = re.compile(r"b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^\\'\n])'")


def literal_end(src: str, i: int) -> int | None:
    """The index just past the string, raw-string or char literal starting at `i`, else None."""
    if i > 0 and (src[i - 1].isalnum() or src[i - 1] == "_"):
        return None  # inside an identifier: `br` in `abr"` is not a prefix
    m = _RAW.match(src, i)
    if m:
        close = '"' + m.group(1)
        j = src.find(close, m.end())
        return len(src) if j == -1 else j + len(close)
    start = i + 1 if src.startswith('b"', i) else i
    if src.startswith('"', start):
        j = start + 1
        while j < len(src):
            if src[j] == "\\":
                j += 2
            elif src[j] == '"':
                return j + 1
            else:
                j += 1
        return len(src)
    m = _CHAR.match(src, i)
    return m.end() if m else None


def call_body(src: str, open_paren: int) -> tuple[str, int] | None:
    """The text between `src[open_paren]` == '(' and its matching ')', and the index past it."""
    depth, j = 0, open_paren
    while j < len(src):
        end = literal_end(src, j)
        if end is not None:
            j = end
            continue
        ch = src[j]
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
            if depth == 0:
                return src[open_paren + 1:j], j + 1
        j += 1
    return None


def split_args(body: str) -> list[str]:
    """`body` split at its top-level commas."""
    args, depth, j, start = [], 0, 0, 0
    while j < len(body):
        end = literal_end(body, j)
        if end is not None:
            j = end
            continue
        ch = body[j]
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
        elif ch == "," and depth == 0:
            args.append(body[start:j])
            start = j + 1
        j += 1
    tail = body[start:]
    if tail.strip():
        args.append(tail)
    return [a.strip() for a in args]


def literal_text(arg: str) -> str | None:
    """The contents of a plain or raw string literal, else None (a `concat!`, a `const`...)."""
    m = re.fullmatch(r'"((?:[^"\\]|\\.)*)"', arg, re.S)
    if m:
        return m.group(1)
    m = re.fullmatch(r'r(#*)"(.*)"\1', arg, re.S)
    return m.group(2) if m else None


def placeholders(fmt: str):
    """Yield (argument index or None for a named one, index just past the closing brace)."""
    implicit, j = 0, 0
    while j < len(fmt):
        if fmt.startswith("{{", j) or fmt.startswith("}}", j):
            j += 2
            continue
        if fmt[j] != "{":
            j += 1
            continue
        close = fmt.find("}", j)
        if close == -1:
            return
        spec = fmt[j + 1:close].split(":", 1)[0].strip()
        if spec == "":
            yield implicit, close + 1
            implicit += 1
        elif spec.isdigit():
            yield int(spec), close + 1
        else:
            yield None, close + 1
        j = close + 1


def hand_renders(src: str) -> list[tuple[int, str]]:
    """(line, call text) of every `format!` in `src` that writes `.base()` straight into a path."""
    masked = mask_comments(src)
    found = []
    for m in re.finditer(r"\bformat!\s*\(", masked):
        got = call_body(masked, m.end() - 1)
        if got is None:
            continue
        args = split_args(got[0])
        fmt = literal_text(args[0]) if args else None
        if fmt is None:
            continue
        values = args[1:]
        for index, after in placeholders(fmt):
            if index is None or index >= len(values) or not _BASE_ARG.search(values[index]):
                continue
            if after < len(fmt) and fmt[after] in "/{":
                line = masked.count("\n", 0, m.start()) + 1
                found.append((line, " ".join(masked[m.start():got[1]].split())))
                break
    return found


def scan(root: Path) -> dict[str, list[tuple[int, str]]]:
    hits: dict[str, list[tuple[int, str]]] = {}
    for path in sorted((root / "rust-modules").rglob("*.rs")):
        rel = path.relative_to(root)
        if rel == HOME or "target" in rel.parts:
            continue
        found = hand_renders(path.read_text(encoding="utf-8", errors="replace"))
        if found:
            hits[rel.as_posix()] = found
    return hits


def read_allowlist(path: Path) -> dict[str, int]:
    allow = {}
    if not path.exists():
        return allow
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        file, _, count = line.partition("\t")
        allow[file.strip()] = int(count)
    return allow


def check(root: Path, allow_path: Path) -> int:
    hits = scan(root)
    allow = read_allowlist(allow_path)
    errors = []
    for file, found in sorted(hits.items()):
        if len(found) > allow.get(file, 0):
            for line, call in found:
                errors.append(f"{file}:{line}: a request URL rendered by hand — use Origin::url_for "
                              f"(or target_for on a plaintext arm), which keeps the server's mount: {call}")
    for file, count in sorted(allow.items()):
        if len(hits.get(file, [])) < count:
            errors.append(f"stale entry in {allow_path.relative_to(root).as_posix()}: {file} allows "
                          f"{count}, it holds {len(hits.get(file, []))} — lower the count (the list only shrinks)")
    for e in errors:
        print(f"check-origin-render: {e}", file=sys.stderr)
    if not errors:
        total = sum(len(v) for v in hits.values())
        print(f"check-origin-render: ok ({total} allowed hand render(s))")
    return 1 if errors else 0


def selftest() -> int:
    bad = {
        "two placeholders": 'let u = format!("{}{}", origin.base(), path);',
        "a literal path": 'let u = format!("{}/identity", self.cfg.origin.base());',
        "multi-line, borrowed": 'let u = format!(\n    "{}{}",\n    &self.origin.base(),\n    self.path,\n);',
        "explicit index": 'let u = format!("{1}{0}", path, o.base());',
        "then a named placeholder": 'let u = format!("{}{path}", o.base());',
        "raw literal": 'let u = format!(r"{}{}", o.base(), p);',
    }
    good = {
        "url_for": "let u = origin.url_for(path);",
        "identity key": 'let k = format!("origin:{}", client.origin().base());',
        "base at the end": 'log(&format!("refused {}", o.base()));',
        "base then text": 'log(&format!("{} refused", o.base()));',
        "not base": 'let u = format!("{}{}", o.authority(), p);',
        "a base-like name": 'let u = format!("{}{}", o.database(), p);',
        "in a comment": '// let u = format!("{}{}", o.base(), p);',
        "in a block comment": '/* format!("{}{}", o.base(), p) */',
        "escaped braces": 'let s = format!("{{}}{}", o.base());',
        "url in a string": 'let s = format!("{}://{}", scheme, host);',
        "lifetime nearby": "fn f<'a>(o: &'a Origin) -> String { format!(\"{}?\", o.base()) }",
    }
    failures = []
    for name, src in bad.items():
        if len(hand_renders(src)) != 1:
            failures.append(f"missed: {name}: {src!r}")
    for name, src in good.items():
        if hand_renders(src):
            failures.append(f"false positive: {name}: {src!r}")
    if hand_renders('format!("{}{}", a.base(), b);\nformat!("{}{}", c.base(), d);') != [
        (1, 'format!("{}{}", a.base(), b)'), (2, 'format!("{}{}", c.base(), d)')
    ]:
        failures.append("line numbers or call text are wrong")
    for f in failures:
        print(f"check-origin-render --selftest: {f}", file=sys.stderr)
    if not failures:
        print(f"check-origin-render --selftest: ok ({len(bad) + len(good) + 1} cases)")
    return 1 if failures else 0


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--selftest", action="store_true", help="grade the matcher on synthetic sources")
    parser.add_argument("--allow", type=Path, default=ALLOW)
    args = parser.parse_args(argv)
    return selftest() if args.selftest else check(ROOT, args.allow)


if __name__ == "__main__":
    sys.exit(main())
