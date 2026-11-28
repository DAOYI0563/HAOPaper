---
name: HAOPaper · Alabaster & Cobalt Research Atelier
description: Sculpted porcelain surfaces over mineral ground, recessed slate chrome, cobalt/emerald/ochre/vermilion semantics, built on modern Chromium CSS primitives.
colors:
  canvas: "oklch(96.6% 0.005 252)"
  surface: "oklch(99.6% 0.002 252)"
  surface-raised: "oklch(100% 0 0)"
  subtle: "oklch(95.2% 0.007 252)"
  shell: "oklch(94.4% 0.009 252)"
  shell-line: "oklch(87.5% 0.012 252)"
  shell-text: "oklch(21% 0.02 256)"
  shell-muted: "oklch(44.5% 0.018 255)"
  shell-hover: "oklch(90.6% 0.012 252)"
  text: "oklch(21% 0.02 256)"
  muted: "oklch(43.5% 0.018 255)"
  faint: "oklch(49.5% 0.016 255)"
  line: "oklch(89.2% 0.01 252)"
  rule-strong: "oklch(79% 0.014 252)"
  control-line: "oklch(81.5% 0.014 252)"
  primary: "oklch(48% 0.175 262)"
  primary-hover: "oklch(42% 0.18 262)"
  on-primary: "oklch(99% 0.004 260)"
  tint: "oklch(94.6% 0.024 260)"
  tint-text: "oklch(38.5% 0.155 262)"
  live: "oklch(46.5% 0.135 162)"
  live-bg: "oklch(94% 0.032 162)"
  live-text: "oklch(36% 0.115 162)"
  amber: "oklch(47.5% 0.13 68)"
  amber-bg: "oklch(95.5% 0.032 82)"
  red: "oklch(48.5% 0.185 24)"
  red-hover: "oklch(41% 0.185 24)"
  red-bg: "oklch(95.2% 0.028 24)"
  plot-muted: "oklch(55% 0.02 252)"
  canvas-dark: "oklch(15.2% 0.014 258)"
  surface-dark: "oklch(19.4% 0.015 258)"
  surface-raised-dark: "oklch(22.4% 0.016 258)"
  subtle-dark: "oklch(23.2% 0.016 258)"
  shell-dark: "oklch(12.8% 0.013 258)"
  shell-line-dark: "oklch(26% 0.018 258)"
  shell-text-dark: "oklch(93.5% 0.008 250)"
  shell-muted-dark: "oklch(73% 0.016 252)"
  shell-hover-dark: "oklch(19.5% 0.017 258)"
  text-dark: "oklch(94.2% 0.008 250)"
  muted-dark: "oklch(75.5% 0.015 252)"
  faint-dark: "oklch(67.5% 0.015 252)"
  line-dark: "oklch(27.5% 0.017 258)"
  rule-strong-dark: "oklch(37% 0.018 258)"
  control-line-dark: "oklch(34.5% 0.018 258)"
  primary-dark: "oklch(72% 0.145 258)"
  primary-hover-dark: "oklch(79% 0.125 258)"
  on-primary-dark: "oklch(15% 0.025 260)"
  tint-dark: "oklch(25.5% 0.048 260)"
  tint-text-dark: "oklch(87% 0.085 258)"
  live-dark: "oklch(74% 0.135 162)"
  live-bg-dark: "oklch(25% 0.045 162)"
  live-text-dark: "oklch(86.5% 0.085 162)"
  amber-dark: "oklch(80% 0.135 78)"
  amber-bg-dark: "oklch(26% 0.042 75)"
  red-dark: "oklch(73% 0.165 22)"
  red-hover-dark: "oklch(81% 0.14 22)"
  red-bg-dark: "oklch(26% 0.055 22)"
  plot-muted-dark: "oklch(64% 0.02 252)"
typography:
  display:
    fontFamily: '"Segoe UI Variable Text", "Segoe UI Variable", "Microsoft YaHei UI", "Microsoft YaHei", "PingFang SC", system-ui, sans-serif'
    fontSize: "22px"
    fontWeight: 700
    lineHeight: 1.28
    letterSpacing: "-0.02em"
  body:
    fontFamily: '"Segoe UI Variable Text", "Segoe UI Variable", "Microsoft YaHei UI", "Microsoft YaHei", "PingFang SC", system-ui, sans-serif'
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.65
  mono:
    fontFamily: '"Cascadia Code", "Cascadia Mono", "SFMono-Regular", Consolas, monospace'
    fontSize: "0.93em"
  ramp-10-5:
    fontSize: "10.5px"
  ramp-11:
    fontSize: "11px"
  ramp-11-5:
    fontSize: "11.5px"
  ramp-12:
    fontSize: "12px"
  ramp-12-5:
    fontSize: "12.5px"
  ramp-13:
    fontSize: "13px"
  ramp-13-5:
    fontSize: "13.5px"
  ramp-14:
    fontSize: "14px"
  ramp-14-5:
    fontSize: "14.5px"
  ramp-15:
    fontSize: "15px"
  ramp-15-5:
    fontSize: "15.5px"
  ramp-16:
    fontSize: "16px"
  ramp-19:
    fontSize: "19px"
  ramp-20:
    fontSize: "20px"
  ramp-21:
    fontSize: "21px"
  ramp-22:
    fontSize: "22px"
  ramp-24:
    fontSize: "24px"
rounded:
  micro: "6px"
  control: "8px"
  surface: "12px"
  float: "16px"
  pill: "999px"
spacing:
  top-bar: "52px"
  foot-strip: "30px"
  sidebar-width: "224px"
  panel-padding: "18px"
---

# Design System: HAOPaper · Alabaster & Cobalt Research Atelier

## Overview

HAOPaper serves a single researcher operating a local Windows desktop workstation (`Tauri 2 + WebView2 + Leptos 0.8 + Tailwind 4`) for 8–12 hours a day. The UI follows an **Alabaster & Cobalt Research Atelier** visual language designed for calm long-session readability, unmistakable run-state wayfinding, and modern Chromium web-platform standards inspired by `GoogleChrome/modern-web-guidance-src`.

### Core Principles

1. **Three-tier tonal hierarchy**: recessed mist-slate chrome (`--shell`) frames a calm mineral paper workspace (`--canvas`) and crisp porcelain content surfaces (`--surface`), eliminating flat wireframe cages in both light and dark modes.
2. **Perceptual `oklch()` + `light-dark()` tokens**: every semantic color is defined once on `:root` via CSS `light-dark(oklch(...), oklch(...))`, paired with `color-scheme: light | dark` and `color-mix(in oklch, ...)` for derived hover, border, and tint states.
3. **Strict semantic color separation**:
   - **Cobalt-Indigo (`--primary`)**: active navigation, primary buttons, selected tabs, focus rings, data series.
   - **Emerald Jade (`--live`)**: active running pipeline stage, live pulse indicator, running stage tile.
   - **Warm Ochre (`--amber`)**: pending review, notices, favorites.
   - **Vermilion Crimson (`--red`)**: critical failures, attention cues, destructive outline buttons.
4. **Sculpted geometry scale (`6 / 8 / 12 / 16 / 999px`)**: `12px` panels, `8px` controls and tiles, `6px` micro badges, `16px` floating dialogs, `999px` status pills and progress ticks.
5. **Single elevation discipline**: resting panels separate through tonal contrast and `1px solid var(--line)` hairlines (plus subtle top inner sheen in dark mode); `--shadow` belongs exclusively to floating overlays (`dialog`, `.app-dialog`, `.toast`, reader popovers, and mobile drawer).

## Modern Web Platform Standards Applied

Derived from `GoogleChrome/modern-web-guidance-src` for Chromium / WebView2 Evergreen:

- **Dark mode & perceptual color ramps**: `<meta name="color-scheme" content="light dark">`, `:root { color-scheme: light }`, `[data-theme="dark"] { color-scheme: dark }`, `light-dark()`, `oklch()`, and `color-mix(in oklch, ...)`.
- **Smooth native accordions**: `:root { interpolate-size: allow-keywords }` + `details::details-content` with `transition-behavior: allow-discrete`.
- **Top-layer & modal transitions**: `@starting-style` entrance animations + `overscroll-behavior: contain` on scrollable panes and modal backdrops.
- **Container queries**: `container-type: inline-size` on `.workspace-main`, `.panel`, and `.chat` so `.stats`, `.form-grid`, `.provider-row`, and forms adapt to their container width.
- **Typographic legibility & optical alignment**: `text-wrap: balance` on headings/table headers, `text-wrap: pretty` on body prose, `font-variant-numeric: tabular-nums` on numeric fields, and `@supports (text-box: trim-both cap alphabetic)` on badges/pills.
- **Auto-sizing form controls & IME safety**: `field-sizing: content` on chat/form textareas, global `accent-color: var(--primary)`, and `!ev.is_composing()` guards on Enter-to-submit inputs (`PaperRow`, `TagManager`, `Chat`).
- **Rendering performance & preferences**: `content-visibility: auto; contain-intrinsic-size: auto 76px` on `.record-row`, `scrollbar-gutter: stable`, `@media (prefers-contrast: more)`, `@media (forced-colors: active)`, and `@media (prefers-reduced-motion: reduce)`.

## Signature Components & Magpie-Inspired Motion

- **Functional 3-Tier Navigation Rail (`.sidebar`)**: `研究流程` (6 core pipeline stages) → `探索与演化` (Branches / Policies) → pinned footer (`项目管理` with live count badge, `备份与历史`, `模型与服务` with `Ctrl+,` hint, and workspace status dot).
- **Smooth Motion Engine (`apps/ui/js/motion.js`)**:
  - **Spring-physics sidebar active pill (`.nav-top-hl`)**: critically damped SwiftUI-style spring (`response: 0.36, damping: 0.88`) that sets off on `pointerdown` and redirects mid-flight with preserved velocity.
  - **Pointer-tracking sidebar torchlight (`.navlamp`)**: radial gradient illumination following pointer X along hovered labels & icons (auto-disabled on touch and `prefers-reduced-motion`).
  - **Gliding segmented tab thumb (`.tabs > .tab-thumb`)**: Web Animations API glide (`240ms`, `cubic-bezier(.32, .72, 0, 1)`) across all `.tabs` bars.
  - **Collapsible & draggable split panes (`.pane-toggle`, `.pane-edge`)**: topbar left/right pane toggles (`Ctrl+Shift+S` / `Ctrl+Shift+A`) + draggable edges persisted in `localStorage` (double-click to reset) + topbar `←` history back button.
  - **Subtle view crossfade (`.page-stage`)**: 190ms opacity + 5px settle on page navigation without blocking interaction.
- **Sticky Wayfinding Header (`.page-heading`)**: crisp opaque mineral ground header anchoring the live pill `.heading-cue`, page title, project subtitle, and run controls across scroll with zero bleed-through.
- **6-Phase Pipeline Track (`.stage-strip`)**: continuous porcelain capsule strip with circular phase numbers, cobalt-tinted completed connectors, and emerald-highlighted active stage; stays ordered first (`order: -1`) even on narrow viewports.
- **20-Tile Stage Matrix (`.stage-board`)**: tactile rounded tiles with status dot indicators (`done`, `now`, `cue`, `not_started`), 5 columns on wide Overview (`>= 1400px`), 4/2/1 responsive steps below.
- **Segmented Tabs (`.tabs`)**: recessed chrome track with white/raised active tab pill (`aria-pressed="true"`), cobalt label, and crisp hairline border.
- **Persistent AI Assistant (`.chat`)**: recessed header/footer, cobalt-tinted user message bubbles, clean open assistant prose, quick suggestion pills, and auto-expanding composer box.
- **6-Tick Footer Spine (`.footer-staff`)**: compact pill-tick summary mirroring the 6 pipeline phases.

## Build & Verification

- Stylesheet build: `npm run css` (Tailwind v4 CLI compiles `apps/ui/input.css` -> `apps/ui/style.css`).
- Full UI + WASM build: `npm run ui:build`.
- Visual regression screenshots: `node scripts/ui-shot.mjs --label <name> --theme both --port 9621`.
- Design lint check: `impeccable detect --json apps/ui/reference.css apps/ui/overrides.css apps/ui/reader.css apps/ui/src/app.rs apps/ui/src/actions.rs`.
