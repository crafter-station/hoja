# @crafter/hoja

npm/Bun launcher for [hoja](https://hoja.crafter.run), the theme-aware terminal PDF, paper, and LaTeX reader for Ghostty and Rex.

## Install

```sh
bun add -g @crafter/hoja
# or
npm install -g @crafter/hoja
```

On first run, `hoja` downloads and SHA-256 verifies the prebuilt native Rust binary for your platform (macOS arm64/x64 or Linux x64/arm64) from [GitHub Releases](https://github.com/crafter-station/hoja/releases).

Then initialize PDFium and open any PDF:

```sh
hoja setup
hoja document.pdf
```

See the [main repository](https://github.com/crafter-station/hoja) and [hoja.crafter.run](https://hoja.crafter.run) for full documentation.
