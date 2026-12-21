#!/usr/bin/env python3
from __future__ import annotations

import argparse
import ast
import io
import os
import re
import sys
import tokenize
from pathlib import Path

EXCLUDED_DIRS = {
    ".git",
    ".horizon",
    "target",
    "node_modules",
    "__pycache__",
    "dist",
    ".pytest_cache",
}

TARGET_SUFFIXES = {".rs", ".py", ".sh"}


def iter_target_files(root: Path) -> list[Path]:
    files: list[Path] = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if d not in EXCLUDED_DIRS)
        base = Path(dirpath)
        for name in sorted(filenames):
            p = base / name
            if p.suffix in TARGET_SUFFIXES and p.is_file():
                files.append(p)
    return files


def _starts_raw_string(src: str, i: int) -> tuple[int, int] | None:
    n = len(src)
    j = i
    if src[j] in ("b", "c") and j + 1 < n and src[j + 1] == "r":
        j += 2
    elif src[j] == "r":
        j += 1
    else:
        return None
    if i > 0 and (src[i - 1].isalnum() or src[i - 1] == "_"):
        return None
    hashes = 0
    while j < n and src[j] == "#":
        hashes += 1
        j += 1
    if j < n and src[j] == '"':
        return j + 1, hashes
    return None


def _is_char_literal(src: str, i: int) -> int | None:
    n = len(src)
    if i + 2 >= n or src[i] != "'":
        return None
    j = i + 1
    if src[j] == "\\":
        j += 1
        if j >= n:
            return None
        if src[j] == "u" and j + 1 < n and src[j + 1] == "{":
            close = src.find("}", j + 2)
            if close == -1 or close + 1 >= n or src[close + 1] != "'":
                return None
            return close + 2
        if src[j] == "x":
            if j + 3 < n and src[j + 3] == "'":
                return j + 4
            return None
        j += 1
        if j < n and src[j] == "'":
            return j + 1
        return None
    if src[j] == "\n" or src[j] == "\r":
        return None
    if j + 1 < n and src[j + 1] == "'":
        return j + 2
    return None


def _collapse_blank_lines(text: str, removed_lines: set[int]) -> str:
    lines = text.splitlines(keepends=True)
    out: list[str] = []
    for idx, line in enumerate(lines, start=1):
        stripped = line.rstrip("\r\n")
        eol = line[len(stripped):]
        if idx in removed_lines and stripped.strip() == "":
            continue
        out.append(stripped.rstrip(" \t") + eol if idx in removed_lines else line)
    result = "".join(out)
    result = re.sub(r"\n{3,}", "\n\n", result)
    return result


def strip_rust(src: str) -> tuple[str, int]:
    out: list[str] = []
    i = 0
    n = len(src)
    line = 1
    removed_count = 0
    touched_lines: set[int] = set()

    while i < n:
        ch = src[i]

        raw = _starts_raw_string(src, i)
        if raw is not None:
            content_start, hashes = raw
            out.append(src[i:content_start])
            line += src[i:content_start].count("\n")
            end_delim = '"' + ("#" * hashes)
            end_pos = src.find(end_delim, content_start)
            if end_pos == -1:
                out.append(src[content_start:])
                break
            chunk = src[content_start:end_pos + len(end_delim)]
            out.append(chunk)
            line += chunk.count("\n")
            i = end_pos + len(end_delim)
            continue

        if ch == '"':
            j = i + 1
            while j < n:
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == '"':
                    j += 1
                    break
                j += 1
            chunk = src[i:j]
            out.append(chunk)
            line += chunk.count("\n")
            i = j
            continue

        if ch == "'":
            end_char = _is_char_literal(src, i)
            if end_char is not None:
                out.append(src[i:end_char])
                i = end_char
                continue
            out.append(ch)
            i += 1
            continue

        if ch == "/" and i + 1 < n and src[i + 1] == "/":
            removed_count += 1
            touched_lines.add(line)
            j = i + 2
            while j < n and src[j] != "\n":
                j += 1
            i = j
            continue

        if ch == "/" and i + 1 < n and src[i + 1] == "*":
            removed_count += 1
            depth = 1
            j = i + 2
            while j < n and depth > 0:
                if src[j] == "\n":
                    touched_lines.add(line)
                    line += 1
                    j += 1
                elif src[j] == "/" and j + 1 < n and src[j + 1] == "*":
                    depth += 1
                    j += 2
                elif src[j] == "*" and j + 1 < n and src[j + 1] == "/":
                    depth -= 1
                    j += 2
                else:
                    j += 1
            touched_lines.add(line)
            if j < n and i > 0 and src[i - 1] not in (" ", "\t", "\n", "\r") and src[j] not in (" ", "\t", "\n", "\r"):
                out.append(" ")
            i = j
            continue

        if ch == "\n":
            line += 1
        out.append(ch)
        i += 1

    if removed_count == 0:
        return src, 0
    return _collapse_blank_lines("".join(out), touched_lines), removed_count


def _line_offsets(src: str) -> list[int]:
    offsets = [0]
    for m in re.finditer("\n", src):
        offsets.append(m.end())
    return offsets


def _pos_to_offset(offsets: list[int], lineno: int, col: int) -> int:
    return offsets[lineno - 1] + col


def _byte_pos_to_offset(lines: list[str], offsets: list[int], lineno: int, byte_col: int) -> int:
    line_bytes = lines[lineno - 1].encode("utf-8")
    char_col = len(line_bytes[:byte_col].decode("utf-8"))
    return offsets[lineno - 1] + char_col


def _collect_docstring_spans(src: str) -> list[tuple[int, int, str]]:
    try:
        tree = ast.parse(src)
    except SyntaxError:
        return []
    lines = src.splitlines(keepends=True)
    offsets = _line_offsets(src)
    spans: list[tuple[int, int, str]] = []

    def visit_body(body: list[ast.stmt], need_pass_if_only: bool) -> None:
        if not body:
            return
        first = body[0]
        if (
            isinstance(first, ast.Expr)
            and isinstance(first.value, ast.Constant)
            and isinstance(first.value.value, str)
            and first.end_lineno is not None
            and first.end_col_offset is not None
        ):
            start_off = _byte_pos_to_offset(lines, offsets, first.lineno, first.col_offset)
            end_off = _byte_pos_to_offset(lines, offsets, first.end_lineno, first.end_col_offset)
            if end_off < len(src) and src[end_off:end_off + 1] == "\n":
                end_off += 1
            if need_pass_if_only and len(body) == 1:
                line_text = lines[first.lineno - 1]
                indent = line_text[:len(line_text) - len(line_text.lstrip(" \t"))]
                spans.append((start_off, end_off, "pass\n" if start_off > 0 and src[start_off - 1] in (" ", "\t") else f"{indent}pass\n"))
            else:
                line_start = offsets[first.lineno - 1]
                if src[line_start:start_off].strip() == "":
                    start_off = line_start
                spans.append((start_off, end_off, ""))
        for node in body:
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                visit_body(node.body, True)
            elif isinstance(node, (ast.If, ast.For, ast.AsyncFor, ast.While, ast.With, ast.AsyncWith, ast.Try)):
                for attr in ("body", "orelse", "finalbody"):
                    sub = getattr(node, attr, None)
                    if isinstance(sub, list):
                        for item in sub:
                            if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                                visit_body(item.body, True)
                if hasattr(node, "handlers"):
                    for h in node.handlers:
                        for item in h.body:
                            if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                                visit_body(item.body, True)

    visit_body(tree.body, False)
    return spans


def strip_python(src: str) -> tuple[str, int]:
    offsets = _line_offsets(src)
    edits: list[tuple[int, int, str]] = []
    removed_count = 0

    try:
        tokens = list(tokenize.generate_tokens(io.StringIO(src).readline))
    except tokenize.TokenError:
        tokens = []

    for tok in tokens:
        if tok.type == tokenize.COMMENT:
            if tok.start[0] == 1 and tok.string.startswith("#!"):
                continue
            start_off = _pos_to_offset(offsets, tok.start[0], tok.start[1])
            end_off = _pos_to_offset(offsets, tok.end[0], tok.end[1])
            line_start = offsets[tok.start[0] - 1]
            prefix = src[line_start:start_off]
            if prefix.strip() == "":
                start_off = line_start
                if end_off < len(src) and src[end_off:end_off + 1] == "\n":
                    end_off += 1
            else:
                while start_off > line_start and src[start_off - 1] in (" ", "\t"):
                    start_off -= 1
            edits.append((start_off, end_off, ""))
            removed_count += 1

    doc_spans = _collect_docstring_spans(src)
    for start_off, end_off, repl in doc_spans:
        edits.append((start_off, end_off, repl))
        removed_count += 1

    if removed_count == 0:
        return src, 0

    edits.sort(key=lambda e: (e[0], e[1]))
    merged: list[tuple[int, int, str]] = []
    for s, e, r in edits:
        if merged and s < merged[-1][1]:
            continue
        merged.append((s, e, r))

    pieces: list[str] = []
    cursor = 0
    for s, e, r in merged:
        pieces.append(src[cursor:s])
        pieces.append(r)
        cursor = e
    pieces.append(src[cursor:])
    result = "".join(pieces)
    result = re.sub(r"\n{3,}", "\n\n", result)
    return result, removed_count


_HEREDOC_RE = re.compile(r"<<-?\s*(?:'([^']+)'|\"([^\"]+)\"|\\?([A-Za-z_][A-Za-z0-9_]*))")


def strip_shell(src: str) -> tuple[str, int]:
    lines = src.splitlines(keepends=True)
    out: list[str] = []
    heredoc_stack: list[tuple[str, bool]] = []
    removed_count = 0

    for idx, line in enumerate(lines, start=1):
        eol = "\n" if line.endswith("\n") else ""
        body = line[:-1] if eol else line

        if heredoc_stack:
            out.append(line)
            delim, strip_tabs = heredoc_stack[0]
            cmp_line = body.lstrip("\t") if strip_tabs else body
            if cmp_line == delim:
                heredoc_stack.pop(0)
            continue

        if idx == 1 and body.startswith("#!"):
            out.append(line)
            continue

        in_single = False
        in_double = False
        escaped = False
        comment_pos: int | None = None
        i = 0
        n = len(body)
        while i < n:
            ch = body[i]
            if escaped:
                escaped = False
                i += 1
                continue
            if ch == "\\" and not in_single:
                escaped = True
                i += 1
                continue
            if ch == "'" and not in_double:
                in_single = not in_single
                i += 1
                continue
            if ch == '"' and not in_single:
                in_double = not in_double
                i += 1
                continue
            if ch == "#" and not in_single and not in_double:
                if i == 0 or body[i - 1] in (" ", "\t", ";", "|", "&", "(", ")"):
                    comment_pos = i
                    break
            i += 1

        if comment_pos is not None:
            removed_count += 1
            kept = body[:comment_pos].rstrip(" \t")
            if kept == "":
                continue
            out.append(kept + eol)
            scan_part = kept
        else:
            out.append(line)
            scan_part = body

        for m in _HEREDOC_RE.finditer(scan_part):
            if m.start() > 0 and scan_part[m.start() - 1] == "<":
                continue
            delim = m.group(1) or m.group(2) or m.group(3)
            if delim:
                heredoc_stack.append((delim, m.group(0).startswith("<<-")))

    if removed_count == 0:
        return src, 0
    result = "".join(out)
    result = re.sub(r"\n{3,}", "\n\n", result)
    return result, removed_count


def process_file(path: Path, check_only: bool) -> int:
    src = path.read_text(encoding="utf-8")
    if path.suffix == ".rs":
        updated, count = strip_rust(src)
    elif path.suffix == ".py":
        updated, count = strip_python(src)
    elif path.suffix == ".sh":
        updated, count = strip_shell(src)
    else:
        return 0
    if count > 0 and not check_only and updated != src:
        path.write_text(updated, encoding="utf-8")
    return count


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default=".")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()

    root = Path(args.root).resolve()
    files = iter_target_files(root)
    dirty: list[tuple[Path, int]] = []
    total_removed = 0

    for path in files:
        count = process_file(path, check_only=args.check)
        if count > 0:
            dirty.append((path.relative_to(root), count))
            total_removed += count

    if args.check:
        if dirty:
            for rel, count in dirty:
                print(f"[COMMENTS] {rel}: {count}")
            print(f"Found {total_removed} comment(s) across {len(dirty)} file(s).")
            return 1
        print(f"OK: 0 comments found across {len(files)} file(s).")
        return 0

    print(f"Stripped {total_removed} comment(s) across {len(dirty)}/{len(files)} file(s).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
