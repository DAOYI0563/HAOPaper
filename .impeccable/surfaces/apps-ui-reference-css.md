---
version: 1
slug: "apps-ui-reference-css"
primary_target: "apps/ui/reference.css"
related_targets: ["apps/ui/overrides.css","apps/ui/reader.css","apps/ui/src/app.rs","apps/ui/src/actions.rs"]
---

# Surface Brief: HAOPaper Desktop Workbench

- **Scope:** Full 11-page desktop workbench (`apps/ui/reference.css`, `apps/ui/overrides.css`, `apps/ui/reader.css`, `apps/ui/src/app.rs`, `apps/ui/src/actions.rs`)
- **Mode:** Operate (single researcher, 8-12h/day local Windows Tauri 2 + WebView2 workstation)
- **User directive:** Redesign with strong independent aesthetic lead, incorporating modern Chromium web platform best practices from `GoogleChrome/modern-web-guidance-src`.

## Direction contract

- **THESIS:** Replace the stark 0px flat-wireframe "Score Desk" with a calm, tactile **Alabaster & Cobalt Research Atelier** — sculpted porcelain surfaces over tinted mineral ground, distinct recessed chrome rails, luminous emerald/cobalt/ochre/vermilion semantic state grammar, and modern Chromium CSS platform primitives (`light-dark()`, `oklch()`, container queries, `interpolate-size`, `text-wrap: balance/pretty`, `text-box`, `field-sizing: content`, `linear()` spring easing, `overscroll-behavior: contain`). Refuses both boxy gray spreadsheets and glowing dark sci-fi dashboards.
- **OWN-WORLD:** Light theme pairs warm-cool mineral alabaster (`oklch(96.8% 0.005 250)`) canvas, mist-slate (`oklch(94.6% 0.008 250)`) chrome rail, and porcelain (`oklch(99.6% 0.002 250)`) 12px rounded surfaces with deep cobalt-indigo (`oklch(48% 0.175 262)`) primary action/selection and emerald jade (`oklch(47% 0.135 162)`) live-run status. Dark theme uses deep obsidian-slate (`oklch(15.5% 0.014 258)`) canvas, recessed rail (`oklch(13.2% 0.013 258)`), lifted cards (`oklch(19.6% 0.015 258)`) with hairline top inner light, and luminous cobalt/emerald tokens unified via `light-dark()`.
- **STORY:** Within half a second of glancing at the window, the researcher reads the translucent sticky wayfinding header and sculpted 6-phase pipeline track to know current stage, run health, and whether human intervention is needed; secondary panels and the side assistant stay readable and restful for full-day sessions.
- **FIRST VIEWPORT:** 1440×900 desktop shell: compact 52px topbar, 224px mist-slate left rail with rounded pill active nav, wide mineral workspace anchored by translucent sticky header + segmented 6-phase pipeline bar + balanced 2-column Overview (Next Actions card + Current Research Question ledger) + 20-tile stage matrix, and 336px right AI assistant rail with distinct message bubbles and auto-sizing composer, over a 30px status footer with 6-segment progress spine.
- **FORM:** Candidate 5 ("Nordic Ceramic & Mineral Laboratory / Alabaster & Deep Slate-Cobalt Atelier") from the grounded 7-candidate list; seed:0ae347e33a25a5ac. Raises kept from challengers: modular spatial rhythm (crouwel-grid-specimen), color-coded compact status ticks without redundant labels (saville-catalog-sleeve), unmistakable sticky wayfinding hierarchy (terminal-yellow-wayfinding), and zero-motion stillness under `prefers-reduced-motion` (ikeda-datamatics).
- **FINISH:** unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
