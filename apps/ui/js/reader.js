/* HAOPaper · HaoPdf 全局桥
   供 Rust 侧（wasm-bindgen）调用。基于 pdfjs-dist 6.3.289（Apache-2.0，见 js/pdfjs/LICENSE）。
   ES module（index.html 以 type="module" 加载）：import.meta 解析 worker/cmaps 相对路径。
   使用 sessionId + activeRenderTask + textRenderSeq 隔离快速翻页与关闭重开竞态。*/
(function () {
  'use strict';
  let doc = null;
  let pdfjs = null;
  let activeLoadTask = null;
  let activeRenderTask = null;
  let sessionId = 0;
  let textRenderSeq = 0;
  let textId = 0;

  function requireDoc() {
    if (!doc || !pdfjs) throw new Error('PDF 尚未加载');
    return pdfjs;
  }

  function base64ToBytes(dataUrlBase64) {
    const binary = atob(dataUrlBase64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    return bytes;
  }

  function cancelRenderTask() {
    if (!activeRenderTask) return;
    const rt = activeRenderTask;
    activeRenderTask = null;
    try {
      rt.cancel();
    } catch {}
  }

  async function destroyResources(oldDoc, oldLoad) {
    try {
      if (oldLoad && typeof oldLoad.destroy === 'function') await oldLoad.destroy();
    } catch {}
    try {
      if (oldDoc && typeof oldDoc.destroy === 'function') await oldDoc.destroy();
    } catch {}
  }

  async function load(dataUrlBase64) {
    const sid = ++sessionId;
    textRenderSeq++;
    cancelRenderTask();
    const prevDoc = doc;
    const prevLoad = activeLoadTask;
    doc = null;
    activeLoadTask = null;
    if (prevDoc || prevLoad) {
      await destroyResources(prevDoc, prevLoad);
    }
    if (sid !== sessionId) return 0;

    const lib = await import('./pdfjs/pdf.mjs');
    if (sid !== sessionId) return 0;
    pdfjs = lib;
    lib.GlobalWorkerOptions.workerSrc = new URL('./pdfjs/pdf.worker.mjs', import.meta.url).href;
    const task = lib.getDocument({
      data: base64ToBytes(dataUrlBase64),
      cMapUrl: new URL('./pdfjs/cmaps/', import.meta.url).href,
      cMapPacked: true,
      standardFontDataUrl: new URL('./pdfjs/standard_fonts/', import.meta.url).href,
    });
    activeLoadTask = task;
    let loadedDoc;
    try {
      loadedDoc = await task.promise;
    } catch (e) {
      if (activeLoadTask === task) activeLoadTask = null;
      if (sid !== sessionId) return 0;
      throw e;
    }
    if (activeLoadTask === task) activeLoadTask = null;
    if (sid !== sessionId) {
      await destroyResources(loadedDoc, null);
      return 0;
    }
    doc = loadedDoc;
    return doc.numPages;
  }

  function pageCount() {
    return doc ? doc.numPages : 0;
  }

  async function render(canvas, page, scale) {
    const sid = sessionId;
    const myDoc = doc;
    if (!myDoc || !pdfjs) throw new Error('PDF 尚未加载');
    cancelRenderTask();

    const p = await myDoc.getPage(page);
    if (sid !== sessionId || doc !== myDoc) return null;

    const dpr = window.devicePixelRatio || 1;
    const viewport = p.getViewport({ scale: (scale || 1) * dpr });
    canvas.width = Math.floor(viewport.width);
    canvas.height = Math.floor(viewport.height);
    const ctx = canvas.getContext('2d', { alpha: false });
    const rt = p.render({ canvasContext: ctx, viewport });
    activeRenderTask = rt;
    try {
      await rt.promise;
    } catch (e) {
      if (activeRenderTask === rt) activeRenderTask = null;
      if (sid !== sessionId || doc !== myDoc || e?.name === 'RenderingCancelledException') {
        return null;
      }
      throw e;
    }
    if (activeRenderTask === rt) activeRenderTask = null;
    if (sid !== sessionId || doc !== myDoc) return null;

    const width = viewport.width / dpr;
    const height = viewport.height / dpr;
    return { width, height, viewport: [0, 0, width, height] };
  }

  async function renderTextLayer(div, page, scale) {
    const sid = sessionId;
    const seq = ++textRenderSeq;
    const myDoc = doc;
    const lib = requireDoc();
    const p = await myDoc.getPage(page);
    if (sid !== sessionId || seq !== textRenderSeq || doc !== myDoc) return;
    const textContent = await p.getTextContent();
    if (sid !== sessionId || seq !== textRenderSeq || doc !== myDoc) return;

    const viewport = p.getViewport({ scale: scale || 1 });
    div.replaceChildren();
    const frag = document.createDocumentFragment();
    for (const item of textContent.items) {
      if (!item || !item.str) continue;
      const tx = lib.Util.transform(viewport.transform, item.transform);
      const angle = Math.atan2(tx[1], tx[0]);
      const fontSize = Math.hypot(tx[2], tx[3]);
      const span = document.createElement('span');
      span.dataset.hp = String(++textId);
      span.textContent = item.str;
      span.style.left = tx[4] + 'px';
      span.style.top = tx[5] + 'px';
      span.style.fontSize = fontSize + 'px';
      if (angle !== 0) {
        span.style.transformOrigin = '0% 0%';
        span.style.transform = 'rotate(' + angle + 'rad)';
      }
      frag.appendChild(span);
    }
    if (sid !== sessionId || seq !== textRenderSeq || doc !== myDoc) return;
    div.appendChild(frag);
  }

  /* 清空页容器内的画布与文本层（保留元素本身，供下次渲染复用）。 */
  function clear(container) {
    const canvas = container.querySelector('canvas');
    if (canvas) {
      const ctx = canvas.getContext('2d');
      if (ctx) ctx.clearRect(0, 0, canvas.width, canvas.height);
    }
    const textLayer = container.querySelector('.hp-text-layer');
    if (textLayer) textLayer.replaceChildren();
  }

  function readSelection() {
    const sel = window.getSelection();
    if (!sel || sel.rangeCount === 0) return null;
    const text = sel.toString();
    return text && text.trim() ? text : null;
  }

  /* 选区外接矩形 → 0–1 页相对 [x,y,w,h]；无有效选区返回 null。 */
  function rectFromSelection(pageEl) {
    const sel = window.getSelection();
    if (!sel || sel.rangeCount === 0) return null;
    const range = sel.getRangeAt(0);
    if (range.collapsed) return null;
    const r = range.getBoundingClientRect();
    const p = pageEl.getBoundingClientRect();
    if (!r.width || !r.height || !p.width || !p.height) return null;
    let x = (r.left - p.left) / p.width;
    let y = (r.top - p.top) / p.height;
    let w = r.width / p.width;
    let h = r.height / p.height;
    x = Math.min(Math.max(x, 0), 1);
    y = Math.min(Math.max(y, 0), 1);
    w = Math.min(w, 1 - x);
    h = Math.min(h, 1 - y);
    if (w <= 0 || h <= 0) return null;
    return [x, y, w, h];
  }

  async function close() {
    sessionId++;
    textRenderSeq++;
    cancelRenderTask();
    const oldDoc = doc;
    const oldLoad = activeLoadTask;
    doc = null;
    activeLoadTask = null;
    await destroyResources(oldDoc, oldLoad);
  }

  window.HaoPdf = {
    load,
    pageCount,
    render,
    renderTextLayer,
    clear,
    readSelection,
    rectFromSelection,
    close,
  };
})();
