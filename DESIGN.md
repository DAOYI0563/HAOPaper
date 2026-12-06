---
name: HAOPaper 3 · 研究台
description: A three-screen research desk — first-run model card, home composer, and a three-pane project desk with a five-phase rail — built on the HAOPaper Rust backend with an editorial alabaster/pine-slate palette and offline KaTeX rendering.
colors:
  rail-light: "#14242b"
  canvas-light: "#f6f7f4"
  surface-light: "#ffffff"
  subtle-light: "#eef1ec"
  line-light: "#dde3de"
  text-light: "#152126"
  muted-light: "#55646b"
  primary-light: "#0f5c6e"
  accent-soft-light: "#e2f1f4"
  rail-dark: "#0c151a"
  canvas-dark: "#121c22"
  surface-dark: "#19262e"
  subtle-dark: "#21313b"
  line-dark: "#2a3d49"
  text-dark: "#e7eef0"
  muted-dark: "#95a8b0"
  primary-dark: "#2ea4be"
  accent-soft-dark: "#173640"
  viz-1-light: "#0f5c6e"
  viz-2-light: "#c4651d"
  viz-3-light: "#4e46a6"
  viz-4-light: "#2f7a53"
  viz-1-dark: "#3cc0db"
  viz-2-dark: "#f0974c"
  viz-3-dark: "#a49ef5"
  viz-4-dark: "#5ec28b"
typography:
  display:
    fontFamily: '"Noto Serif SC", "Source Han Serif SC", "Songti SC", Georgia, "Times New Roman", serif'
    fontSize: "22px"
    fontWeight: 650
  body:
    fontFamily: '"Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei", system-ui, sans-serif'
    fontSize: "13.5px"
    lineHeight: "1.65"
  mono:
    fontFamily: '"Cascadia Mono", Consolas, "JetBrains Mono", monospace'
---

# HAOPaper 3 Design System — 研究台

## Architecture: three screens
HAOPaper 3 replaces the 2.0 studio navigation with a single research desk (`apps/desk/`, React 19 + TypeScript + Vite + Lucide + KaTeX) running on the preserved Rust crates and the Tauri shell (`apps/desktop/`):

1. **First-run card (`ConfigCard`)**: a centered, two-column card that connects one model (OpenAI-compatible or Anthropic protocol) and an optional PDF parsing service (OXR / MinerU). Secrets stay on this machine. Shown only when no usable model is configured or the app is opened with `?first-run=1`.
2. **Home composer (`Home`)**: top bar, the five-phase legend, one large “你想研究什么？” composer with a brief and drag-and-drop PDF / Markdown intake, plus the list of existing projects to reopen.
3. **Desk (`Desk`)**: top bar with back/settings, a five-phase rail (读文献 → 找方向 → 推理论 → 跑仿真 → 打包成果) and three panes — the Shelf of papers and materials, the timeline of stage events, decisions and assistant chat, and the Viewer that renders records, artifacts and KaTeX Markdown.

## Visual & Accessibility Standards
- **Theme**: light and dark palettes follow the system `prefers-color-scheme`; the alabaster canvas, pine-slate rail and Prussian teal primary stay consistent across both.
- **Offline**: KaTeX CSS, JS and WOFF2 fonts ship under `apps/desktop/reading-assets/`; no CDN is used at runtime.
- **Accessibility & motion**: `:focus-visible` outlines, `aria-modal` dialogs, labelled panes and `prefers-reduced-motion` compliance.
- **Provenance**: assistant and record text renders clickable `haopaper://record/<id>/<rev>` citation chips through the shared `RichText` component.
- **Voice**: Chinese-first, plain-language status and error copy; advanced protocol details stay in the settings card.
