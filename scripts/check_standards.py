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
            r"schim_pal::(?:macos|windows)\b|"
            r"schim_pal::\{[^}]*\b(?:macos|windows)\b"
        ),
    ),
    (
        "external_command",
        re.compile(r"/usr/bin/pbpaste|(?i:\bosascript\b|\bpowershell\b)"),
    ),
    ("extern_c_ffi", re.compile(r'\bextern\s+"C"')),
    ("libc", re.compile(r"\blibc\b")),
    ("std_os", re.compile(r"\bstd::os\b")),
    ("winit_platform", re.compile(r"\bwinit::platform\b")),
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
    ("crates/schim-app/src/ocr_worker.rs", "std_os"): 1,
    ("crates/schim-app/src/main.rs", "std_os"): 1,
    ("crates/schim-app/src/main.rs", "winit_platform"): 2,
    ("crates/schim-app/src/main.rs", "build_platform_hook"): 1,
    ("crates/schim-app/src/scroll_pin.rs", "winit_platform"): 1,
    ("crates/schim-app/build.rs", "build_platform_hook"): 10,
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
        path = root / rel
        if not path.is_file():
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as exc:
            errors.append(f"{rel}:1: could not read source: {exc}")
            continue
        for rule_id, pattern in PLATFORM_RULES:
            matches = list(pattern.finditer(text))
            if not matches:
                continue
            allowed = PLATFORM_WHITELIST.get((rel, rule_id), 0)
            if len(matches) > allowed:
                for match in matches[allowed:]:
                    line = text.count("\n", 0, match.start()) + 1
                    errors.append(
                        f"{rel}:{line}: forbidden platform pattern {rule_id} "
                        f"({match.group(0)!r}); allowed={allowed}, "
                        f"found={len(matches)}"
                    )
    return errors


class Token:
    __slots__ = ("kind", "text", "line", "value")

    def __init__(self, kind: str, text: str, line: int, value=None):
        self.kind = kind
        self.text = text
        self.line = line
        self.value = value


def tokenize_rust(src: str) -> list[Token]:
    tokens: list[Token] = []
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
        if raw_prefix:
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
                    )
                )
                continue

        str_start = None
        if c == '"':
            str_start = i
        elif c in ("b", "c") and i + 1 < n and src[i + 1] == '"':
            str_start = i + 1
        if str_start is not None:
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
                Token("string", src[str_start:j], start_line, "".join(chars))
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
            tokens.append(Token("ident", src[start:j], line, src[start:j]))
            i = j
            continue

        if c.isdigit():
            j = i
            while j < n and (src[j].isalnum() or src[j] in "._"):
                j += 1
            tokens.append(Token("number", src[i:j], line))
            i = j
            continue

        tokens.append(Token("punct", c, line, c))
        i += 1
    return tokens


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
    i = 0
    n = len(tokens)
    while i < n:
        tok = tokens[i]
        if tok.kind == "punct" and tok.text == "#":
            attr = _parse_attribute(tokens, i)
            if attr is not None:
                end, content, inner = attr
                if _is_test_attribute(content):
                    if inner:
                        return
                    i = _skip_item(tokens, end)
                    continue
                i = end
                continue
        if tok.kind == "string":
            yield tok
        i += 1


def scan_production_chinese(root: Path, tracked_files) -> list[str]:
    errors: list[str] = []
    occurrences: dict[tuple[str, str], list[int]] = {}
    for raw_rel in tracked_files:
        rel = str(raw_rel).replace("\\", "/")
        if not re.match(r"^crates/[^/]+/src/.*\.rs$", rel):
            continue
        if rel == "crates/schim-core/src/i18n.rs":
            continue
        path = root / rel
        if not path.is_file():
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as exc:
            errors.append(f"{rel}:1: could not read source: {exc}")
            continue
        tokens = tokenize_rust(text)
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
    cargo = root / "Cargo.toml"
    if not cargo.is_file():
        return None
    try:
        text = cargo.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError):
        return None
    for section in ("workspace.package", "package"):
        in_section = False
        for line in text.splitlines():
            stripped = line.strip()
            if stripped.startswith("[") and stripped.endswith("]"):
                in_section = stripped == f"[{section}]"
                continue
            if in_section:
                match = re.match(r'^[ \t]*version[ \t]*=[ \t]*"([^"]+)"', line)
                if match:
                    return match.group(1)
    return None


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


def validate_release_notes_text(text: str) -> list[str]:
    errors: list[str] = []
    if re.search(r"(?i)\bchore\s*:\s*bump\b", text):
        errors.append('contains "chore: bump" release noise')
    cleaned = strip_html_comments(text)
    sections = {"zh": [], "en": []}
    heading_count = {"zh": 0, "en": 0}
    current = None
    in_fence = False
    fence_char = None
    for raw in cleaned.splitlines():
        if in_fence:
            if fence_char and re.match(
                rf"^\s*{re.escape(fence_char)}{{3,}}\s*$", raw
            ):
                in_fence = False
                fence_char = None
            continue
        fence = re.match(r"^\s*(`{3,}|~{3,})", raw)
        if fence:
            in_fence = True
            fence_char = fence.group(1)[0]
            continue
        stripped = raw.strip()
        if stripped == "## 中文":
            heading_count["zh"] += 1
            current = "zh"
            continue
        if stripped == "## English":
            heading_count["en"] += 1
            current = "en"
            continue
        if stripped.startswith("## "):
            current = None
            continue
        if current is not None and stripped:
            sections[current].append(stripped)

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
        version = get_workspace_version(root)
    if not version:
        return ["Cargo.toml: missing [workspace.package] version"]
    notes_rel = Path("docs") / "releases" / f"v{version}.md"
    notes_path = root / notes_rel
    rel_display = notes_rel.as_posix()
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

    validate_idx = None
    gh_idx = None
    for idx, line in enumerate(region):
        if re.search(
            r"(?:scripts/check-standards\.sh|scripts/check_standards\.py)", line
        ) and "--notes-only" in line:
            if validate_idx is None:
                validate_idx = idx
        if re.search(r"\bgh\s+release\s+create\b", line) and gh_idx is None:
            gh_idx = idx
    if validate_idx is None:
        errors.append(
            "release.yml publish job must invoke scripts/check-standards.sh "
            "--notes-only before publishing"
        )
    if gh_idx is None:
        errors.append("release.yml publish job missing gh release create command")
        return errors
    if validate_idx is not None and validate_idx >= gh_idx:
        errors.append(
            "release.yml must validate release notes before gh release create"
        )

    cmd_parts: list[str] = []
    j = gh_idx
    while j < len(region):
        raw_line = region[j]
        stripped = raw_line.strip()
        if not stripped:
            if cmd_parts:
                break
            j += 1
            continue
        cmd_parts.append(stripped.rstrip("\\").strip())
        if not raw_line.rstrip().endswith("\\"):
            break
        j += 1
    command = " ".join(cmd_parts)
    notes_path_re = r"docs/releases/\$\{?GITHUB_REF_NAME\}?\.md"
    has_notes_file = re.search(r"--notes-file(?:\s+|=)", command)
    has_notes_path = re.search(notes_path_re, command)
    if not has_notes_file or not has_notes_path:
        errors.append(
            "release.yml gh release create must pass --notes-file "
            "docs/releases/$GITHUB_REF_NAME.md"
        )
    return errors


def check_release_workflow(root: Path) -> list[str]:
    workflow = root / ".github" / "workflows" / "release.yml"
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
