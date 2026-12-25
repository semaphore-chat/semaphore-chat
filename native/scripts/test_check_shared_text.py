"""Tests for check-shared-text.py, on throwaway trees. Standard library only.

    python3 -m unittest discover -s native/scripts -p 'test_check_shared_text.py'
"""

import contextlib
import importlib.util
import io
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location(
    "check_shared_text", Path(__file__).with_name("check-shared-text.py")
)
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

RUST = "native/crates/semaphore-ui/src/view.rs"
KOTLIN = "native/android/app/src/main/java/a/View.kt"


class CheckSharedText(unittest.TestCase):
    def run_on(self, rust: str, kotlin: str, allowed: str = "", update: bool = False, extra=None):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {RUST: rust, KOTLIN: kotlin, check.ALLOWED: allowed, **(extra or {})}
            for name, text in files.items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text(text, encoding="utf-8")
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
                status = check.run(root, update)
            self.allowed_after = (root / check.ALLOWED).read_text(encoding="utf-8")
            return status, out.getvalue()

    def test_a_new_copy_fails_and_names_both_places(self):
        status, out = self.run_on(
            'fn f() {\n    label("Pick a channel on the left.");\n}',
            'val a = "Pick a channel on the left."',
        )
        self.assertEqual(status, 1)
        self.assertIn(f"{RUST}:2", out)
        self.assertIn(f"{KOTLIN}:1", out)
        self.assertIn("semaphore-core", out)

    def test_spelling_of_placeholders_quotes_and_joins_does_not_hide_a_copy(self):
        status, out = self.run_on(
            'fn f() { format!("You can\\u{2019}t remove {name} from \\\n     this call\\u{2026}"); }',
            'val a = "You can\'t remove ${user.name ?: "them"} " +\n    "from this call..."',
        )
        self.assertEqual(status, 1, out)
        self.assertIn("You can't remove {} from this call...", out)

    def test_a_listed_copy_passes(self):
        text = '"Pick a channel on the left."'
        status, out = self.run_on(
            f"const A: &str = {text};", f"val a = {text}", "# why\nPick a channel on the left.\n"
        )
        self.assertEqual(status, 0, out)

    def test_the_list_only_shrinks(self):
        allowed = "# why\nPick a channel on the left.\n"
        status, out = self.run_on("", 'val a = "Pick a channel on the left."', allowed)
        self.assertEqual(status, 1)
        self.assertIn("no longer typed in both", out)
        status, _ = self.run_on("", "val a = 1", allowed, update=True)
        self.assertEqual(status, 0)
        self.assertEqual(self.allowed_after, "# why\n")

    def test_update_never_adds_a_line(self):
        text = '"Pick a channel on the left."'
        status, _ = self.run_on(f"const A: &str = {text};", f"val a = {text}", update=True)
        self.assertEqual(status, 1)
        self.assertEqual(self.allowed_after, "")

    def test_what_no_user_reads_is_left_alone(self):
        text = '"the call was left while joining"'
        rust = (
            f"// {text}\nfn f() {{ tracing::warn!(%e, {text}); x.expect({text}); }}\n"
            f"#[cfg(test)]\nmod tests {{ fn t() {{ let c = '\"'; let s = {text}; }} }}\n"
        )
        status, out = self.run_on(
            rust,
            f"val a = {text}",
            extra={"native/crates/semaphore-ui/src/x/stories.rs": f"const A: &str = {text};"},
        )
        self.assertEqual(status, 0, out)

    def test_code_after_a_test_module_and_a_char_quote_is_still_read(self):
        status, _ = self.run_on(
            "#[cfg(test)]\nmod tests { const C: char = '}'; }\n"
            "fn f() { let q = '\"'; say(r#\"Pick a channel on the left.\"#); }",
            'val q = \'"\'\nval a = """Pick a channel on the left."""',
        )
        self.assertEqual(status, 1)

    def test_short_strings_are_not_sentences(self):
        status, out = self.run_on('const A: &str = "Try again {}";', 'val a = "Try again $x"')
        self.assertEqual(status, 0, out)

    def test_an_empty_tree_is_not_a_pass(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(check.run(Path(tmp)), 1)


if __name__ == "__main__":
    unittest.main()
