# Weavon v0.2.0 launch and SEO operations checklist

This runbook covers the DNS cutover to `https://weavon.org`, search engine verification, IndexNow submission, AI crawler checks, and the Show HN launch sequence.

## 1. Custom domain DNS and GitHub Pages (`weavon.org`)

`site/CNAME` contains `weavon.org` and is published on every `.github/workflows/pages.yml` deploy. Configure these DNS records at your registrar before flipping GitHub Pages custom domain settings.

1. Add all four GitHub Pages apex `A` records for `weavon.org` (`@`):
   - `185.199.108.153`
   - `185.199.109.153`
   - `185.199.110.153`
   - `185.199.111.153`
2. Add all four GitHub Pages apex `AAAA` records for `weavon.org` (`@`):
   - `2606:50c0:8000::153`
   - `2606:50c0:8001::153`
   - `2606:50c0:8002::153`
   - `2606:50c0:8003::153`
3. Add a `CNAME` record for `www` pointing to `weavon.github.io.` so `www.weavon.org` redirects cleanly to `https://weavon.org`.
4. Open GitHub repository Settings, then Pages, confirm the custom domain is `weavon.org`, wait for the Let's Encrypt certificate to provision, and enable **Enforce HTTPS**.
5. Verify both redirects and installers live:

```sh
curl -sI https://weavon.org/ | grep -iE '^(HTTP/|content-type|cache-control)'
curl -sI https://weavon.github.io/weavon/ | grep -iE '^(HTTP/|location)'
curl -fsSL https://weavon.org/install.sh | head -n 5
curl -fsSL https://weavon.org/a8d3f6c2e9417b50d4f8c1e3a6b9072d.txt
```

## 2. Google Search Console

1. Add `https://weavon.org/` as a URL-prefix property (and `weavon.org` as a Domain property via DNS TXT).
2. Confirm `https://weavon.org/google2f74e80c9b2d96cd.html` returns HTTP 200 with `google-site-verification: google2f74e80c9b2d96cd.html`.
3. Submit `https://weavon.org/sitemap.xml` under Sitemaps (26 URLs).
4. Run URL Inspection and request indexing for the top landing pages:
   - `https://weavon.org/`
   - `https://weavon.org/playground.html`
   - `https://weavon.org/benchmarks.html`
   - `https://weavon.org/pandoc-rust.html`
   - `https://weavon.org/weavon-vs-carta.html`
   - `https://weavon.org/weavon-vs-ferrodoc.html`
   - `https://weavon.org/docx-to-markdown.html`
   - `https://weavon.org/pdf-to-markdown-rust.html`
   - `https://weavon.org/markitdown-alternative.html`
   - `https://weavon.org/weavon-mcp.html`
   - `https://weavon.org/weavon-lsp.html`
5. If `https://weavon.github.io/weavon/` was previously verified, open Settings, then Change of Address in GSC to notify Google of the domain move.

## 3. Bing Webmaster Tools and IndexNow

1. Verify `https://weavon.org` in Bing Webmaster Tools (import from Google Search Console or DNS TXT) and submit `https://weavon.org/sitemap.xml`.
2. Confirm the IndexNow key file is live at `https://weavon.org/a8d3f6c2e9417b50d4f8c1e3a6b9072d.txt`.
3. `.github/workflows/pages.yml` runs `python3 -B tools/site/indexnow_ping.py` automatically after every deploy. To trigger a manual ping right after DNS propagation:

```sh
python3 -B tools/site/indexnow_ping.py --dry-run
python3 -B tools/site/indexnow_ping.py
```

## 4. AI search and GEO checks

Confirm these machine-readable files return HTTP 200 on `https://weavon.org`:

- `https://weavon.org/robots.txt` (explicit `Allow: /` for Googlebot, Bingbot, GPTBot, OAI-SearchBot, ClaudeBot, PerplexityBot, Applebot, and others)
- `https://weavon.org/llms.txt`
- `https://weavon.org/llms-full.txt`
- `https://weavon.org/data/facts.json`
- `https://weavon.org/data/benchmarks-0.3.0.json`
- `https://weavon.org/data/latest.json`
- `https://weavon.org/feed.xml`
- `https://weavon.org/assets/og-card.png` (1200x630 PNG social card)

## 5. Show HN pre-flight checklist

1. **Test live WASM playground.** Load `https://weavon.org/` and `https://weavon.org/playground.html` in a fresh incognito window on desktop and mobile. Confirm `weavon_wasm.wasm` loads cleanly with HTTP 200, edits convert locally in milliseconds, and zero console errors appear.
2. **Test the `cmp` proof on a clean machine.** Run:
   ```sh
   curl -fsSL https://weavon.org/install.sh | sh
   cmp <(pandoc README.md -t html) <(weavon --compat=pandoc-3.14 README.md -t html) && echo same
   ```
3. **Use a plain factual title.** Example: `Show HN: Weavon 0.2.0, Pandoc 3.13 output in Rust, 15.3x to 49.7x faster, 9.26 MB binary` (link directly to `https://weavon.org/` or the GitHub repository, with the interactive browser workbench and live playground right in view).
4. **Post an honest first comment.** State the exact verified numbers (`65,891 of 65,937` conformance units, `46` deliberate differences, `15.3x to 49.7x` faster on quiet Apple Silicon ARM64 medians, `9.26 MB` single stripped binary linking 1 macOS dylib), mention up front where rivals win (Carta is 1.2 to 3.0 ms faster on highlighted `json-html` and `json-latex` because `weavon-highlight` compiles with `opt-level = "z"` for size; ferrodoc is 4.92 MB with narrower scope), and explain why `weavon setup --fonts` is opt-in for CJK and Arabic PDF packs.
5. **Confirm zero static regressions before publishing.**
   ```sh
   python3 -B tools/site/build_site.py --check
   python3 -m unittest tools/measure/test_site_seo.py -v
   ```
