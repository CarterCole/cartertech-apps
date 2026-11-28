# PDF.js (vendored)

The PDF viewer of the file preview ([docs/files.md](../../../../docs/files.md), "PDF
preview"). Used as published; nothing here is edited, and no npm or bundler runs.

| | |
|---|---|
| Package | `pdfjs-dist` 6.5.438, by Mozilla and the PDF.js contributors |
| Source | <https://registry.npmjs.org/pdfjs-dist/-/pdfjs-dist-6.5.438.tgz> |
| Integrity | `sha512-vg8Pw1x+AFKy4AMDvhuWl5cOYV8d698UoEANoFFhc79hqXDnZQqnOXoxw3HG907WHOg1JYOvLhP756boddFxpA==` |
| Tarball SHA-256 | `7461aefcd27c4ef0dd76f9ca5760f09466eb6b3f934432670c12132e7b3d6faa` |
| Tarball size | 9,144,013 octets |
| Licence | Apache-2.0 ([LICENSE](LICENSE)); fonts, character maps and decoders have their own, beside them |
| Files | every file's SHA-256 is in [SHA256SUMS](SHA256SUMS) |

## What is taken

| Here | From the package | Why |
|---|---|---|
| `pdf.min.mjs`, `pdf.worker.min.mjs`, `pdf.renderer.min.mjs` | `legacy/build/` | the library, parsing and drawing; the build with polyfills for older browsers |
| `wasm/*_nowasm_fallback.js` and their licences | `wasm/` | JBIG2, CCITT and JPEG 2000 images in JavaScript |
| `standard_fonts/` | `standard_fonts/` | the standard 14 fonts, for PDFs that leave them out |
| `cmaps/` | `cmaps/` | character maps, for CJK text in fonts a PDF leaves out |
| `LICENSE` | the root | Apache-2.0 |

Left out on purpose: `pdf.sandbox` and QuickJS (which run a PDF's scripts), the viewer
and its CSS, the WebAssembly decoders (the frame's policy allows none), the CMYK colour
profile (used only with them), source maps, types and the other builds.

## Checking and updating

```bash
# The files here against SHA256SUMS (scripts/check.sh and scripts/build-web.sh run this):
scripts/vendor-pdfjs.sh --check
# The files here against the published tarball, which you download yourself:
scripts/vendor-pdfjs.sh --check pdfjs-dist-6.5.438.tgz
# Write them again from it:
scripts/vendor-pdfjs.sh pdfjs-dist-6.5.438.tgz
```

For another version, change `VERSION` and `INTEGRITY` in the script, run it, update this
page, and run `scripts/web-smoke.mjs`: the frame (`../../pdf/frame.js`) depends on
PDF.js's worker ports and text layer.
