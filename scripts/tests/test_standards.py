import importlib.util
import io
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
_SPEC = importlib.util.spec_from_file_location(
    "check_standards", SCRIPTS_DIR / "check_standards.py"
)
assert _SPEC is not None and _SPEC.loader is not None
cs = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(cs)


def write_files(root: Path, files: dict) -> None:
    for rel, content in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")


def valid_notes(zh_body="中文正文。", en_body="English body.") -> str:
    return f"## 中文\n\n{zh_body}\n\n## English\n\n{en_body}\n"


VALID_WORKFLOW = """name: Release
on:
  push:
    tags: ["v*"]
jobs:
  publish:
    name: Publish
    runs-on: ubuntu-latest
    permissions:
      contents: write
    steps:
      - uses: actions/checkout@v7
        if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/')
        with:
          persist-credentials: false
      - name: Validate bilingual release notes
        if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/')
        run: bash scripts/check-standards.sh --notes-only
      - name: Publish release
        if: github.event_name == 'push' && github.ref_type == 'tag'
        run: |
          set -euo pipefail
          PRE=()
          gh release create "$GITHUB_REF_NAME" \\
            --repo "$GITHUB_REPOSITORY" \\
            release-out/*.dmg \\
            release-out/*.exe \\
            release-out/*.zip \\
            release-out/SHA256SUMS.txt \\
            --verify-tag --notes-file "docs/releases/$GITHUB_REF_NAME.md" "${PRE[@]}"
"""


class BranchNameTests(unittest.TestCase):
    def test_valid_branch_names(self):
        for name in [
            "feat/mac/menu-bar",
            "fix/win/ocr-hang",
            "chore/common/release-standards",
            "docs/common/readme-sync",
            "v1.0.x",
            "v12.34.x",
        ]:
            self.assertEqual(cs.check_branch_name("pull_request", name), [], name)

    def test_invalid_and_injection_branch_names(self):
        for bad in [
            "",
            "feat/mac/foo",
            "feat/macos/menu-bar",
            "feat/mac/menu-bar-extra-too-many-words",
            "Feat/mac/foo-bar",
            "feat/mac/foo_bar",
            "main",
            "v1.0",
            "feat/mac/foo-bar; rm -rf /",
            "feat/mac/foo-bar\n",
            "feat/mac/foo-bar --help",
        ]:
            self.assertTrue(
                cs.check_branch_name("pull_request", bad),
                f"expected branch rejection for {bad!r}",
            )

    def test_non_pr_events_skip_and_missing_head_ref_fails(self):
        self.assertEqual(cs.check_branch_name("push", None), [])
        self.assertEqual(cs.check_branch_name(None, None), [])
        self.assertTrue(cs.check_branch_name("pull_request", None))
        self.assertTrue(cs.check_branch_name("pull_request", ""))
        self.assertTrue(cs.check_branch_name("pull_request", "   "))


class PlatformIsolationTests(unittest.TestCase):
    def test_native_source_files_forbidden_in_schim_app(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            errors = cs.check_platform_isolation(
                root,
                [
                    "crates/schim-app/src/Stub.swift",
                    "crates/schim-app/src/Obj.m",
                    "crates/schim-app/src/Obj.mm",
                    "crates/schim-app/src/ok.rs",
                ],
            )
            self.assertTrue(any("Stub.swift" in e for e in errors))
            self.assertTrue(any("Obj.m" in e for e in errors))
            self.assertTrue(any("Obj.mm" in e for e in errors))

    def test_grouped_pal_native_alias_and_forbidden_commands(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "crates/schim-app/src/a.rs": (
                    "use schim_pal::{platform, windows};\n"
                    'fn f() { let _ = "powershell"; }\n'
                ),
                "crates/schim-app/src/b.rs": 'extern "C" fn f() {}\n',
                "crates/schim-app/src/c.rs": (
                    "const X: &str = \"/usr/bin/pbpaste\";\n"
                    'const Y: &str = "osascript";\n'
                ),
            }
            write_files(root, files)
            errors = cs.check_platform_isolation(root, list(files))
            joined = "\n".join(errors)
            self.assertIn("a.rs:1", joined)
            self.assertIn("pal_native_import", joined)
            self.assertIn("a.rs:2", joined)
            self.assertIn("external_command", joined)
            self.assertIn("b.rs:1", joined)
            self.assertIn("extern_c_ffi", joined)
            self.assertIn("c.rs:1", joined)
            self.assertIn("c.rs:2", joined)

    def test_legacy_whitelist_allows_exact_count_and_rejects_extra(self):
        rel = "crates/schim-app/src/scroll_pin.rs"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(
                root,
                {rel: "use winit::platform::macos::WindowAttributesExtMacOS;\n"},
            )
            self.assertEqual(cs.check_platform_isolation(root, [rel]), [])

            write_files(
                root,
                {
                    rel: (
                        "use winit::platform::macos::A;\n"
                        "use winit::platform::macos::B;\n"
                    )
                },
            )
            errors = cs.check_platform_isolation(root, [rel])
            self.assertEqual(len(errors), 1)
            self.assertIn("scroll_pin.rs:2", errors[0])
            self.assertIn("winit_platform", errors[0])

    def test_whitelisted_file_is_not_exempt_from_other_rules(self):
        rel = "crates/schim-app/src/main.rs"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(
                root,
                {
                    rel: (
                        "use winit::platform::macos::A;\n"
                        "use winit::platform::macos::B;\n"
                        'fn f() { let _ = "osascript"; }\n'
                    )
                },
            )
            errors = cs.check_platform_isolation(root, [rel])
            self.assertIn("main.rs:3", "\n".join(errors))
            self.assertIn("external_command", "\n".join(errors))

    def test_comments_do_not_count_against_platform_rules(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "crates/schim-app/src/comment.rs": (
                    "// libc::getpid()\n"
                    "/* powershell\n   osascript */\n"
                    "fn ok() {}\n"
                ),
                "crates/schim-app/src/scroll_pin.rs": (
                    "// winit::platform::macos::Fake\n"
                    "use winit::platform::macos::Real;\n"
                    "/* libc */\n"
                ),
            }
            write_files(root, files)
            self.assertEqual(
                cs.check_platform_isolation(root, list(files)), []
            )

    def test_nested_use_trees_and_aliases_are_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "crates/schim-app/src/std_group.rs": (
                    "use std::{os::fd::RawFd};\n"
                ),
                "crates/schim-app/src/pal_group.rs": (
                    "pub use schim_pal::{platform::{self, PlatformOcr}, windows as w};\n"
                ),
                "crates/schim-app/src/winit_group.rs": (
                    "use winit::{platform::macos::Fake as F};\n"
                ),
                "crates/schim-app/src/raw_group.rs": (
                    "use r#schim_pal::windows;\n"
                ),
            }
            write_files(root, files)
            joined = "\n".join(
                cs.check_platform_isolation(root, list(files))
            )
            self.assertIn("std_group.rs:1", joined)
            self.assertIn("std_os", joined)
            self.assertIn("pal_group.rs:1", joined)
            self.assertIn("pal_native_import", joined)
            self.assertIn("winit_group.rs:1", joined)
            self.assertIn("winit_platform", joined)
            self.assertIn("raw_group.rs:1", joined)
            self.assertIn("pal_native_import", joined)

    def test_use_tree_leaf_counts_and_multiline_use_masking(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            main_rel = "crates/schim-app/src/main.rs"
            multiline = (
                "use {\n"
                "    std::os::windows::fs::OpenOptionsExt,\n"
                "    std::path::Path,\n"
                "};\n"
            )
            write_files(root, {main_rel: multiline})
            self.assertEqual(
                cs.check_platform_isolation(root, [main_rel]), []
            )

            grouped_rel = "crates/schim-app/src/two.rs"
            grouped = (
                "use std::{os::windows::fs::OpenOptionsExt, "
                "os::windows::io::AsRawHandle};\n"
            )
            write_files(root, {grouped_rel: grouped})
            errors = cs.check_platform_isolation(root, [grouped_rel])
            self.assertEqual(len(errors), 2)
            self.assertTrue(
                any("std_os" in e and "found=2" in e for e in errors)
            )

    def test_precise_capture_use_does_not_mask_following_code(self):
        rel = "crates/schim-app/src/precise.rs"
        content = (
            "fn pid() -> impl Copy + use<> { "
            "let pid = unsafe { libc::getpid() }; pid }\n"
        )
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(root, {rel: content})
            errors = cs.check_platform_isolation(root, [rel])
            self.assertTrue(any("libc" in e for e in errors))
            self.assertIn(f"{rel}:1", "\n".join(errors))

    def test_symlink_and_traversal_paths_are_rejected(self):
        with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as outside:
            root = Path(tmp)
            outer = Path(outside)
            secret = outer / "secret.rs"
            secret.write_text('fn f() { let _ = "powershell"; }\n', encoding="utf-8")
            target_dir = root / "crates" / "schim-app" / "src"
            target_dir.mkdir(parents=True)
            (target_dir / "link.rs").symlink_to(secret)
            errors = cs.check_platform_isolation(
                root, ["crates/schim-app/src/link.rs"]
            )
            self.assertTrue(any("symbolic link" in e for e in errors))
            traversal = cs.check_platform_isolation(
                root, ["crates/schim-app/src/../../outside.rs"]
            )
            self.assertTrue(any("escapes" in e for e in traversal))


class HardcodedChineseTests(unittest.TestCase):
    def test_comments_and_tests_are_ignored_and_production_is_reported(self):
        rel = "crates/schim-app/src/sample.rs"
        content = "\n".join(
            [
                "// 中文注释",
                "/* 中文块注释 */",
                "#[cfg(test)]",
                "mod tests {",
                '    fn helper() { let _ = "中文"; }',
                "}",
                "#[test]",
                'fn t() { let _ = r#"中文"#; }',
                "fn production() {",
                '    let _ = format!("中文 {}", 1);',
                "}",
            ]
        )
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(root, {rel: content + "\n"})
            errors = cs.scan_production_chinese(root, [rel])
            self.assertEqual(len(errors), 1)
            self.assertIn(f"{rel}:10", errors[0])
            self.assertIn("中文", errors[0])

    def test_raw_strings_unicode_escapes_and_macros_are_detected(self):
        rel = "crates/schim-app/src/strings.rs"
        content = (
            'const A: &str = r#"中文"#;\n'
            'const B: &str = "\\u{4e2d}";\n'
            'const C: &str = format!("中文");\n'
        )
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(root, {rel: content})
            errors = cs.scan_production_chinese(root, [rel])
            line_numbers = {
                int(err.split(":")[1]) for err in errors if f"{rel}:" in err
            }
            self.assertEqual(line_numbers, {1, 2, 3})
            joined = "\n".join(errors)
            self.assertIn("中", joined)

    def test_whitelist_is_exact_and_not_file_wide(self):
        rel = "crates/schim-core/src/update.rs"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(
                root,
                {rel: 'const A: &str = "中文";\nconst B: &str = "其它中文";\n'},
            )
            errors = cs.scan_production_chinese(root, [rel])
            self.assertEqual(len(errors), 1)
            self.assertIn("update.rs:2", errors[0])
            self.assertIn("其它中文", errors[0])

            write_files(
                root,
                {rel: 'const A: &str = "中文";\nconst B: &str = "中文";\n'},
            )
            errors = cs.scan_production_chinese(root, [rel])
            self.assertEqual(len(errors), 1)
            self.assertIn("update.rs:2", errors[0])

    def test_non_test_attributes_are_scanned(self):
        rel = "crates/schim-app/src/attr.rs"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(
                root,
                {rel: '#[error("中文错误")]\nfn f() {}\n'},
            )
            errors = cs.scan_production_chinese(root, [rel])
            self.assertEqual(len(errors), 1)
            self.assertIn(f"{rel}:1", errors[0])
            self.assertIn("中文错误", errors[0])

    def test_inner_cfg_test_scope_restores_after_block(self):
        rel = "crates/schim-app/src/inner.rs"
        content = (
            "mod t {\n"
            "    #![cfg(test)]\n"
            '    const TEST: &str = "测试中文";\n'
            "}\n"
            'const PROD: &str = "生产中文";\n'
        )
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(root, {rel: content})
            errors = cs.scan_production_chinese(root, [rel])
            self.assertEqual(len(errors), 1)
            self.assertIn(f"{rel}:5", errors[0])
            self.assertIn("生产中文", errors[0])
            self.assertNotIn("测试中文", "\n".join(errors))

    def test_external_cfg_test_root_module_extra_rs_skipped(self):
        parent = "crates/schim-app/src/lib.rs"
        extra = "crates/schim-app/src/extra.rs"
        files = {
            parent: "#[cfg(test)]\nmod extra;\n",
            extra: 'const EXTRA: &str = "外部测试中文";\n',
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(root, files)
            self.assertEqual(
                cs.scan_production_chinese(root, list(files)), []
            )

    def test_external_cfg_test_root_module_extra_mod_skipped(self):
        parent = "crates/schim-app/src/lib.rs"
        extra_mod = "crates/schim-app/src/extra/mod.rs"
        files = {
            parent: "#[cfg(test)]\nmod extra;\n",
            extra_mod: 'const EXTRA_MOD: &str = "外部模块测试中文";\n',
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(root, files)
            self.assertEqual(
                cs.scan_production_chinese(root, list(files)), []
            )

    def test_external_cfg_test_non_root_module_only_skips_child_dir(self):
        parent = "crates/schim-app/src/foo.rs"
        child = "crates/schim-app/src/foo/update.rs"
        sibling = "crates/schim-app/src/update.rs"
        files = {
            parent: "#[cfg(test)]\nmod update;\n",
            child: 'const CHILD: &str = "子模块测试中文";\n',
            sibling: 'const SIBLING: &str = "兄弟模块中文";\n',
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(root, files)
            errors = cs.scan_production_chinese(root, list(files))
            self.assertEqual(len(errors), 1)
            self.assertIn(sibling, errors[0])
            self.assertIn("兄弟模块中文", errors[0])

    def test_external_cfg_test_inline_module_stack_and_prod_sibling(self):
        parent = "crates/schim-app/src/foo.rs"
        test_child = "crates/schim-app/src/foo/sub/update.rs"
        production = "crates/schim-app/src/foo/update.rs"
        files = {
            parent: (
                "pub mod update;\n"
                "mod sub {\n"
                "    #[cfg(test)]\n"
                "    mod update;\n"
                "}\n"
            ),
            test_child: 'const TEST_CHILD: &str = "内联子模块测试中文";\n',
            production: 'const PROD: &str = "生产更新模块中文";\n',
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(root, files)
            errors = cs.scan_production_chinese(root, list(files))
            self.assertEqual(len(errors), 1)
            self.assertIn(production, errors[0])
            self.assertIn("生产更新模块中文", errors[0])
            self.assertNotIn("内联子模块测试中文", "\n".join(errors))

    def test_c_raw_and_c_strings_are_detected(self):
        rel = "crates/schim-app/src/cstrings.rs"
        content = (
            'const A: &str = cr#"a"中文"b"#;\n'
            'const B: &str = c"中文";\n'
        )
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(root, {rel: content})
            errors = cs.scan_production_chinese(root, [rel])
            line_numbers = {
                int(err.split(":")[1]) for err in errors if f"{rel}:" in err
            }
            self.assertEqual(line_numbers, {1, 2})
            self.assertIn("中文", "\n".join(errors))

    def test_chinese_scanner_rejects_symlink_paths(self):
        with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as outside:
            root = Path(tmp)
            outer = Path(outside)
            secret = outer / "secret.rs"
            secret.write_text('const X: &str = "中文";\n', encoding="utf-8")
            target_dir = root / "crates" / "schim-app" / "src"
            target_dir.mkdir(parents=True)
            (target_dir / "link.rs").symlink_to(secret)
            errors = cs.scan_production_chinese(
                root, ["crates/schim-app/src/link.rs"]
            )
            self.assertTrue(any("symbolic link" in e for e in errors))

    def test_i18n_catalog_file_is_skipped(self):
        rel = "crates/schim-core/src/i18n.rs"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(root, {rel: 'const A: &str = "中文";\n'})
            self.assertEqual(cs.scan_production_chinese(root, [rel]), [])


class ReleaseNotesTests(unittest.TestCase):
    def test_valid_bilingual_notes_pass(self):
        self.assertEqual(cs.validate_release_notes_text(valid_notes()), [])

    def test_missing_duplicate_and_empty_sections_fail(self):
        self.assertTrue(
            any(
                "missing heading ## English" in e
                for e in cs.validate_release_notes_text("## 中文\n\n中文正文。\n")
            )
        )
        duplicate = (
            "## 中文\n\n中文正文。\n\n## 中文\n\n重复正文。\n\n"
            "## English\n\nEnglish body.\n"
        )
        self.assertTrue(
            any(
                "duplicate heading ## 中文" in e
                for e in cs.validate_release_notes_text(duplicate)
            )
        )
        empty_body = (
            "## 中文\n\n<!-- 中文注释 -->\n```text\n中文\n```\n\n"
            "## English\n\n<!-- English comment -->\n"
        )
        errors = cs.validate_release_notes_text(empty_body)
        self.assertTrue(any("Chinese section has no meaningful body" in e for e in errors))
        self.assertTrue(any("English section has no meaningful body" in e for e in errors))

    def test_chore_bump_and_pseudo_headings_fail(self):
        errors = cs.validate_release_notes_text(
            valid_notes(zh_body="- chore: bump version to 1.0.0\n- 中文正文。")
        )
        self.assertTrue(any('"chore: bump"' in e for e in errors))

        pseudo = "### 中文\n\n中文正文。\n\n## English\n\nEnglish body.\n"
        self.assertTrue(
            any(
                "missing heading ## 中文" in e
                for e in cs.validate_release_notes_text(pseudo)
            )
        )
        fenced_heading = (
            "```md\n## 中文\n```\n\n## English\n\nEnglish body.\n"
        )
        self.assertTrue(
            any(
                "missing heading ## 中文" in e
                for e in cs.validate_release_notes_text(fenced_heading)
            )
        )
        commented_heading = (
            "<!--\n## 中文\n-->\n\n## English\n\nEnglish body.\n"
        )
        self.assertTrue(cs.validate_release_notes_text(commented_heading))

    def test_html_comment_tail_and_fenced_heading_are_rejected(self):
        comment_tail = (
            "## 中文 <!--zh-->\n\n中文正文。\n\n## English\n\nEnglish body.\n"
        )
        self.assertTrue(cs.validate_release_notes_text(comment_tail))
        fenced = (
            "## 中文\n\n中文正文。\n\n```md\n## English\n```\n\n"
            "## English\n\nEnglish body.\n"
        )
        errors = cs.validate_release_notes_text(fenced)
        self.assertTrue(any("inside code fence" in e for e in errors))

    def test_fenced_and_multiline_comment_heading_variants_rejected(self):
        fenced_lower = (
            "## 中文\n\n中文正文。\n\n```md\n## english\n```\n\n"
            "## English\n\nEnglish body.\n"
        )
        errors = cs.validate_release_notes_text(fenced_lower)
        self.assertTrue(any("inside code fence" in e for e in errors))

        fenced_other = (
            "## 中文\n\n中文正文。\n\n```md\n## Other\n```\n\n"
            "## English\n\nEnglish body.\n"
        )
        errors = cs.validate_release_notes_text(fenced_other)
        self.assertTrue(any("inside code fence" in e for e in errors))

        comment_heading = (
            "## 中文\n\n中文正文。\n\n<!--\n## 中文\n-->\n\n"
            "## English\n\nEnglish body.\n"
        )
        errors = cs.validate_release_notes_text(comment_heading)
        self.assertTrue(any("inside HTML comment" in e for e in errors))

        top_case_variant = (
            "## 中文\n\n中文正文。\n\n## english\n\nEnglish body.\n"
        )
        errors = cs.validate_release_notes_text(top_case_variant)
        self.assertTrue(any("unexpected level-2 heading" in e for e in errors))

    def test_long_fence_not_closed_by_shorter_fence(self):
        text = (
            "~~~~\n"
            "~~~\n"
            "## 中文\n"
            "## English\n"
            "~~~~\n"
            "\n"
            "## 中文\n\n中文正文。\n\n## English\n\nEnglish body.\n"
        )
        errors = cs.validate_release_notes_text(text)
        self.assertTrue(
            any(
                "inside code fence" in e and "## 中文" in e for e in errors
            )
        )
        self.assertTrue(
            any(
                "inside code fence" in e and "## English" in e for e in errors
            )
        )

    def test_single_quote_toml_with_comments_and_symlink_notes_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(
                root,
                {
                    "Cargo.toml": (
                        "[workspace.package] # comment\n"
                        "version = '1.0.0-alpha.1' # trailing comment\n"
                    ),
                    "docs/releases/v1.0.0-alpha.1.md": valid_notes(),
                },
            )
            self.assertEqual(cs.get_workspace_version(root), "1.0.0-alpha.1")
            self.assertEqual(cs.check_release_notes(root), [])

        with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as outside:
            root = Path(tmp)
            outer = Path(outside)
            notes_target = outer / "outside-notes.md"
            notes_target.write_text(valid_notes(), encoding="utf-8")
            write_files(
                root,
                {"Cargo.toml": '[workspace.package]\nversion = "1.0.0-alpha.1"\n'},
            )
            docs_dir = root / "docs" / "releases"
            docs_dir.mkdir(parents=True)
            (docs_dir / "v1.0.0-alpha.1.md").symlink_to(notes_target)
            errors = cs.check_release_notes(root)
            self.assertTrue(any("symbolic link" in e for e in errors))

    def test_wrong_or_missing_release_file_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(
                root,
                {
                    "Cargo.toml": '[workspace.package]\nversion = "2.0.0"\n',
                    "docs/releases/v1.0.0.md": valid_notes(),
                },
            )
            errors = cs.check_release_notes(root)
            self.assertTrue(
                any("docs/releases/v2.0.0.md" in e and "missing" in e for e in errors)
            )
            write_files(root, {"docs/releases/v2.0.0.md": valid_notes()})
            self.assertEqual(cs.check_release_notes(root), [])


class ReleaseWorkflowTests(unittest.TestCase):
    def test_valid_workflow_passes_and_ignores_comments(self):
        self.assertEqual(cs.check_release_workflow_text(VALID_WORKFLOW), [])
        with_comment = VALID_WORKFLOW.replace(
            "      - name: Validate bilingual release notes",
            "      # old --generate-notes is intentionally removed\n"
            "      - name: Validate bilingual release notes",
        )
        self.assertEqual(cs.check_release_workflow_text(with_comment), [])

    def test_generate_notes_regression_is_rejected(self):
        bad = VALID_WORKFLOW.replace(
            '--verify-tag --notes-file "docs/releases/$GITHUB_REF_NAME.md"',
            '--verify-tag --generate-notes',
        )
        errors = cs.check_release_workflow_text(bad)
        self.assertTrue(any("--generate-notes" in e for e in errors))
        commented = VALID_WORKFLOW.replace(
            '--verify-tag --notes-file "docs/releases/$GITHUB_REF_NAME.md" "${PRE[@]}"',
            '--verify-tag --notes-file "docs/releases/$GITHUB_REF_NAME.md" '
            '"${PRE[@]}" # --generate-notes',
        )
        self.assertEqual(cs.check_release_workflow_text(commented), [])

    def test_validation_must_run_before_publish_and_use_notes_file(self):
        no_validation = VALID_WORKFLOW.replace(
            "      - name: Validate bilingual release notes\n"
            "        if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/')\n"
            "        run: bash scripts/check-standards.sh --notes-only\n",
            "",
        )
        self.assertTrue(
            any(
                "check-standards.sh --notes-only" in e
                for e in cs.check_release_workflow_text(no_validation)
            )
        )
        commented_validation = no_validation.replace(
            "      - name: Publish release",
            "      # bash scripts/check-standards.sh --notes-only\n"
            "      - name: Publish release",
        )
        self.assertTrue(
            any(
                "check-standards.sh --notes-only" in e
                for e in cs.check_release_workflow_text(commented_validation)
            )
        )
        after_publish = (
            VALID_WORKFLOW.replace(
                "      - name: Validate bilingual release notes\n"
                "        if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/')\n"
                "        run: bash scripts/check-standards.sh --notes-only\n",
                "",
            )
            + "      - name: Late validation\n"
            "        run: bash scripts/check-standards.sh --notes-only\n"
        )
        self.assertTrue(
            any(
                "before gh release create" in e
                for e in cs.check_release_workflow_text(after_publish)
            )
        )
        wrong_path = VALID_WORKFLOW.replace(
            "--notes-file \"docs/releases/$GITHUB_REF_NAME.md\"",
            "--notes-file \"docs/releases/other.md\"",
        )
        self.assertTrue(
            any(
                "--notes-file" in e
                for e in cs.check_release_workflow_text(wrong_path)
            )
        )

    def test_echo_fake_validation_and_if_false_or_blocking_if_rejected(self):
        fake = VALID_WORKFLOW.replace(
            "        run: bash scripts/check-standards.sh --notes-only",
            "        run: echo bash scripts/check-standards.sh --notes-only",
        )
        self.assertTrue(
            any(
                "must actually invoke" in e
                for e in cs.check_release_workflow_text(fake)
            )
        )
        if_false = VALID_WORKFLOW.replace(
            "        if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/')\n"
            "        run: bash scripts/check-standards.sh --notes-only",
            "        if: false\n"
            "        run: bash scripts/check-standards.sh --notes-only",
        )
        self.assertTrue(
            any(
                "if: false" in e
                for e in cs.check_release_workflow_text(if_false)
            )
        )
        blocking = VALID_WORKFLOW.replace(
            "        if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/')\n"
            "        run: bash scripts/check-standards.sh --notes-only",
            "        if: github.event_name == 'workflow_dispatch'\n"
            "        run: bash scripts/check-standards.sh --notes-only",
        )
        self.assertTrue(
            any(
                "may block tag publish" in e
                for e in cs.check_release_workflow_text(blocking)
            )
        )

    def test_gh_args_must_keep_verify_tag_and_strict_notes_file(self):
        no_verify = VALID_WORKFLOW.replace(
            "--verify-tag --notes-file", "--notes-file"
        )
        self.assertTrue(
            any(
                "--verify-tag" in e
                for e in cs.check_release_workflow_text(no_verify)
            )
        )
        bypass = VALID_WORKFLOW.replace(
            '--verify-tag --notes-file "docs/releases/$GITHUB_REF_NAME.md"',
            "--verify-tag --notes-file other.md "
            "--title docs/releases/$GITHUB_REF_NAME.md",
        )
        errors = cs.check_release_workflow_text(bypass)
        self.assertTrue(any("--notes-file" in e for e in errors))

    def test_fake_gh_continue_on_error_and_single_quote_notes_rejected(self):
        fake_gh = VALID_WORKFLOW.replace(
            'gh release create "$GITHUB_REF_NAME"',
            'echo gh release create "$GITHUB_REF_NAME"',
        )
        self.assertTrue(
            any(
                "gh release create" in e
                for e in cs.check_release_workflow_text(fake_gh)
            )
        )
        coe_true = VALID_WORKFLOW.replace(
            "        run: bash scripts/check-standards.sh --notes-only",
            "        continue-on-error: true\n"
            "        run: bash scripts/check-standards.sh --notes-only",
        )
        self.assertTrue(
            any(
                "continue-on-error" in e
                for e in cs.check_release_workflow_text(coe_true)
            )
        )
        coe_expr = VALID_WORKFLOW.replace(
            "        run: bash scripts/check-standards.sh --notes-only",
            "        continue-on-error: ${{ true }}\n"
            "        run: bash scripts/check-standards.sh --notes-only",
        )
        self.assertTrue(
            any(
                "continue-on-error" in e
                for e in cs.check_release_workflow_text(coe_expr)
            )
        )
        single_sep = VALID_WORKFLOW.replace(
            '--verify-tag --notes-file "docs/releases/$GITHUB_REF_NAME.md"',
            "--verify-tag --notes-file 'docs/releases/$GITHUB_REF_NAME.md'",
        )
        self.assertTrue(
            any(
                "--notes-file" in e
                for e in cs.check_release_workflow_text(single_sep)
            )
        )
        single_eq = VALID_WORKFLOW.replace(
            '--verify-tag --notes-file "docs/releases/$GITHUB_REF_NAME.md"',
            "--verify-tag --notes-file='docs/releases/$GITHUB_REF_NAME.md'",
        )
        self.assertTrue(
            any(
                "--notes-file" in e
                for e in cs.check_release_workflow_text(single_eq)
            )
        )

    def test_gh_command_with_env_and_exec_is_accepted(self):
        env_exec = VALID_WORKFLOW.replace(
            'gh release create "$GITHUB_REF_NAME"',
            'GH_TOKEN=x exec gh release create "$GITHUB_REF_NAME"',
        )
        self.assertEqual(cs.check_release_workflow_text(env_exec), [])

    def test_missing_publish_job_fails(self):
        errors = cs.check_release_workflow_text("name: Release\njobs:\n  build:\n")
        self.assertTrue(any("missing publish job" in e for e in errors))


class IntegrationTests(unittest.TestCase):
    def test_run_all_and_notes_only_cli_in_temp_repo(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_files(
                root,
                {
                    "Cargo.toml": '[workspace.package]\nversion = "1.0.0-alpha.1"\n',
                    "docs/releases/v1.0.0-alpha.1.md": valid_notes(),
                    ".github/workflows/release.yml": VALID_WORKFLOW,
                },
            )
            env = {
                "GITHUB_EVENT_NAME": "pull_request",
                "GITHUB_HEAD_REF": "chore/common/release-standards",
            }
            self.assertEqual(cs.run_all(root, env=env, tracked_files=[]), [])
            self.assertEqual(cs.check_release_notes(root), [])

            with mock.patch.object(cs, "REPO_ROOT", root):
                out, err = io.StringIO(), io.StringIO()
                with redirect_stdout(out), redirect_stderr(err):
                    code = cs.main(["--notes-only"])
                self.assertEqual(code, 0, err.getvalue())
                self.assertIn("standards checks passed", out.getvalue())

                write_files(
                    root,
                    {"docs/releases/v1.0.0-alpha.1.md": "## 中文\n\n中文。\n"},
                )
                out, err = io.StringIO(), io.StringIO()
                with redirect_stdout(out), redirect_stderr(err):
                    code = cs.main(["--notes-only"])
                self.assertEqual(code, 1)
                self.assertIn("missing heading ## English", err.getvalue())

    def test_main_rejects_unknown_arguments(self):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = cs.main(["--bogus"])
        self.assertEqual(code, 2)
        self.assertIn("usage", err.getvalue())


if __name__ == "__main__":
    unittest.main()
