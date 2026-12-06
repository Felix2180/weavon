"""Tests of the zero-copy PyO3 native extension and ctypes fallback integration.

Run against native extension:
    WEAVON_EXPECT_BACKEND=native python3 -m unittest bindings/python/tests/test_native.py -v

Run against ctypes fallback:
    WEAVON_EXPECT_BACKEND=ctypes WEAVON_LIB_PATH=.../libweavon_c.dylib python3 -m unittest bindings/python/tests/test_native.py -v
"""

from __future__ import annotations

import concurrent.futures
import json
import os
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import weavon  # noqa: E402
from weavon import (  # noqa: E402
    CancelToken,
    Document,
    WeavonConvertError,
    WeavonError,
    WeavonInvalidArgError,
    ast as A,
)

SAMPLE_DOC = """---
title: Hello *Weavon*
author: Ada
draft: false
tags: [rust, python]
---

# Intro

Visit *world* via [docs](https://old.example/guide "Old") and `code`.

```python
print("hi")
```

> Quoted text.

- item one
- item two
"""


class BackendDetectionTest(unittest.TestCase):
    def test_backend_name(self) -> None:
        name = weavon.backend()
        self.assertIn(name, ("native", "ctypes"))
        expected = os.environ.get("WEAVON_EXPECT_BACKEND")
        if expected:
            self.assertEqual(name, expected)

    def test_version_matches(self) -> None:
        self.assertRegex(weavon.version(), r"^\d+\.\d+\.\d+")


class ManagedDocumentTest(unittest.TestCase):
    def test_parse_meta_blocks_json_and_render(self) -> None:
        doc = Document.parse(SAMPLE_DOC, "markdown")
        self.assertIsInstance(doc, Document)
        self.assertGreaterEqual(doc.blocks_len(), 5)

        meta = doc.meta()
        self.assertEqual(meta["title"], "Hello Weavon")
        self.assertEqual(meta["author"], "Ada")
        self.assertIs(meta["draft"], False)
        self.assertEqual(meta["tags"], ["rust", "python"])

        raw_json = doc.to_json()
        parsed = json.loads(raw_json)
        self.assertIn("pandoc-api-version", parsed)
        self.assertEqual(len(parsed["blocks"]), doc.blocks_len())
        self.assertEqual(doc.to_dict(), parsed)

        html = doc.to_format("html")
        self.assertIsInstance(html, str)
        self.assertIn('<h1 id="intro">Intro</h1>', html)
        self.assertIn("https://old.example/guide", html)

        docx = doc.to_format("docx")
        self.assertIsInstance(docx, bytes)
        self.assertTrue(docx.startswith(b"PK\x03\x04"))

    def test_parse_bytes_and_compat_mode(self) -> None:
        doc = Document.parse(b"# Title\n\n*ok*", "markdown", compat="pandoc-3.13")
        html = doc.to_format("html", compat="pandoc-3.13")
        self.assertIn("<em>ok</em>", html)

    def test_to_format_standalone_and_svg_math(self) -> None:
        doc = Document.parse("# Math\n\n$x^2 + y^2 = z^2$", "markdown")
        standalone = doc.to_format("html", standalone=True)
        self.assertIn("<!DOCTYPE html>", standalone)
        svg_html = doc.to_format("html", math="svg")
        self.assertIn("<svg", svg_html)
        conv_standalone = weavon.convert("# Hi", "html", "markdown", standalone=True)
        self.assertIn("<!DOCTYPE html>", conv_standalone)
        conv_svg = weavon.convert("$x^2$", "html", "markdown", math="svg")
        self.assertIn("<svg", conv_svg)
        parsed_standalone = Document.parse(
            "<html><head><title>Doc Title</title></head><body><p>Body</p></body></html>",
            "html",
            standalone=True,
        )
        self.assertEqual(parsed_standalone.meta().get("title"), "Doc Title")
        if weavon.backend() != "native":
            for call in (
                lambda: doc.to_format("html", read_file=lambda _p: None),
                lambda: doc.to_format("html", fetch=lambda _u: b""),
                lambda: doc.to_pdf(read_file=lambda _p: None),
                lambda: doc.to_pdf(fetch=lambda _u: b""),
                lambda: Document.parse("# Hi", "markdown", read_file=lambda _p: None),
                lambda: Document.parse("# Hi", "markdown", fetch=lambda _u: b""),
                lambda: weavon.convert("# Hi", "html", "markdown", read_file=lambda _p: None),
                lambda: weavon.convert_bytes("# Hi", "html", "markdown", fetch=lambda _u: b""),
            ):
                with self.assertRaises(weavon.CtypesUnsupportedOptionError) as ctx:
                    call()
                self.assertIsInstance(ctx.exception, NotImplementedError)
                self.assertIsInstance(ctx.exception, WeavonError)
            with self.assertRaises(WeavonInvalidArgError):
                doc.to_pdf(preset="not-a-preset")

    def test_to_pdf_with_options(self) -> None:
        doc = Document.parse("# Report\n\nBody paragraph.", "markdown")
        pdf = doc.to_pdf(preset="report", standard="pdf/ua-1", css="body { font-size: 11pt; }")
        self.assertIsInstance(pdf, bytes)
        self.assertTrue(pdf.startswith(b"%PDF-1.7"))
        self.assertTrue(pdf.rstrip().endswith(b"%%EOF"))
        self.assertIn(b"/StructTreeRoot", pdf)

    def test_doc_chunks_and_lint(self) -> None:
        doc = Document.parse("# Section A\n\nFirst paragraph.\n\n## Section B\n\n[broken](#missing)", "markdown")
        chunks = doc.chunks(max_tokens=512, overlap=0, clean=True)
        self.assertEqual([c["heading_path"] for c in chunks], [["Section A"], ["Section A", "Section B"]])
        findings = doc.lint()
        self.assertIsInstance(findings, list)
        self.assertTrue(any(f["code"] == "W005" for f in findings))


class SelectiveWalkTest(unittest.TestCase):
    def test_selective_walk_str_header_link_mutation(self) -> None:
        doc = Document.parse(SAMPLE_DOC, "markdown")
        visited_headers = []
        visited_links = []

        def on_str(node: dict):
            if node["c"] == "world":
                return {"t": "Str", "c": "WORLD"}
            return None

        def on_header(node: dict):
            visited_headers.append(node["c"][0])
            level, attr, inlines = node["c"]
            return {"t": "Header", "c": [level + 1, attr, inlines]}

        def on_link(node: dict):
            attr, inlines, target = node["c"]
            visited_links.append(target[0])
            new_url = target[0].replace("https://old.example", "https://new.example")
            return {"t": "Link", "c": [attr, inlines, [new_url, "Updated"]]}

        returned = doc.walk({"Str": on_str, "Header": on_header, "Link": on_link})
        self.assertIs(returned, doc)
        self.assertEqual(visited_headers, [1])
        self.assertEqual(visited_links, ["https://old.example/guide"])

        html = doc.to_format("html")
        self.assertIn('<h2 id="intro">Intro</h2>', html)
        self.assertIn("<em>WORLD</em>", html)
        self.assertIn('href="https://new.example/guide"', html)
        self.assertIn('title="Updated"', html)
        # Untouched nodes remain intact.
        self.assertIn("Quoted text.", html)
        self.assertIn("item two", html)

    def test_selective_walk_delete_splice_and_ast_nodes(self) -> None:
        doc = Document.parse("keep *drop* target\n\n```python\nremove_me()\n```\n\nend", "markdown")

        def on_emph(_node: dict):
            return []

        def on_str(node: dict):
            if node["c"] == "target":
                return [A.Str("target"), A.Space(), A.Code("spliced")]
            return None

        def on_codeblock(_node: dict):
            return []

        doc.walk({"Emph": on_emph, "Str": on_str, "CodeBlock": on_codeblock})
        html = doc.to_format("html")
        self.assertNotIn("drop", html)
        self.assertNotIn("remove_me", html)
        self.assertIn("target <code>spliced</code>", html)
        self.assertIn("<p>end</p>", html)

    def test_selective_walk_validation(self) -> None:
        doc = Document.parse("hello", "markdown")
        with self.assertRaises(ValueError):
            doc.walk({"NotARealNode": lambda n: None})
        with self.assertRaises(TypeError):
            doc.walk({"Str": "not_callable"})  # type: ignore[dict-item]
        with self.assertRaises(TypeError):
            doc.walk({"Str": lambda _n: 12345})

    def test_walk_reentrant_callback_fails_with_busy_no_deadlock(self) -> None:
        doc = Document.parse("# Title\n\nalpha beta", "markdown")
        before_json = doc.to_json()
        caught_errors: list[str] = []

        def reenter(_node: dict):
            for op in (
                lambda: doc.blocks_len(),
                lambda: doc.meta(),
                lambda: doc.to_json(),
                lambda: doc.to_format("html"),
                lambda: doc.walk({}),
            ):
                with self.assertRaises(WeavonConvertError) as ctx:
                    op()
                self.assertIn("busy", str(ctx.exception).lower())
                caught_errors.append(str(ctx.exception))
            return None

        doc.walk({"Str": reenter})
        self.assertGreaterEqual(len(caught_errors), 5)
        # Document remains healthy and unchanged after the walk.
        self.assertEqual(doc.blocks_len(), 2)
        self.assertEqual(doc.to_json(), before_json)

        # Uncaught re-entrant error propagates cleanly and restores the document.
        with self.assertRaises(WeavonConvertError) as ctx:
            doc.walk({"Str": lambda _n: doc.to_json()})
        self.assertIn("busy", str(ctx.exception).lower())
        self.assertEqual(doc.to_json(), before_json)

    def test_walk_atomic_rollback_on_callback_error(self) -> None:
        doc = Document.parse("alpha beta gamma delta\n\nsecond paragraph", "markdown")
        before_json = doc.to_json()
        before_html = doc.to_format("html")

        def fail_halfway(node: dict):
            if node["c"] == "alpha":
                return {"t": "Str", "c": "ALPHA"}
            if node["c"] == "beta":
                return []
            if node["c"] == "gamma":
                raise RuntimeError("boom mid-walk")
            return None

        with self.assertRaisesRegex(RuntimeError, "boom mid-walk"):
            doc.walk({"Str": fail_halfway})
        self.assertEqual(doc.to_json(), before_json)
        self.assertEqual(doc.to_format("html"), before_html)

        # Invalid return payload halfway through also rolls back atomically.
        def invalid_halfway(node: dict):
            if node["c"] == "alpha":
                return {"t": "Str", "c": "MUTATED"}
            if node["c"] == "gamma":
                return {"t": "HorizontalRule"}  # Block returned from an Inline callback.
            return None

        with self.assertRaises(TypeError):
            doc.walk({"Str": invalid_halfway})
        self.assertEqual(doc.to_json(), before_json)
        self.assertEqual(doc.to_format("html"), before_html)

        if weavon.backend() == "native":
            def malformed_str_halfway(node: dict):
                if node["c"] == "alpha":
                    return {"t": "Str", "c": "MUTATED"}
                if node["c"] == "gamma":
                    return {"t": "Str", "c": 999}
                return None

            with self.assertRaises(TypeError):
                doc.walk({"Str": malformed_str_halfway})
            self.assertEqual(doc.to_json(), before_json)
            self.assertEqual(doc.to_format("html"), before_html)

    def test_walk_bridge_budget_rejects_excessive_nodes_and_bytes(self) -> None:
        if weavon.backend() != "native":
            self.skipTest("AST bridge budget applies to the native PyO3 bridge")

        doc = Document.parse("alpha beta", "markdown")
        before_json = doc.to_json()

        # Single callback returning too many nodes (> 250_000).
        with self.assertRaisesRegex(ValueError, "budget"):
            doc.walk({"Str": lambda _n: [{"t": "Space"}] * 260_000})
        self.assertEqual(doc.to_json(), before_json)

        # Single callback returning a string exceeding the 32 MiB byte budget.
        with self.assertRaisesRegex(ValueError, "budget"):
            doc.walk({"Str": lambda _n: {"t": "Str", "c": "x" * (33 * 1024 * 1024)}})
        self.assertEqual(doc.to_json(), before_json)

        # Shared node budget accumulated across multiple callbacks (> 250_000 total).
        many_words = " ".join(f"w{i}" for i in range(300))
        big_doc = Document.parse(many_words, "markdown")
        big_before = big_doc.to_json()
        chunk_spaces = [{"t": "Space"}] * 1000
        with self.assertRaisesRegex(ValueError, "budget"):
            big_doc.walk({"Str": lambda _n: chunk_spaces})
        self.assertEqual(big_doc.to_json(), big_before)


class CancelProgressAndVirtualHostTest(unittest.TestCase):
    def test_cancel_token_stops_parse_render_and_convert(self) -> None:
        token = CancelToken()
        self.assertFalse(token.is_cancelled())
        token.cancel()
        self.assertTrue(token.is_cancelled())

        with self.assertRaises(WeavonConvertError) as ctx:
            Document.parse("# Hi", "markdown", cancel_token=token)
        self.assertIn("cancel", str(ctx.exception).lower())

        doc = Document.parse("# Hi", "markdown")
        with self.assertRaises(WeavonConvertError):
            doc.to_format("html", cancel_token=token)
        with self.assertRaises(WeavonConvertError):
            doc.to_pdf(cancel_token=token)
        with self.assertRaises(WeavonConvertError):
            weavon.convert("# Hi", "html", "markdown", cancel_token=token)

    def test_progress_callback_receives_events_and_can_cancel(self) -> None:
        events: list[dict] = []
        html = weavon.convert(
            "# Hello\n\nBody.",
            "html",
            "markdown",
            progress=lambda ev: events.append(ev),
        )
        self.assertIn("Hello", html)
        stages = [e["stage"] for e in events]
        self.assertIn("read", stages)
        self.assertIn("write", stages)

        # Cancel mid-pipeline when the read stage starts.
        token = CancelToken()
        seen: list[str] = []

        def cancel_on_read(ev: dict) -> None:
            seen.append(ev["stage"])
            if ev["stage"] == "read":
                token.cancel()

        with self.assertRaises(WeavonConvertError):
            weavon.convert("# Hello", "html", "markdown", cancel_token=token, progress=cancel_on_read)
        self.assertIn("read", seen)
        if weavon.backend() == "native":
            self.assertNotIn("write", seen)

    def test_virtual_read_file_host_callback(self) -> None:
        if weavon.backend() != "native":
            self.skipTest("virtual host callbacks run on the native PyO3 backend")

        vfs = {
            "chapter.md": b"## Included Chapter\n\nFrom virtual filesystem.\n",
        }
        requested: list[str] = []

        def read_file(path: str):
            requested.append(path)
            return vfs.get(path)

        doc = Document.parse(
            "# Book\n\n!include chapter.md\n",
            "markdown+x_include",
            read_file=read_file,
        )
        html = doc.to_format("html")
        self.assertIn("chapter.md", requested)
        self.assertIn("Included Chapter", html)
        self.assertIn("From virtual filesystem.", html)

        # Missing file in virtual host produces a WeavonConvertError.
        with self.assertRaises(WeavonConvertError):
            Document.parse("!include missing.md\n", "markdown+x_include", read_file=read_file)

        # Bytearray return values are supported cleanly.
        ba_doc = Document.parse(
            "!include ba.md\n",
            "markdown+x_include",
            read_file=lambda p: bytearray(b"## From ByteArray\n") if p == "ba.md" else None,
        )
        self.assertIn("From ByteArray", ba_doc.to_format("html"))

        # Oversized read_file payload (> 64 MiB restricted limit) is rejected before copy.
        oversized = bytearray(65 * 1024 * 1024)
        with self.assertRaises(WeavonConvertError):
            Document.parse(
                "!include huge.md\n",
                "markdown+x_include",
                read_file=lambda _p: oversized,
            )

    def test_reentrant_progress_and_shared_doc_threads_no_deadlock(self) -> None:
        if weavon.backend() != "native":
            self.skipTest("cross-thread GIL/mutex deadlock regression targets native backend")

        doc = Document.parse("# Shared\n\n" + ("hello world " * 200), "markdown")
        saw_busy = False

        def reentrant_progress(_ev: dict) -> None:
            nonlocal saw_busy
            with self.assertRaises(WeavonConvertError) as ctx:
                doc.blocks_len()
            self.assertIn("busy", str(ctx.exception).lower())
            saw_busy = True

        html = doc.to_format("html", progress=reentrant_progress)
        self.assertTrue(saw_busy)
        self.assertIn("Shared", html)

        # Concurrent threads touching the SAME Document while progress callbacks re-acquire GIL
        # must never deadlock (each concurrent call either succeeds or fails cleanly with "busy").
        def contend(i: int) -> None:
            for _ in range(15):
                try:
                    if i % 2 == 0:
                        doc.to_format("html", progress=lambda _ev: None)
                    else:
                        doc.blocks_len()
                        doc.meta()
                except WeavonConvertError as err:
                    self.assertIn("busy", str(err).lower())

        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            list(pool.map(contend, range(4)))
        self.assertGreaterEqual(doc.blocks_len(), 2)

    def test_gil_released_parallel_threads(self) -> None:
        if weavon.backend() != "native":
            self.skipTest("GIL release stress test targets native backend")

        def worker(i: int) -> tuple[str, bytes]:
            doc = Document.parse(f"# Doc {i}\n\nParagraph *{i}*.", "markdown")
            doc.walk({"Str": lambda n: {"t": "Str", "c": n["c"].upper()} if n["c"] == "Doc" else None})
            return doc.to_format("html"), doc.to_pdf()

        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            results = list(pool.map(worker, range(12)))
        for i, (html, pdf) in enumerate(results):
            self.assertIn(f"DOC {i}", html)
            self.assertTrue(pdf.startswith(b"%PDF-1.7"))

    def test_direct_native_module_exports(self) -> None:
        if weavon.backend() != "native":
            self.skipTest("requires native extension")
        from weavon import _native

        self.assertEqual(_native.version(), weavon.version())
        self.assertIn("<em>x</em>", _native.convert("*x*", "html", "markdown"))
        self.assertIn("{~~a~>b~~}", _native.diff("a", "b"))
        chunks = _native.chunk("# A\n\nbody", "markdown")
        self.assertEqual(chunks[0]["heading_path"], ["A"])
        findings = _native.lint("# A\n\n[x](#bad)", "markdown")
        self.assertEqual(findings[0]["code"], "W005")
        doc = _native.Document.parse("# Title", "markdown")
        self.assertEqual(doc.blocks_len(), 1)
        self.assertTrue(doc.to_pdf().startswith(b"%PDF-1.7"))


if __name__ == "__main__":
    unittest.main()
