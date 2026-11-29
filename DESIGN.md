---
name: HAOPaper · Magpie Quiet Desktop
description: Calm neutral desktop workbench inspired by yetone/magpie — one quiet stone/charcoal surface, crisp rounded white/graphite cards, restrained Indigo focus & primary actions, spring-physics floating sidebar pill, pointer-tracking torchlight, and progressive Pro Mode disclosure.
colors:
  canvas-light: "#f4f4f6"
  surface-light: "#ffffff"
  subtle-light: "#f1f1f4"
  line-light: "#e3e3e8"
  text-light: "#1c1c21"
  muted-light: "#63636b"
  primary-light: "#4f46e5"
  accent-soft-light: "#eeedfd"
  canvas-dark: "#1a1a1e"
  surface-dark: "#232327"
  subtle-dark: "#2d2d33"
  line-dark: "#333339"
  text-dark: "#ededf1"
  muted-dark: "#9c9ca6"
  primary-dark: "#a5b4fc"
  fill-dark: "#4f46e5"
  accent-soft-dark: "#2b2c47"
typography:
  display:
    fontFamily: '"Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei", system-ui, sans-serif'
    fontSize: "20px"
    fontWeight: 650
  body:
    fontFamily: '"Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei", system-ui, sans-serif'
    fontSize: "13.5px"
    lineHeight: "1.6"
  mono:
    fontFamily: '"Cascadia Mono", Consolas, "Microsoft YaHei UI", monospace'
---

# HAOPaper Design System — Magpie Quiet Desktop

## Product Philosophy (V1 Simple Core + Progressive Pro Mode)
- **Default V1 mode (`pro_mode = false`)**: 5 focused core pages — **研究总览 / 文献与 PDF / 选题思路 / 成果资料 / 设置** (plus project switcher). Every screen surfaces the single next useful action without cockpit clutter.
- **Pro Mode (`pro_mode = true`, persisted in `localStorage("haopaper-pro-mode")`)**: One toggle in Settings (or footer / `Ctrl+K`) seamlessly reveals the full 11-page research pipeline (理论工作台、仿真中心、研究分支、策略归档、备份与历史) and all 7 Settings tabs (结构化判断、文献与解析、计算目标、浏览器等) with zero backend loss.

## Magpie Visual & Motion Language
1. **One quiet surface**: Topbar, sidebar, and page canvas share `#f4f4f6` (light) / `#1a1a1e` (dark). Content lives inside crisp `12px`-radius cards (`#ffffff` / `#232327`) with `1px solid var(--line)` and subtle elevation.
2. **Floating spring sidebar pill (`.nav-top-hl`)**: The active page rests on an elevated card pill (`--seg-edge`) that springs smoothly (`response: 0.34, damping: 0.86`) between rows with scroll-viewport clipping.
3. **Pointer-tracking torchlight (`navlamp`)**: Hovering non-active sidebar rows illuminates the label via a radial text-clip gradient (`--lx`, `--si`) and warms the icon proportionally (`--iw`), disabled on touch & `prefers-reduced-motion`.
4. **Gliding segmented tab thumb (`.tab-thumb`)**: White/translucent elevated thumb glides across `--seg-track` on committed ARIA state only.
5. **Scroll-unroll accordions & buoyant entrances**: `<details>` and `.mp-fold` unroll smoothly via `interpolate-size` / `grid-template-rows`, page views enter with Magpie's `view-in` (`opacity 0 + translateY(5px) -> 1`, 240ms) and gentle card stagger, and dialogs/toasts pop in cleanly without blocking or shifting layout.
