// HAOPaper · Magpie Smooth Motion Engine (inspired by yetone/magpie)
// 1) Spring-physics gliding sidebar pill (.nav-top-hl) with scroll-container clip guard
// 2) Authentic Magpie pointer-tracking torchlight (.navlamp: radial text --lx + icon heat --iw)
// 3) Gliding segmented-tab thumb (.tab-thumb) via Web Animations API (committed ARIA state only)
// 4) Buoyant page view-in + subtle top-card stagger + Pro-mode sidebar cascade unroll
// 5) Draggable & keyboard-resizable split pane edges (.pane-edge) persisted in localStorage
(() => {
  const mqReduce = window.matchMedia?.('(prefers-reduced-motion: reduce)');
  const calm = () => Boolean(mqReduce?.matches);
  const NAV_EASE = 'cubic-bezier(.32, .72, 0, 1)';
  const VIEW_EASE = 'cubic-bezier(.25, 1, .5, 1)';
  const OUT_EASE = 'cubic-bezier(.16, 1, .3, 1)';

  /* ── 1. Spring-physics gliding sidebar active pill (Magpie navTopGo) ── */
  const SPRING = { response: 0.32, damping: 0.86 };
  const navState = {
    container: null,
    hl: null,
    row: null,
    ro: null,
    y: 0,
    h: 0,
    vy: 0,
    vh: 0,
    at: 0,
    raf: 0,
    seen: false,
  };

  function ensureNavHighlight() {
    const side = document.querySelector('.sidebar');
    if (!side) return null;
    if (navState.container !== side) {
      if (navState.ro) {
        navState.ro.disconnect();
        navState.ro = null;
      }
      if (navState.raf) {
        cancelAnimationFrame(navState.raf);
        navState.raf = 0;
      }
      navState.container = side;
      navState.hl = null;
      navState.row = null;
      navState.seen = false;
    }
    let hl = side.querySelector(':scope > .nav-top-hl');
    if (!hl) {
      hl = document.createElement('i');
      hl.className = 'nav-top-hl';
      hl.setAttribute('aria-hidden', 'true');
      hl.hidden = true;
      side.prepend(hl);
    }
    if (!navState.ro && window.ResizeObserver) {
      navState.ro = new ResizeObserver(() => {
        if (!navState.raf && navState.row && navState.hl && !navState.hl.hidden) {
          navPut(navState.row);
        }
      });
      navState.ro.observe(side);
      const scrollArea = side.querySelector('.side-scroll');
      if (scrollArea) {
        navState.ro.observe(scrollArea);
        if (!scrollArea.dataset.hlScroll) {
          scrollArea.dataset.hlScroll = '1';
          scrollArea.addEventListener(
            'scroll',
            () => {
              if (!navState.raf && navState.row && navState.hl && !navState.hl.hidden) {
                navPut(navState.row);
              }
            },
            { passive: true }
          );
        }
      }
    }
    navState.hl = hl;
    return hl;
  }

  function rowMetrics(side, row) {
    const sRect = side.getBoundingClientRect();
    const rRect = row.getBoundingClientRect();
    return {
      y: rRect.top - sRect.top + side.scrollTop,
      h: rRect.height,
    };
  }

  function navDraw() {
    if (!navState.hl || !navState.container) return;
    navState.hl.style.transform = `translateY(${navState.y.toFixed(2)}px)`;
    navState.hl.style.height = `${navState.h.toFixed(2)}px`;
    const scrollArea = navState.row?.closest?.('.side-scroll');
    if (scrollArea) {
      const sideRect = navState.container.getBoundingClientRect();
      const scrollRect = scrollArea.getBoundingClientRect();
      const hlTop = sideRect.top + navState.y - navState.container.scrollTop;
      const hlBottom = hlTop + navState.h;
      const clipTop = Math.max(0, scrollRect.top - hlTop);
      const clipBottom = Math.max(0, hlBottom - scrollRect.bottom);
      navState.hl.style.clipPath =
        clipTop > 0.5 || clipBottom > 0.5
          ? `inset(${clipTop.toFixed(1)}px 0 ${clipBottom.toFixed(1)}px 0)`
          : 'none';
    } else {
      navState.hl.style.clipPath = 'none';
    }
  }

  function navPut(row) {
    if (!navState.container || !row) return;
    const m = rowMetrics(navState.container, row);
    navState.y = m.y;
    navState.h = m.h;
    navState.vy = 0;
    navState.vh = 0;
    navDraw();
  }

  function navStep(now) {
    navState.raf = 0;
    if (!navState.container || !navState.row || !navState.row.isConnected || !navState.hl) return;
    const dt = Math.min(0.05, Math.max(0.001, (now - navState.at) / 1000));
    navState.at = now;
    const target = rowMetrics(navState.container, navState.row);
    const omega = (2 * Math.PI) / SPRING.response;
    const k = omega * omega;
    const c = 2 * SPRING.damping * omega;

    const ay = k * (target.y - navState.y) - c * navState.vy;
    const ah = k * (target.h - navState.h) - c * navState.vh;
    navState.vy += ay * dt;
    navState.vh += ah * dt;
    navState.y += navState.vy * dt;
    navState.h += navState.vh * dt;
    navDraw();

    const settled =
      Math.abs(target.y - navState.y) < 0.3 &&
      Math.abs(navState.vy) < 0.7 &&
      Math.abs(target.h - navState.h) < 0.3 &&
      Math.abs(navState.vh) < 0.7;

    if (settled) {
      navPut(navState.row);
    } else {
      navState.raf = requestAnimationFrame(navStep);
    }
  }

  function navGo(row, glide) {
    const hl = ensureNavHighlight();
    const side = navState.container;
    if (!hl || !side) return;
    const valid = row && row.isConnected && row.offsetParent && side.contains(row) ? row : null;
    side.classList.toggle('hl-on', Boolean(valid));
    if (valid && ((valid === navState.row && !navState.raf) || !navState.seen)) {
      glide = false;
    }
    navState.row = valid;
    if (!valid) {
      if (navState.raf) cancelAnimationFrame(navState.raf);
      navState.raf = 0;
      hl.hidden = true;
      return;
    }
    const appearing = hl.hidden;
    hl.hidden = false;
    if (!navState.seen) {
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          navState.seen = !hl.hidden;
        })
      );
    }
    if (appearing || !glide || calm()) {
      if (navState.raf) cancelAnimationFrame(navState.raf);
      navState.raf = 0;
      navPut(valid);
      if (appearing && glide && !calm()) {
        hl.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 180, easing: NAV_EASE });
      }
      return;
    }
    if (!navState.raf) {
      navState.at = performance.now();
      navState.raf = requestAnimationFrame(navStep);
    }
  }

  const activeNavRow = () => document.querySelector('.sidebar .nav-item[aria-current="page"]');

  /* ── 2. Authentic Magpie Pointer-Tracking Torchlight (navlamp.js) ── */
  const lit = new Map();
  let lampAt = null;
  let lampTx = 0;
  let lampX = 0;
  let lampRaf = 0;

  function clearLamp() {
    if (lampRaf) {
      cancelAnimationFrame(lampRaf);
      lampRaf = 0;
    }
    lampAt = null;
    for (const label of lit.keys()) {
      const btn = label.parentElement;
      const ic = btn && btn.querySelector(':scope > svg.icon');
      for (const el of [btn, label, ic]) {
        if (!el) continue;
        el.classList.remove('lit');
        el.style.removeProperty('--si');
        el.style.removeProperty('--rx');
        el.style.removeProperty('--lx');
        el.style.removeProperty('--iw');
      }
    }
    lit.clear();
  }

  function syncLampClass() {
    const enabled = !calm();
    document.documentElement.classList.toggle('navlamp', enabled);
    if (!enabled) clearLamp();
  }
  syncLampClass();
  mqReduce?.addEventListener?.('change', syncLampClass);

  // Magpie's exact 36px radial torchlight heat falloff
  const heat = (d) =>
    d <= 0.12 ? 1 : d <= 0.45 ? 1 - ((d - 0.12) / 0.33) * 0.55 : Math.max(0, 0.45 * (1 - (d - 0.45) / 0.55));

  function lampFrame() {
    lampRaf = 0;
    if (calm()) {
      clearLamp();
      return;
    }
    const row = lampAt && lampAt.isConnected && !lampAt.closest('[aria-current="page"]') ? lampAt : null;
    if (row && !lit.has(row)) lit.set(row, 0);
    lampX = lampX + (lampTx - lampX) * 0.22;
    let busy = Math.abs(lampTx - lampX) > 0.3;

    for (const [label, v] of lit) {
      const to = label === row ? 1 : 0;
      const now = v + (to - v) * (to > v ? 0.22 : 0.1);
      const btn = label.parentElement;
      const ic = btn && btn.querySelector(':scope > svg.icon');
      if (!to && (now < 0.01 || !label.isConnected)) {
        lit.delete(label);
        for (const el of [btn, label, ic]) {
          if (!el) continue;
          el.classList.remove('lit');
          el.style.removeProperty('--si');
          el.style.removeProperty('--rx');
          el.style.removeProperty('--lx');
          el.style.removeProperty('--iw');
        }
        continue;
      }
      if (Math.abs(to - now) > 0.002) busy = true;
      lit.set(label, now);
      if (btn) {
        btn.classList.add('lit');
        btn.style.setProperty('--si', now.toFixed(3));
        btn.style.setProperty('--rx', `${(lampX - btn.getBoundingClientRect().left).toFixed(1)}px`);
      }
      label.classList.add('lit');
      label.style.setProperty('--si', now.toFixed(3));
      label.style.setProperty('--lx', `${(lampX - label.getBoundingClientRect().left).toFixed(1)}px`);
      if (ic) {
        const b = ic.getBoundingClientRect();
        ic.classList.add('lit');
        ic.style.setProperty('--si', now.toFixed(3));
        ic.style.setProperty('--iw', heat(Math.abs(lampX - (b.left + b.width / 2)) / 36).toFixed(3));
      }
    }
    if (busy) lampRaf = requestAnimationFrame(lampFrame);
  }

  const runLamp = () => {
    if (!calm() && !lampRaf) lampRaf = requestAnimationFrame(lampFrame);
  };

  document.addEventListener(
    'pointermove',
    (e) => {
      if (calm() || e.pointerType === 'touch' || !e.target?.closest) {
        if (lampAt) {
          lampAt = null;
          runLamp();
        }
        return;
      }
      const btn = e.target.closest('.sidebar .nav-item');
      const label = btn && btn.querySelector(':scope > .nav-text');
      if (label && !lampAt) lampX = e.clientX;
      lampTx = e.clientX;
      if (label !== lampAt) lampAt = label;
      if (lampAt || lit.size) runLamp();
    },
    { passive: true }
  );

  document.documentElement.addEventListener('pointerleave', () => {
    lampAt = null;
    runLamp();
  });

  /* ── 3. Gliding Segmented Tab Thumb (committed ARIA state only) ── */
  const tabBoxes = new WeakMap();
  const observedTabs = new Set();
  const tabRO = window.ResizeObserver
    ? new ResizeObserver((entries) => {
        for (const { target } of entries) {
          if (target.isConnected) {
            glideTabs(target, null, false);
          } else {
            tabRO.unobserve(target);
            observedTabs.delete(target);
          }
        }
      })
    : null;

  function activeTabOf(box) {
    return box.querySelector(':scope > button[aria-pressed="true"], :scope > button[aria-pressed=""]');
  }

  function glideTabs(box, targetBtn, animate) {
    if (!box || !box.isConnected) return;
    let thumb = box.querySelector(':scope > .tab-thumb');
    if (!thumb) {
      thumb = document.createElement('span');
      thumb.className = 'tab-thumb';
      thumb.setAttribute('aria-hidden', 'true');
      box.prepend(thumb);
      box.classList.add('tabs-gliding');
    }
    if (tabRO && !observedTabs.has(box)) {
      tabRO.observe(box);
      observedTabs.add(box);
    }
    const btn = targetBtn || activeTabOf(box);
    if (!btn || !btn.offsetWidth) {
      thumb.style.opacity = '0';
      return;
    }
    thumb.style.opacity = '1';
    const next = {
      x: btn.offsetLeft,
      y: btn.offsetTop,
      w: btn.offsetWidth,
      h: btn.offsetHeight,
    };
    const prev = tabBoxes.get(box);
    tabBoxes.set(box, next);

    thumb.style.transform = `translate3d(${next.x}px, ${next.y}px, 0)`;
    thumb.style.width = `${next.w}px`;
    thumb.style.height = `${next.h}px`;

    if (animate && prev && !calm() && (prev.x !== next.x || prev.y !== next.y || prev.w !== next.w)) {
      thumb.getAnimations().forEach((a) => a.cancel());
      thumb.animate(
        [
          {
            transform: `translate3d(${prev.x}px, ${prev.y}px, 0)`,
            width: `${prev.w}px`,
            height: `${prev.h}px`,
          },
          {
            transform: `translate3d(${next.x}px, ${next.y}px, 0)`,
            width: `${next.w}px`,
            height: `${next.h}px`,
          },
        ],
        { duration: 240, easing: NAV_EASE }
      );
    }
  }

  /* ── 4. Draggable & Keyboard-Resizable Split Pane Edges (Magpie sideDrag) ── */
  const SIDE_MIN = 184;
  const SIDE_MAX = 300;
  const SIDE_DEFAULT = 224;
  const CHAT_MIN = 280;
  const CHAT_MAX = 480;
  const CHAT_DEFAULT = 336;

  function applySavedWidths() {
    try {
      const sw = Number(localStorage.getItem('haopaper-side-w'));
      if (sw >= SIDE_MIN && sw <= SIDE_MAX) {
        document.documentElement.style.setProperty('--side-w', `${sw}px`);
      }
      const cw = Number(localStorage.getItem('haopaper-chat-w'));
      if (cw >= CHAT_MIN && cw <= CHAT_MAX) {
        document.documentElement.style.setProperty('--chat-w', `${cw}px`);
      }
    } catch {}
  }
  applySavedWidths();

  function setPaneWidth(kind, width, edge) {
    const min = kind === 'side' ? SIDE_MIN : CHAT_MIN;
    const max = kind === 'side' ? SIDE_MAX : CHAT_MAX;
    const clamped = Math.round(Math.min(max, Math.max(min, width)));
    const prop = kind === 'side' ? '--side-w' : '--chat-w';
    const key = kind === 'side' ? 'haopaper-side-w' : 'haopaper-chat-w';
    document.documentElement.style.setProperty(prop, `${clamped}px`);
    edge?.setAttribute('aria-valuenow', String(clamped));
    try {
      localStorage.setItem(key, String(clamped));
    } catch {}
    return clamped;
  }

  function resetPaneWidth(kind, edge) {
    const prop = kind === 'side' ? '--side-w' : '--chat-w';
    const key = kind === 'side' ? 'haopaper-side-w' : 'haopaper-chat-w';
    document.documentElement.style.removeProperty(prop);
    edge?.setAttribute('aria-valuenow', String(kind === 'side' ? SIDE_DEFAULT : CHAT_DEFAULT));
    try {
      localStorage.removeItem(key);
    } catch {}
  }

  function wireEdge(edge) {
    if (!edge || edge.dataset.wired) return;
    edge.dataset.wired = '1';
    const kind = edge.dataset.edge;
    const min = kind === 'side' ? SIDE_MIN : CHAT_MIN;
    const max = kind === 'side' ? SIDE_MAX : CHAT_MAX;
    const targetSel = kind === 'side' ? '.sidebar' : '.chat';
    edge.setAttribute('aria-valuemin', String(min));
    edge.setAttribute('aria-valuemax', String(max));
    const initEl = document.querySelector(targetSel);
    edge.setAttribute(
      'aria-valuenow',
      String(Math.round(initEl?.getBoundingClientRect().width || (kind === 'side' ? SIDE_DEFAULT : CHAT_DEFAULT)))
    );

    edge.addEventListener('dblclick', () => resetPaneWidth(kind, edge));

    edge.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight' && e.key !== 'Home') return;
      e.preventDefault();
      if (e.key === 'Home') {
        resetPaneWidth(kind, edge);
        return;
      }
      const el = document.querySelector(targetSel);
      const cur = el ? el.getBoundingClientRect().width : kind === 'side' ? SIDE_DEFAULT : CHAT_DEFAULT;
      const delta = (e.key === 'ArrowRight' ? 16 : -16) * (kind === 'side' ? 1 : -1);
      setPaneWidth(kind, cur + delta, edge);
    });

    edge.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      const pid = e.pointerId;
      edge.setPointerCapture(pid);
      document.body.classList.add('pane-dragging');
      const startX = e.clientX;
      const targetEl = document.querySelector(targetSel);
      const baseW = targetEl ? targetEl.getBoundingClientRect().width : kind === 'side' ? SIDE_DEFAULT : CHAT_DEFAULT;
      let width = baseW;
      let ended = false;

      const onMove = (m) => {
        if (m.pointerId !== pid) return;
        const dx = m.clientX - startX;
        width = setPaneWidth(kind, kind === 'side' ? baseW + dx : baseW - dx, edge);
      };

      const onEnd = (ev) => {
        if (ended || (ev && ev.pointerId !== undefined && ev.pointerId !== pid)) return;
        ended = true;
        edge.removeEventListener('pointermove', onMove);
        edge.removeEventListener('pointerup', onEnd);
        edge.removeEventListener('pointercancel', onEnd);
        edge.removeEventListener('lostpointercapture', onEnd);
        if (edge.hasPointerCapture(pid)) edge.releasePointerCapture(pid);
        document.body.classList.remove('pane-dragging');
        setPaneWidth(kind, width, edge);
      };

      edge.addEventListener('pointermove', onMove);
      edge.addEventListener('pointerup', onEnd);
      edge.addEventListener('pointercancel', onEnd);
      edge.addEventListener('lostpointercapture', onEnd);
    });
  }

  /* ── 5. Buoyant Page Entrance + Card Stagger + Pro Sidebar Unroll ── */
  function animatePageEntrance() {
    if (calm()) return;
    const stage = document.querySelector('.page-stage');
    if (!stage) return;
    stage.getAnimations().forEach((a) => a.cancel());
    stage.animate(
      [
        { opacity: 0, transform: 'translateY(6px)' },
        { opacity: 1, transform: 'translateY(0)' },
      ],
      { duration: 220, easing: VIEW_EASE }
    );
    const cards = stage.querySelectorAll('.view > .stage-strip, .view > .panel, .view > .quick-grid > .quick-card');
    const limit = Math.min(cards.length, 5);
    for (let i = 0; i < limit; i++) {
      const el = cards[i];
      el.animate(
        [
          { opacity: 0, transform: 'translateY(8px) scale(.992)' },
          { opacity: 1, transform: 'translateY(0) scale(1)' },
        ],
        { duration: 260, delay: i * 26, easing: OUT_EASE, fill: 'backwards' }
      );
    }
  }

  function animateProSidebarUnroll() {
    if (calm()) return;
    const rows = document.querySelectorAll('.sidebar .pro-nav-item');
    rows.forEach((row, i) => {
      row.animate(
        [
          { opacity: 0, transform: 'translateY(-6px) scale(.985)' },
          { opacity: 1, transform: 'translateY(0) scale(1)' },
        ],
        { duration: 260, delay: 20 + i * 24, easing: OUT_EASE, fill: 'backwards' }
      );
    });
  }

  /* ── Sync observer for Leptos reactive DOM updates ── */
  let syncQueued = false;
  let lastPage = '';
  let lastPro = '';

  function syncAll() {
    syncQueued = false;
    if (tabRO) {
      for (const box of observedTabs) {
        if (!box.isConnected) {
          tabRO.unobserve(box);
          observedTabs.delete(box);
        }
      }
    }

    const page = document.documentElement.getAttribute('data-page') || '';
    const pro = document.documentElement.getAttribute('data-pro') || '';
    const pageChanged = Boolean(lastPage && page !== lastPage);
    const proTurnedOn = lastPro === '0' && pro === '1';
    lastPage = page;
    lastPro = pro;

    const currentRow = activeNavRow();
    navGo(currentRow, pageChanged || Boolean(navState.seen));

    if (proTurnedOn) {
      animateProSidebarUnroll();
    }

    if (pageChanged) {
      animatePageEntrance();
      const scroller = document.querySelector('.workspace-main');
      if (scroller) scroller.scrollTop = 0;
      if (window.scrollY > 0) window.scrollTo(0, 0);
    }

    document.querySelectorAll('.tabs').forEach((box) => glideTabs(box, null, true));
    document.querySelectorAll('.pane-edge').forEach(wireEdge);
  }

  const queueSync = () => {
    if (!syncQueued) {
      syncQueued = true;
      requestAnimationFrame(syncAll);
    }
  };

  const mo = new MutationObserver(queueSync);
  const start = () => {
    mo.observe(document.documentElement, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['aria-current', 'aria-pressed', 'data-page', 'data-pro'],
    });
    queueSync();
  };

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start, { once: true });
  } else {
    start();
  }
})();
