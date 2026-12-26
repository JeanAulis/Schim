#!/usr/bin/env python3
"""Read-only repository standards checks for Schim.

Runs with the Python 3 standard library only (``python3 -B``) and never modifies
the repository or GitHub settings. Checks:

1. Pull-request branch naming (only when ``GITHUB_EVENT_NAME=pull_request``).
2. ``schim-app`` platform isolation with a strict legacy-call whitelist.
3. Production hard-coded Chinese outside the i18n catalog and tests.
4. Bilingual release notes and the release workflow publish contract.
"""

from __future__ import annotations

import os
import re
import shlex
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]

BRANCH_RE = re.compile(
    r"(?:(?:feat|fix|perf|refactor|docs|chore)/(?:mac|win|common)/"
    r"[a-z0-9]+(?:-[a-z0-9]+){1,3}|v[0-9]+\.[0-9]+\.x)"
)

# Platform-isolation rules for crates/schim-app. Each rule is (id, pattern).
PLATFORM_RULES = [
    (
        "pal_native_import",
        re.compile(
            r"(?:r#)?schim_pal::(?:r#)?(?:macos|windows)\b|"
            r"(?:r#)?schim_pal::\{[^}]*\b(?:macos|windows)\b"
        ),
    ),
    (
        "external_command",
        re.compile(r"/usr/bin/pbpaste|(?i:\bosascript\b|\bpowershell\b)"),
    ),
    ("extern_c_ffi", re.compile(r'\bextern\s+"C"')),
    ("libc", re.compile(r"\blibc\b")),
    ("std_os", re.compile(r"\b(?:r#)?std::(?:r#)?os\b")),
    (
        "winit_platform",
        re.compile(r"\b(?:r#)?winit::(?:r#)?platform\b"),
    ),
    (
        "build_platform_hook",
        re.compile(
            r"weak_framework|-Wl,-rpath,/usr/lib/swift|"
            r"\bRT_(?:GROUP_)?ICON\b|windows_subsystem"
        ),
    ),
]

# Strict legacy call caps: (exact repo path, rule id) -> maximum allowed count.
# Any new occurrence or count above the cap fails the check.
PLATFORM_WHITELIST = {
    ("crates/schim-app/src/large_alloc.rs", "libc"): 12,
    ("crates/schim-app/src/ocr_worker.rs", "libc"): 9,
    ("crates/schim-app/src/ocr_worker.rs", "std_os"): 3,
    ("crates/schim-app/src/main.rs", "std_os"): 1,
    ("crates/schim-app/src/main.rs", "winit_platform"): 3,
    ("crates/schim-app/src/main.rs", "build_platform_hook"): 1,
    ("crates/schim-app/src/scroll_pin.rs", "winit_platform"): 1,
    ("crates/schim-app/build.rs", "build_platform_hook"): 6,
}

CJK_RE = re.compile(r"[\u4e00-\u9fff]")

# Strict legacy hard-coded string caps: (exact repo path, exact decoded literal)
# -> maximum allowed count. Files are never exempt as a whole: any other
# hard-coded Chinese string in the same file still fails.
CHINESE_WHITELIST = {
    ("crates/schim-core/src/update.rs", "中文"): 1,
    ("crates/schim-pal/src/windows/components.rs", "是"): 1,
    ("crates/schim-pal/src/windows/components.rs", "否"): 1,
    ("crates/schim-pal/src/windows/components.rs", "取消"): 1,
    (
        "crates/schim-pal/src/windows/components.rs",
        "未找到适用的 Windows OCR 语言包。是否打开语言设置？"
        "请在所需语言的语言选项中安装基本键入和文字识别功能，然后重试。",
    ): 1,
}


def git_tracked_files(root: Path) -> list[str]:
    proc = subprocess.run(
        ["git", "ls-files", "-z"],
        cwd=str(root),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if proc.returncode != 0:
        message = proc.stderr.decode("utf-8", errors="replace").strip()
        raise RuntimeError(f"git ls-files -z failed: {message}")
    return [
        part
        for part in proc.stdout.decode("utf-8", errors="surrogateescape").split("\0")
        if part
    ]


def safe_repo_file(root: Path, rel: str):
    """Resolve a tracked repo-relative path without following symlinks or escaping."""
    root_res = root.resolve()
    rel_norm = str(rel).replace("\\", "/")
    if rel_norm.startswith("/") or re.match(r"^[A-Za-z]:", rel_norm):
        return None, "path escapes repository root"
    parts = [part for part in Path(rel_norm).parts if part not in ("", ".")]
    if any(part == ".." for part in parts):
        return None, "path escapes repository root"
    current = root
    for part in parts:
        current = current / part
        try:
            if current.is_symlink():
                return None, "symbolic link is not allowed"
        except OSError as exc:
            return None, f"could not inspect path: {exc}"
    try:
        resolved = (root / rel_norm).resolve(strict=False)
    except OSError as exc:
        return None, f"could not resolve path: {exc}"
    if resolved == root_res or root_res not in resolved.parents:
        return None, "resolved path escapes repository root"
    return root / rel_norm, None


def check_branch_name(github_event_name, github_head_ref) -> list[str]:
    if github_event_name != "pull_request":
        return []
    if not github_head_ref or not github_head_ref.strip():
        return ["pull_request event requires a non-empty GITHUB_HEAD_REF"]
    if github_head_ref != github_head_ref.strip() or not BRANCH_RE.fullmatch(
        github_head_ref
    ):
        return [
            f"branch {github_head_ref!r} does not match "
            "(feat|fix|perf|refactor|docs|chore)/(mac|win|common)/"
            "<2-4 lowercase hyphenated words> or vX.Y.x"
        ]
    return []


def check_platform_isolation(root: Path, tracked_files) -> list[str]:
    files = [str(rel).replace("\\", "/") for rel in tracked_files]
    errors: list[str] = []
    for rel in files:
        if rel.startswith("crates/schim-app/") and Path(rel).suffix in (
            ".swift",
            ".m",
            ".mm",
        ):
            errors.append(
                f"{rel}:1: native .swift/.m/.mm source files are forbidden in schim-app"
            )

    for rel in files:
        if not (rel.startswith("crates/schim-app/") and rel.endswith(".rs")):
            continue
        path, path_error = safe_repo_file(root, rel)
        if path_error is not None:
            errors.append(f"{rel}:1: {path_error}")
            continue
        if not path.is_file():
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as exc:
            errors.append(f"{rel}:1: could not read source: {exc}")
            continue
        tokens, comment_masked = tokenize_rust(text, mask_comments=True)
        use_entries, use_ranges = _collect_use_info(tokens)
        masked_chars = list(comment_masked)
        for start, end in use_ranges:
            for k in range(max(0, start), min(len(masked_chars), end)):
                if masked_chars[k] not in ("\n", "\r"):
                    masked_chars[k] = " "
        masked = "".join(masked_chars)
        use_hits = []
        for use_path, use_line in use_entries:
            rule_id = _use_path_rule(use_path)
            if rule_id is not None:
                use_hits.append((rule_id, use_line, use_path))
        for rule_id, pattern in PLATFORM_RULES:
            raw_entries = []
            for match in pattern.finditer(masked):
                line = masked.count("\n", 0, match.start()) + 1
                raw_entries.append((line, match.group(0)))
            entries = list(raw_entries)
            for hit_rule, use_line, use_path in use_hits:
                if hit_rule != rule_id:
                    continue
                entries.append((use_line, "use tree " + "::".join(use_path)))
            if not entries:
                continue
            entries.sort(key=lambda entry: entry[0])
            allowed = PLATFORM_WHITELIST.get((rel, rule_id), 0)
            if len(entries) > allowed:
                for line, description in entries[allowed:]:
                    errors.append(
                        f"{rel}:{line}: forbidden platform pattern {rule_id} "
                        f"({description!r}); allowed={allowed}, "
                        f"found={len(entries)}"
                    )
    return errors


class Token:
    __slots__ = ("kind", "text", "line", "value", "start", "end")

    def __init__(
        self,
        kind: str,
        text: str,
        line: int,
        value=None,
        start=None,
        end=None,
    ):
        self.kind = kind
        self.text = text
        self.line = line
        self.value = value
        self.start = start
        self.end = end


def tokenize_rust(src: str, mask_comments: bool = False):
    tokens: list[Token] = []
    masked = list(src) if mask_comments else None
    n = len(src)
    i = 1 if src.startswith("\ufeff") else 0
    line = 1
    while i < n:
        c = src[i]
        if c in " \t\r\n\f\v":
            if c == "\n":
                line += 1
            i += 1
            continue
        if src.startswith("//", i):
            end = src.find("\n", i + 2)
            if end == -1:
                end = n
            if masked is not None:
                for k in range(i, end):
                    if masked[k] != "\n":
                        masked[k] = " "
            if end >= n:
                break
            i = end
            continue
        if src.startswith("/*", i):
            depth = 0
            j = i
            while j < n:
                if src.startswith("/*", j):
                    depth += 1
                    j += 2
                elif src.startswith("*/", j):
                    depth -= 1
                    j += 2
                    if depth == 0:
                        break
                else:
                    if src[j] == "\n":
                        line += 1
                    j += 1
            if masked is not None:
                for k in range(i, j):
                    if masked[k] != "\n":
                        masked[k] = " "
            i = j
            continue

        raw_prefix = 0
        if c == "r" and i + 1 < n and src[i + 1] in ('"', "#"):
            raw_prefix = 1
        elif (
            c == "b"
            and i + 2 < n
            and src[i + 1] == "r"
            and src[i + 2] in ('"', "#")
        ):
            raw_prefix = 2
        elif (
            c == "c"
            and i + 2 < n
            and src[i + 1] == "r"
            and src[i + 2] in ('"', "#")
        ):
            raw_prefix = 2
        if raw_prefix:
            token_start = i
            j = i + raw_prefix
            hashes = 0
            while j < n and src[j] == "#":
                hashes += 1
                j += 1
            if j < n and src[j] == '"':
                start_line = line
                content_start = j + 1
                close_seq = '"' + "#" * hashes
                close_pos = src.find(close_seq, content_start)
                if close_pos == -1:
                    content_end = n
                    i = n
                else:
                    content_end = close_pos
                    i = close_pos + len(close_seq)
                content = src[content_start:content_end]
                line += content.count("\n")
                tokens.append(
                    Token(
                        "string",
                        src[content_start:content_end],
                        start_line,
                        content,
                        token_start,
                        i,
                    )
                )
                continue

        str_start = None
        if c == '"':
            str_start = i
        elif c in ("b", "c") and i + 1 < n and src[i + 1] == '"':
            str_start = i + 1
        if str_start is not None:
            token_start = i
            start_line = line
            j = str_start + 1
            chars: list[str] = []
            while j < n:
                ch = src[j]
                if ch == '"':
                    j += 1
                    break
                if ch == "\\":
                    j += 1
                    if j >= n:
                        break
                    esc = src[j]
                    if esc == "\n":
                        line += 1
                        j += 1
                        continue
                    if esc == "u" and j + 1 < n and src[j + 1] == "{":
                        close = src.find("}", j + 2)
                        if close != -1:
                            try:
                                cp = int(src[j + 2 : close], 16)
                                if 0 <= cp <= 0x10FFFF and not (
                                    0xD800 <= cp <= 0xDFFF
                                ):
                                    chars.append(chr(cp))
                            except ValueError:
                                pass
                            j = close + 1
                            continue
                    if esc in ("n", "r", "t", "0"):
                        chars.append(
                            {"n": "\n", "r": "\r", "t": "\t", "0": "\0"}[esc]
                        )
                    elif esc == "x" and j + 2 < n:
                        try:
                            chars.append(chr(int(src[j + 1 : j + 3], 16)))
                        except ValueError:
                            pass
                        j += 3
                        continue
                    else:
                        chars.append(esc)
                    j += 1
                    continue
                if ch == "\n":
                    line += 1
                chars.append(ch)
                j += 1
            tokens.append(
                Token(
                    "string",
                    src[str_start:j],
                    start_line,
                    "".join(chars),
                    token_start,
                    j,
                )
            )
            i = j
            continue

        if c == "'":
            j = i + 1
            if j < n and src[j] == "\\":
                j += 1
                if j < n and src[j] == "u" and j + 1 < n and src[j + 1] == "{":
                    close = src.find("}", j + 2)
                    j = close + 1 if close != -1 else n
                elif j < n and src[j] == "x":
                    j += 3
                elif j < n:
                    j += 1
                if j < n and src[j] == "'":
                    i = j + 1
                else:
                    i = max(j, i + 1)
                continue
            if j + 1 < n and src[j + 1] == "'":
                i = j + 2
                continue
            i += 1
            continue

        if c.isalpha() or c == "_" or (c == "r" and i + 1 < n and src[i + 1] == "#"):
            start = i
            j = i
            if src.startswith("r#", j):
                j += 2
            while j < n and (src[j].isalnum() or src[j] == "_"):
                j += 1
            tokens.append(
                Token("ident", src[start:j], line, src[start:j], start, j)
            )
            i = j
            continue

        if c.isdigit():
            j = i
            while j < n and (src[j].isalnum() or src[j] in "._"):
                j += 1
            tokens.append(Token("number", src[i:j], line, None, i, j))
            i = j
            continue

        tokens.append(Token("punct", c, line, c, i, i + 1))
        i += 1
    if masked is not None:
        return tokens, "".join(masked)
    return tokens


class _InvalidUseTree(Exception):
    pass


def _normalize_use_ident(name: str) -> str:
    return name[2:] if name.startswith("r#") else name


def _is_use_statement_context(tokens: list[Token], i: int) -> bool:
    n = len(tokens)
    if i + 1 >= n:
        return False
    nxt = tokens[i + 1]
    if nxt.kind == "punct" and nxt.text == "<":
        return False
    if i == 0:
        return True
    prev = tokens[i - 1]
    if prev.kind == "punct":
        return prev.text in (";", "{", "}", "]", ")")
    if prev.kind == "ident":
        return prev.text == "pub"
    return False


def _parse_use_group_strict(tokens: list[Token], i: int, prefix: list[str]):
    n = len(tokens)
    if i >= n or not (tokens[i].kind == "punct" and tokens[i].text == "{"):
        raise _InvalidUseTree()
    entries = []
    i += 1
    while True:
        if i >= n:
            raise _InvalidUseTree()
        if tokens[i].kind == "punct" and tokens[i].text == "}":
            return entries, i + 1
        sub_entries, i = _parse_use_tree_strict(tokens, i, prefix)
        entries.extend(sub_entries)
        if i >= n:
            raise _InvalidUseTree()
        if tokens[i].kind == "punct" and tokens[i].text == ",":
            i += 1
            continue
        if tokens[i].kind == "punct" and tokens[i].text == "}":
            return entries, i + 1
        raise _InvalidUseTree()


def _parse_use_tree_strict(tokens: list[Token], i: int, prefix: list[str]):
    n = len(tokens)
    if i >= n:
        raise _InvalidUseTree()
    if tokens[i].kind == "punct" and tokens[i].text == "{":
        return _parse_use_group_strict(tokens, i, prefix)
    if tokens[i].kind == "punct" and tokens[i].text == "*":
        return [(tuple(list(prefix) + ["*"]), tokens[i].line)], i + 1
    segments = list(prefix)
    last_line = tokens[i].line
    if tokens[i].kind == "punct" and tokens[i].text == ":":
        if (
            i + 1 < n
            and tokens[i + 1].kind == "punct"
            and tokens[i + 1].text == ":"
        ):
            i += 2
        else:
            raise _InvalidUseTree()
    if i >= n or tokens[i].kind != "ident":
        raise _InvalidUseTree()
    while True:
        if i >= n or tokens[i].kind != "ident":
            raise _InvalidUseTree()
        tok = tokens[i]
        segments.append(_normalize_use_ident(tok.text))
        last_line = tok.line
        i += 1
        if i < n and tokens[i].kind == "punct" and tokens[i].text == ":":
            if not (
                i + 1 < n
                and tokens[i + 1].kind == "punct"
                and tokens[i + 1].text == ":"
            ):
                raise _InvalidUseTree()
            i += 2
            if i >= n:
                raise _InvalidUseTree()
            if tokens[i].kind == "punct" and tokens[i].text == "{":
                return _parse_use_group_strict(tokens, i, segments)
            if tokens[i].kind == "punct" and tokens[i].text == "*":
                segments.append("*")
                last_line = tokens[i].line
                i += 1
                break
            if tokens[i].kind != "ident":
                raise _InvalidUseTree()
            continue
        break
    if i < n and tokens[i].kind == "ident" and tokens[i].text == "as":
        i += 1
        if i >= n or tokens[i].kind != "ident":
            raise _InvalidUseTree()
        i += 1
    entries = [(tuple(segments), last_line)] if segments else []
    return entries, i


def _collect_use_info(tokens: list[Token]):
    entries = []
    ranges = []
    i = 0
    n = len(tokens)
    while i < n:
        tok = tokens[i]
        if tok.kind == "punct" and tok.text == "#":
            attr = _parse_attribute(tokens, i)
            if attr is not None:
                i = attr[0]
                continue
        if (
            tok.kind == "ident"
            and tok.text == "use"
            and _is_use_statement_context(tokens, i)
        ):
            try:
                found, end = _parse_use_tree_strict(tokens, i + 1, [])
            except _InvalidUseTree:
                found, end = None, None
            if (
                found is not None
                and end is not None
                and end < n
                and tokens[end].kind == "punct"
                and tokens[end].text == ";"
                and tok.start is not None
                and tokens[end].end is not None
            ):
                entries.extend(found)
                ranges.append((tok.start, tokens[end].end))
                i = end + 1
                continue
            i += 1
            continue
        i += 1
    return entries, ranges


def _use_path_rule(path):
    if path and path[0] == "libc":
        return "libc"
    if len(path) >= 2:
        if path[0] == "schim_pal" and path[1] in ("macos", "windows"):
            return "pal_native_import"
        if path[0] == "std" and path[1] == "os":
            return "std_os"
        if path[0] == "winit" and path[1] == "platform":
            return "winit_platform"
    return None


def _parse_attribute(tokens: list[Token], i: int):
    if tokens[i].kind != "punct" or tokens[i].text != "#":
        return None
    j = i + 1
    inner = False
    if j < len(tokens) and tokens[j].kind == "punct" and tokens[j].text == "!":
        inner = True
        j += 1
    if j >= len(tokens) or tokens[j].kind != "punct" or tokens[j].text != "[":
        return None
    depth = 0
    parts: list[str] = []
    k = j
    while k < len(tokens):
        tok = tokens[k]
        if tok.kind == "punct" and tok.text == "[":
            depth += 1
            if depth == 1:
                k += 1
                continue
        elif tok.kind == "punct" and tok.text == "]":
            depth -= 1
            if depth == 0:
                return k + 1, "".join(parts), inner
        if tok.kind == "string":
            parts.append('"' + (tok.value or "") + '"')
        else:
            parts.append(tok.text)
        k += 1
    return len(tokens), "".join(parts), inner


def _split_top_level(expr: str) -> list[str]:
    parts: list[str] = []
    depth = 0
    start = 0
    for idx, ch in enumerate(expr):
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth = max(0, depth - 1)
        elif ch == "," and depth == 0:
            parts.append(expr[start:idx].strip())
            start = idx + 1
    parts.append(expr[start:].strip())
    return [part for part in parts if part]


def _is_test_attribute(content: str) -> bool:
    compact = re.sub(r"\s+", "", content)
    if compact == "test" or compact.endswith("::test"):
        return True
    if not (compact.startswith("cfg(") and compact.endswith(")")):
        return False
    expr = compact[4:-1]
    if expr == "test":
        return True
    if expr.startswith("all(") and expr.endswith(")"):
        return "test" in _split_top_level(expr[4:-1])
    if expr.startswith("any(") and expr.endswith(")"):
        args = _split_top_level(expr[4:-1])
        return bool(args) and all(arg == "test" for arg in args)
    return False


def _skip_item(tokens: list[Token], i: int) -> int:
    paren = 0
    bracket = 0
    k = i
    while k < len(tokens):
        tok = tokens[k]
        if tok.kind == "punct":
            if tok.text == "(":
                paren += 1
            elif tok.text == ")":
                paren = max(0, paren - 1)
            elif tok.text == "[":
                bracket += 1
            elif tok.text == "]":
                bracket = max(0, bracket - 1)
            elif tok.text == "{" and paren == 0 and bracket == 0:
                depth = 0
                m = k
                while m < len(tokens):
                    inner = tokens[m]
                    if inner.kind == "punct":
                        if inner.text == "{":
                            depth += 1
                        elif inner.text == "}":
                            depth -= 1
                            if depth == 0:
                                return m + 1
                    m += 1
                return len(tokens)
            elif tok.text == ";" and paren == 0 and bracket == 0:
                return k + 1
        k += 1
    return len(tokens)


def iter_production_string_tokens(tokens: list[Token]):
    brace_match = {}
    open_braces = []
    for idx, tok in enumerate(tokens):
        if tok.kind == "punct":
            if tok.text == "{":
                open_braces.append(idx)
            elif tok.text == "}" and open_braces:
                brace_match[open_braces.pop()] = idx

    scope_stack = []
    i = 0
    n = len(tokens)
    while i < n:
        tok = tokens[i]
        if tok.kind == "punct":
            if tok.text == "{":
                scope_stack.append(i)
                i += 1
                continue
            if tok.text == "}":
                if scope_stack:
                    scope_stack.pop()
                i += 1
                continue
            if tok.text == "#":
                attr = _parse_attribute(tokens, i)
                if attr is not None:
                    end, content, inner = attr
                    if _is_test_attribute(content):
                        if inner:
                            if scope_stack:
                                open_idx = scope_stack[-1]
                                close_idx = brace_match.get(open_idx, n - 1)
                                scope_stack.pop()
                                i = close_idx + 1
                                continue
                            return
                        i = _skip_item(tokens, end)
                        continue
                    # Non-test attributes are scanned so literal strings such as
                    # #[error("...")] cannot hide hard-coded Chinese.
                    i += 1
                    continue
        if tok.kind == "string":
            yield tok
        i += 1


def _external_test_module_paths(tokens: list[Token], rel: str) -> set[str]:
    paths = set()
    n = len(tokens)
    i = 0
    rel_path = Path(rel)
    parent = rel_path.parent.as_posix()
    if rel_path.name in ("lib.rs", "main.rs", "mod.rs"):
        module_dir = parent
    else:
        module_dir = (
            f"{parent}/{rel_path.stem}" if parent != "." else rel_path.stem
        )
    module_stack = []
    brace_stack = []
    while i < n:
        tok = tokens[i]
        if tok.kind == "punct" and tok.text == "#":
            attr = _parse_attribute(tokens, i)
            if attr is not None:
                end, content, inner = attr
                if _is_test_attribute(content) and not inner:
                    j = end
                    if (
                        j < n
                        and tokens[j].kind == "ident"
                        and tokens[j].text == "pub"
                    ):
                        j += 1
                        if j < n and tokens[j].kind == "punct" and tokens[j].text == "(":
                            depth = 0
                            while j < n:
                                if tokens[j].kind == "punct":
                                    if tokens[j].text == "(":
                                        depth += 1
                                    elif tokens[j].text == ")":
                                        depth -= 1
                                        if depth == 0:
                                            j += 1
                                            break
                                j += 1
                    if (
                        j + 2 < n
                        and tokens[j].kind == "ident"
                        and tokens[j].text == "mod"
                        and tokens[j + 1].kind == "ident"
                        and tokens[j + 2].kind == "punct"
                        and tokens[j + 2].text == ";"
                    ):
                        name = _normalize_use_ident(tokens[j + 1].text)
                        base = module_dir
                        for part in module_stack:
                            base = (
                                f"{base}/{part}" if base not in ("", ".") else part
                            )
                        prefix = "" if base in ("", ".") else base + "/"
                        paths.add(f"{prefix}{name}.rs")
                        paths.add(f"{prefix}{name}/mod.rs")
                        i = j + 3
                        continue
                i = end
                continue
        if (
            tok.kind == "ident"
            and tok.text == "mod"
            and i + 2 < n
            and tokens[i + 1].kind == "ident"
            and tokens[i + 2].kind == "punct"
            and tokens[i + 2].text == "{"
        ):
            module_stack.append(
                _normalize_use_ident(tokens[i + 1].text)
            )
            brace_stack.append(module_stack[-1])
            i += 3
            continue
        if tok.kind == "punct" and tok.text == "{":
            brace_stack.append(None)
            i += 1
            continue
        if tok.kind == "punct" and tok.text == "}":
            frame = brace_stack.pop() if brace_stack else None
            if frame is not None and module_stack:
                module_stack.pop()
            i += 1
            continue
        i += 1
    return paths


def scan_production_chinese(root: Path, tracked_files) -> list[str]:
    errors: list[str] = []
    target_files = []
    for raw_rel in tracked_files:
        rel = str(raw_rel).replace("\\", "/")
        if not re.match(r"^crates/[^/]+/src/.*\.rs$", rel):
            continue
        if rel == "crates/schim-core/src/i18n.rs":
            continue
        target_files.append(rel)

    file_tokens = {}
    external_test_files = set()
    for rel in target_files:
        path, path_error = safe_repo_file(root, rel)
        if path_error is not None:
            errors.append(f"{rel}:1: {path_error}")
            continue
        if not path.is_file():
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as exc:
            errors.append(f"{rel}:1: could not read source: {exc}")
            continue
        tokens = tokenize_rust(text)
        file_tokens[rel] = tokens
        external_test_files.update(_external_test_module_paths(tokens, rel))

    occurrences: dict[tuple[str, str], list[int]] = {}
    for rel in target_files:
        if rel in external_test_files:
            continue
        tokens = file_tokens.get(rel)
        if tokens is None:
            continue
        for tok in iter_production_string_tokens(tokens):
            value = tok.value or ""
            if CJK_RE.search(value):
                occurrences.setdefault((rel, value), []).append(tok.line)

    for (rel, value), lines in sorted(occurrences.items()):
        allowed = CHINESE_WHITELIST.get((rel, value), 0)
        if len(lines) > allowed:
            for line in lines[allowed:]:
                errors.append(
                    f"{rel}:{line}: hard-coded Chinese string {value!r} "
                    "outside i18n/tests/whitelist"
                )
    return errors


def get_workspace_version(root: Path):
    cargo, path_error = safe_repo_file(root, "Cargo.toml")
    if path_error is not None or not cargo.is_file():
        return None
    try:
        text = cargo.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError):
        return None
    for section in ("workspace.package", "package"):
        in_section = False
        for line in text.splitlines():
            stripped = _strip_toml_comment(line).strip()
            if stripped.startswith("[") and stripped.endswith("]"):
                in_section = stripped == f"[{section}]"
                continue
            if in_section:
                match = re.match(
                    r"""^[ \t]*version[ \t]*=[ \t]*(?:"([^"]+)"|'([^']+)')""",
                    stripped,
                )
                if match:
                    return match.group(1) or match.group(2)
    return None


def _strip_toml_comment(line: str) -> str:
    quote = None
    i = 0
    while i < len(line):
        ch = line[i]
        if quote:
            if quote == '"' and ch == "\\":
                i += 2
                continue
            if ch == quote:
                quote = None
            i += 1
            continue
        if ch in ('"', "'"):
            quote = ch
            i += 1
            continue
        if ch == "#":
            return line[:i]
        i += 1
    return line


def strip_html_comments(text: str) -> str:
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        if text.startswith("<!--", i):
            end = text.find("-->", i + 4)
            if end == -1:
                out.append("\n" * text[i:].count("\n"))
                break
            out.append("\n" * text[i : end + 3].count("\n"))
            i = end + 3
        else:
            out.append(text[i])
            i += 1
    return "".join(out)


def _update_html_comment_state(line: str, in_comment: bool) -> bool:
    i = 0
    while i < len(line):
        if in_comment:
            end = line.find("-->", i)
            if end == -1:
                return True
            in_comment = False
            i = end + 3
        else:
            start = line.find("<!--", i)
            if start == -1:
                return False
            in_comment = True
            i = start + 4
    return in_comment


def validate_release_notes_text(text: str) -> list[str]:
    errors: list[str] = []
    if re.search(r"(?i)\bchore\s*:\s*bump\b", text):
        errors.append('contains "chore: bump" release noise')
    raw_lines = text.splitlines()
    cleaned_lines = strip_html_comments(text).splitlines()
    if len(cleaned_lines) < len(raw_lines):
        cleaned_lines.extend([""] * (len(raw_lines) - len(cleaned_lines)))
    sections = {"zh": [], "en": []}
    heading_count = {"zh": 0, "en": 0}
    current = None
    in_fence = False
    fence_char = None
    fence_len = None
    in_comment = False
    for idx, raw in enumerate(raw_lines):
        clean = cleaned_lines[idx] if idx < len(cleaned_lines) else ""
        raw_stripped = raw.strip()
        clean_stripped = clean.strip()
        was_in_comment = in_comment
        if in_fence:
            if raw_stripped.startswith("## "):
                errors.append(
                    f"level-2 heading {raw_stripped!r} inside code fence "
                    "would preempt update.rs line-based parser"
                )
            if fence_char and fence_len and re.match(
                rf"^\s*{re.escape(fence_char)}{{{fence_len},}}\s*$", raw
            ):
                in_fence = False
                fence_char = None
                fence_len = None
            continue
        fence = re.match(r"^\s*(`{3,}|~{3,})", raw)
        if fence and not was_in_comment:
            in_fence = True
            marker = fence.group(1)
            fence_char = marker[0]
            fence_len = len(marker)
            continue
        if raw_stripped.startswith("## "):
            if was_in_comment:
                errors.append(
                    f"level-2 heading {raw_stripped!r} inside HTML comment "
                    "would preempt update.rs line-based parser"
                )
                current = None
            elif raw_stripped == "## 中文":
                heading_count["zh"] += 1
                current = "zh"
            elif raw_stripped == "## English":
                heading_count["en"] += 1
                current = "en"
            else:
                errors.append(
                    f"unexpected level-2 heading {raw_stripped!r}; "
                    "only exact '## 中文' and '## English' are allowed"
                )
                current = None
            in_comment = _update_html_comment_state(raw, in_comment)
            continue
        if current is not None and clean_stripped:
            sections[current].append(clean_stripped)
        in_comment = _update_html_comment_state(raw, in_comment)

    for key, label in (("zh", "## 中文"), ("en", "## English")):
        count = heading_count[key]
        if count == 0:
            errors.append(f"missing heading {label}")
        elif count > 1:
            errors.append(f"duplicate heading {label} (found {count})")
    if heading_count["zh"] == 1 and heading_count["en"] == 1:
        if not sections["zh"]:
            errors.append("Chinese section has no meaningful body")
        elif not CJK_RE.search("\n".join(sections["zh"])):
            errors.append("Chinese section lacks Chinese text")
        if not sections["en"]:
            errors.append("English section has no meaningful body")
        elif not re.search(r"[A-Za-z]{2,}", "\n".join(sections["en"])):
            errors.append("English section lacks English text")
    return errors


def check_release_notes(root: Path, version=None) -> list[str]:
    if version is None:
        _, cargo_error = safe_repo_file(root, "Cargo.toml")
        if cargo_error is not None:
            return [f"Cargo.toml: {cargo_error}"]
        version = get_workspace_version(root)
    if not version:
        return ["Cargo.toml: missing [workspace.package] version"]
    notes_rel = Path("docs") / "releases" / f"v{version}.md"
    rel_display = notes_rel.as_posix()
    notes_path, path_error = safe_repo_file(root, rel_display)
    if path_error is not None:
        return [f"{rel_display}: {path_error}"]
    if not notes_path.is_file():
        return [f"{rel_display}: release notes file missing for version {version}"]
    try:
        text = notes_path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as exc:
        return [f"{rel_display}: could not read release notes: {exc}"]
    return [f"{rel_display}: {err}" for err in validate_release_notes_text(text)]


def strip_yaml_comment(line: str) -> str:
    quote = None
    i = 0
    while i < len(line):
        ch = line[i]
        if quote:
            if quote == '"' and ch == "\\":
                i += 2
                continue
            if ch == quote:
                if quote == "'" and i + 1 < len(line) and line[i + 1] == "'":
                    i += 2
                    continue
                quote = None
            i += 1
            continue
        if ch in ('"', "'"):
            quote = ch
            i += 1
            continue
        if ch == "#" and (i == 0 or line[i - 1].isspace()):
            return line[:i]
        i += 1
    return line


def _normalize_if_value(value: str) -> str:
    value = value.strip()
    if len(value) >= 2 and value[0] == value[-1] and value[0] in ("'", '"'):
        value = value[1:-1].strip()
    if value.startswith("${{") and value.endswith("}}"):
        value = value[3:-2].strip()
    return value


def _is_false_if(value: str) -> bool:
    compact = re.sub(r"\s+", "", value).lower()
    compact = compact.replace("${{", "").replace("}}", "")
    return compact in ("false", "!true") or compact.startswith("false&&")


def _is_tag_safe_if(value: str) -> bool:
    expr = value.strip()
    if expr.startswith("${{") and expr.endswith("}}"):
        expr = expr[3:-2].strip()
    expr = re.sub(r"\s+", "", expr).lower().replace('"', "'")
    while expr.startswith("(") and expr.endswith(")"):
        depth = 0
        balanced = True
        for idx, ch in enumerate(expr):
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
                if depth == 0 and idx != len(expr) - 1:
                    balanced = False
                    break
        if not balanced:
            break
        expr = expr[1:-1]
    if not expr:
        return True
    safe_predicates = {
        "github.event_name=='push'",
        "github.ref_type=='tag'",
        "startswith(github.ref,'refs/tags/')",
        "success()",
        "always()",
    }
    parts = expr.split("&&")
    if not parts or any(part == "" for part in parts):
        return False
    for part in parts:
        part = part.strip()
        while part.startswith("(") and part.endswith(")"):
            part = part[1:-1].strip()
        if "false" in part or part not in safe_predicates:
            return False
    return True


def _extract_publish_steps(region):
    step_indent = None
    for line in region:
        match = re.match(r"^(\s*)-\s+", line)
        if match:
            step_indent = len(match.group(1))
            break
    if step_indent is None:
        return []
    steps = []
    current = None
    for idx, line in enumerate(region):
        match = re.match(r"^(\s*)-\s+", line)
        if match and len(match.group(1)) == step_indent:
            if current is not None:
                steps.append(current)
            current = {"lines": [(idx, line)]}
        elif current is not None:
            current["lines"].append((idx, line))
    if current is not None:
        steps.append(current)
    return steps


def _step_if_value(step):
    for _, line in step["lines"]:
        match = re.match(r"^\s*(?:-\s*)?if:\s*(.*)$", line)
        if match:
            return match.group(1).strip()
    return None


def _step_continue_on_error(step):
    for _, line in step["lines"]:
        match = re.match(
            r"^\s*(?:-\s*)?continue-on-error:\s*(.*)$", line
        )
        if match:
            return match.group(1).strip()
    return None


def _step_shell_lines(step):
    result = []
    lines = step["lines"]
    i = 0
    while i < len(lines):
        region_idx, line = lines[i]
        match = re.match(r"^(\s*)(?:-\s+)?run:\s*(.*)$", line)
        if match is None:
            i += 1
            continue
        indent = len(match.group(1))
        rest = match.group(2).strip()
        if rest in ("|", "|-", "|+", ">", ">-", ">+"):
            j = i + 1
            while j < len(lines):
                ridx, block_line = lines[j]
                if block_line.strip() == "":
                    result.append((ridx, ""))
                    j += 1
                    continue
                lead = len(block_line) - len(block_line.lstrip(" "))
                if lead <= indent:
                    break
                result.append((ridx, block_line.strip()))
                j += 1
            i = j
            continue
        result.append((region_idx, rest))
        i += 1
    return result


def _collect_publish_commands(region):
    commands = []
    for step in _extract_publish_steps(region):
        buffer = ""
        start_idx = None
        for region_idx, line in _step_shell_lines(step):
            stripped = line.strip()
            if not stripped:
                if buffer:
                    commands.append((start_idx, buffer))
                    buffer = ""
                    start_idx = None
                continue
            if stripped.startswith("#"):
                continue
            if not buffer:
                start_idx = region_idx
            if stripped.endswith("\\"):
                buffer += stripped[:-1]
                continue
            buffer += stripped
            commands.append((start_idx, buffer))
            buffer = ""
            start_idx = None
        if buffer:
            commands.append((start_idx, buffer))
    return commands


def _is_validation_command(command: str) -> bool:
    try:
        tokens = shlex.split(command, comments=False, posix=True)
    except ValueError:
        return False
    scripts = ("scripts/check-standards.sh", "./scripts/check-standards.sh")
    if len(tokens) == 3 and tokens[0] == "bash" and tokens[1] in scripts and tokens[2] == "--notes-only":
        return True
    return len(tokens) == 2 and tokens[0] in scripts and tokens[1] == "--notes-only"


def _raw_shell_words(command: str):
    words = []
    buf = []
    quote = None
    i = 0
    n = len(command)
    while i < n:
        ch = command[i]
        if quote:
            buf.append(ch)
            if quote == '"' and ch == "\\" and i + 1 < n:
                buf.append(command[i + 1])
                i += 2
                continue
            if ch == quote:
                quote = None
            i += 1
            continue
        if ch in ('"', "'"):
            quote = ch
            buf.append(ch)
            i += 1
            continue
        if ch == "\\" and i + 1 < n:
            buf.append(ch)
            buf.append(command[i + 1])
            i += 2
            continue
        if ch.isspace():
            if buf:
                words.append("".join(buf))
                buf = []
            i += 1
            continue
        buf.append(ch)
        i += 1
    if buf:
        words.append("".join(buf))
    return words


def _valid_notes_raw(value: str) -> bool:
    return value in (
        "docs/releases/$GITHUB_REF_NAME.md",
        '"docs/releases/$GITHUB_REF_NAME.md"',
    )


def _find_gh_release_commands(commands):
    found = []
    for line_idx, command in commands:
        try:
            tokens = shlex.split(command, comments=False, posix=True)
        except ValueError as exc:
            if re.search(r"\bgh\s+release\s+create\b", command):
                found.append((line_idx, None, None, str(exc)))
            continue
        idx = 0
        while idx < len(tokens):
            tok = tokens[idx]
            if tok == "exec" or re.match(
                r"^[A-Za-z_][A-Za-z0-9_]*=", tok
            ):
                idx += 1
                continue
            break
        if idx + 2 < len(tokens) and tokens[idx : idx + 3] == [
            "gh",
            "release",
            "create",
        ]:
            raw_words = _raw_shell_words(command)
            raw_args = None
            for raw_idx in range(len(raw_words) - 2):
                if (
                    raw_words[raw_idx] == "gh"
                    and raw_words[raw_idx + 1] == "release"
                    and raw_words[raw_idx + 2] == "create"
                ):
                    raw_args = raw_words[raw_idx + 3 :]
                    break
            found.append((line_idx, tokens[idx + 3 :], raw_args, None))
        elif any(
            tokens[pos : pos + 3] == ["gh", "release", "create"]
            for pos in range(max(0, len(tokens) - 2))
        ):
            found.append(
                (
                    line_idx,
                    None,
                    None,
                    "gh release create must be the executed command "
                    "(not echo/prefixed)",
                )
            )
    return found


def check_release_workflow_text(text: str) -> list[str]:
    errors: list[str] = []
    cleaned = [strip_yaml_comment(line) for line in text.splitlines()]
    start = None
    for idx, line in enumerate(cleaned):
        if re.match(r"^  publish:\s*$", line):
            start = idx
            break
    if start is None:
        return ["release.yml: missing publish job"]
    end = len(cleaned)
    for idx in range(start + 1, len(cleaned)):
        line = cleaned[idx]
        if re.match(r"^  [A-Za-z0-9_-]+:\s*$", line) or re.match(
            r"^[A-Za-z0-9_-]+:\s*$", line
        ):
            end = idx
            break
    region = cleaned[start:end]
    joined = "\n".join(region)
    if re.search(r"--generate-notes\b", joined):
        errors.append("release.yml publish steps must not use --generate-notes")

    steps = _extract_publish_steps(region)
    for step in steps:
        if_value = _step_if_value(step)
        if if_value is not None:
            normalized = _normalize_if_value(if_value)
            if _is_false_if(normalized):
                errors.append("release.yml publish step must not use if: false")
            elif not _is_tag_safe_if(normalized):
                errors.append(
                    "release.yml publish step if condition may block tag publish "
                    f"validation: {if_value!r}"
                )
        coe_value = _step_continue_on_error(step)
        if coe_value is not None:
            coe_normalized = _normalize_if_value(coe_value)
            coe_compact = re.sub(r"\s+", "", coe_normalized).lower()
            coe_compact = coe_compact.replace("${{", "").replace("}}", "")
            if coe_compact != "false":
                errors.append(
                    "release.yml publish step continue-on-error must be false "
                    f"or omitted: {coe_value!r}"
                )

    commands = _collect_publish_commands(region)
    validate_entries = [
        (line_idx, command)
        for line_idx, command in commands
        if _is_validation_command(command)
    ]
    gh_entries = _find_gh_release_commands(commands)
    if not validate_entries:
        errors.append(
            "release.yml publish job must actually invoke bash "
            "scripts/check-standards.sh --notes-only before publishing"
        )
    if not gh_entries:
        errors.append("release.yml publish job missing gh release create command")
        return errors
    if validate_entries:
        validate_idx = min(line_idx for line_idx, _ in validate_entries)
        gh_idx = min(line_idx for line_idx, _, _, _ in gh_entries)
        if validate_idx >= gh_idx:
            errors.append(
                "release.yml must validate release notes before gh release create"
            )

    for _, args, raw_args, parse_error in gh_entries:
        if parse_error is not None or args is None:
            errors.append(
                "release.yml gh release create command invalid: "
                f"{parse_error}"
            )
            continue
        if "--verify-tag" not in args:
            errors.append(
                "release.yml gh release create must include --verify-tag"
            )
        if any(
            arg == "--generate-notes" or arg.startswith("--generate-notes=")
            for arg in args
        ):
            errors.append("release.yml publish steps must not use --generate-notes")
        notes_seen = False
        notes_ok = False
        for pos, arg in enumerate(args):
            value = None
            if arg == "--notes-file":
                notes_seen = True
                if pos + 1 < len(args):
                    value = args[pos + 1]
            elif arg.startswith("--notes-file="):
                notes_seen = True
                value = arg.split("=", 1)[1]
            if value is not None:
                if value == "docs/releases/$GITHUB_REF_NAME.md":
                    notes_ok = True
                else:
                    errors.append(
                        "release.yml gh release create --notes-file must be "
                        "docs/releases/$GITHUB_REF_NAME.md"
                    )
            elif arg == "--notes-file":
                errors.append(
                    "release.yml gh release create --notes-file missing value"
                )
        if not notes_seen:
            errors.append(
                "release.yml gh release create must pass --notes-file "
                "docs/releases/$GITHUB_REF_NAME.md"
            )
        elif not notes_ok and not any(
            "--notes-file" in err for err in errors
        ):
            errors.append(
                "release.yml gh release create must pass --notes-file "
                "docs/releases/$GITHUB_REF_NAME.md"
            )
        raw_notes_seen = False
        if raw_args is not None:
            for pos, raw_arg in enumerate(raw_args):
                if raw_arg == "--notes-file":
                    raw_notes_seen = True
                    if (
                        pos + 1 >= len(raw_args)
                        or not _valid_notes_raw(raw_args[pos + 1])
                    ):
                        errors.append(
                            "release.yml gh release create --notes-file raw value "
                            "must be unquoted docs/releases/$GITHUB_REF_NAME.md "
                            "or double-quoted; single quotes prevent shell expansion"
                        )
                elif raw_arg.startswith("--notes-file="):
                    raw_notes_seen = True
                    raw_value = raw_arg.split("=", 1)[1]
                    if not _valid_notes_raw(raw_value):
                        errors.append(
                            "release.yml gh release create --notes-file raw value "
                            "must be unquoted docs/releases/$GITHUB_REF_NAME.md "
                            "or double-quoted; single quotes prevent shell expansion"
                        )
        if notes_seen and not raw_notes_seen:
            errors.append(
                "release.yml gh release create --notes-file raw form could not be "
                "verified; use unquoted or double-quoted path"
            )
    return errors


def check_release_workflow(root: Path) -> list[str]:
    rel = ".github/workflows/release.yml"
    workflow, path_error = safe_repo_file(root, rel)
    if path_error is not None:
        return [f"{rel}: {path_error}"]
    if not workflow.is_file():
        return [".github/workflows/release.yml: file missing"]
    try:
        text = workflow.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as exc:
        return [f".github/workflows/release.yml: could not read: {exc}"]
    return [
        f".github/workflows/release.yml: {err}"
        for err in check_release_workflow_text(text)
    ]


def run_all(root: Path, env=None, tracked_files=None) -> list[str]:
    if env is None:
        env = os.environ
    errors: list[str] = []
    errors.extend(
        check_branch_name(
            env.get("GITHUB_EVENT_NAME"),
            env.get("GITHUB_HEAD_REF"),
        )
    )
    if tracked_files is None:
        try:
            tracked_files = git_tracked_files(root)
        except RuntimeError as exc:
            errors.append(str(exc))
            tracked_files = []
    errors.extend(check_platform_isolation(root, tracked_files))
    errors.extend(scan_production_chinese(root, tracked_files))
    errors.extend(check_release_notes(root))
    errors.extend(check_release_workflow(root))
    return errors


def main(argv=None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    unknown = [arg for arg in args if arg != "--notes-only"]
    if unknown:
        print("usage: check_standards.py [--notes-only]", file=sys.stderr)
        return 2
    notes_only = "--notes-only" in args
    root = REPO_ROOT
    if notes_only:
        errors = check_release_notes(root)
    else:
        errors = run_all(root)
    if errors:
        for error in errors:
            print(error, file=sys.stderr)
        return 1
    print("standards checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
