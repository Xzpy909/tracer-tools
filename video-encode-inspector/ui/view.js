'use strict';
/* The picture: A on the left of the divider, B on the right; zoom and pan. One image pixel is one screen pixel at
   100%, and larger zooms show the pixels as squares. */
const View = (() => {
  const box = $('#viewport'), canvas = $('#view'), ctx = canvas.getContext('2d');
  const images = { source: null, a: null, b: null };   // {canvas, pixels, w, h, token}
  let size = null;                                     // of the shown image
  let zoom = 1, x = 0, y = 0, fitted = true;           // in screen pixels
  let divider = 0.5, split = true, single = 'b', held = null;
  let blocks = [];                                     // the worst blocks of the shown region
  let queued = false;
  const checker = ctx.createPattern(checkerTile(), 'repeat');

  function checkerTile() {
    const c = make('canvas', { width: 16, height: 16 }), g = c.getContext('2d');
    g.fillStyle = '#3a3a3d'; g.fillRect(0, 0, 16, 16);
    g.fillStyle = '#2c2c2f'; g.fillRect(0, 0, 8, 8); g.fillRect(8, 8, 8, 8);
    return c;
  }

  /* gets the pixels of a result; the function it gives puts them on screen */
  async function load(slot, result) {
    if (images[slot] && images[slot].token === result.token) return () => {};
    const answer = await fetch('/pixels/' + result.token);
    if (!answer.ok) throw new Error(await answer.text());
    const pixels = new Uint8ClampedArray(await answer.arrayBuffer());
    const c = make('canvas', { width: result.w, height: result.h });
    c.getContext('2d').putImageData(new ImageData(pixels, result.w, result.h), 0, 0);
    return () => { images[slot] = { canvas: c, pixels, w: result.w, h: result.h, token: result.token }; draw(); };
  }

  function draw() {
    if (queued) return;
    queued = true;
    requestAnimationFrame(() => { queued = false; paint(); });
  }

  /* what is seen: 'source', 'a', 'b' or null for both */
  const alone = () => held || (split ? null : single);

  function paint() {
    const ratio = devicePixelRatio, W = Math.round(box.clientWidth * ratio), H = Math.round(box.clientHeight * ratio);
    if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; if (size && fitted) place(); }
    ctx.clearRect(0, 0, W, H);
    const one = alone();
    $('#split').hidden = !size || !!one;
    $('#labelA').hidden = !size || (one && one !== 'a');
    $('#labelB').hidden = !size || (one && one !== 'b');
    $('#empty').hidden = !!size;
    $('#zoomLabel').textContent = size ? (zoom * 100).toFixed(zoom < 0.1 ? 1 : 0) + '%' : '–';
    if (!size) return;
    const line = Math.round(divider * W);
    $('#splitLine').style.left = divider * 100 + '%';
    if (one) half(one, 0, W, H);
    else { half('a', 0, line, H); half('b', line, W, H); }
  }

  /* one side, between two screen columns */
  function half(slot, from, to, H) {
    const image = images[slot] || images.source;
    if (!image || to <= from) return;
    ctx.save();
    ctx.beginPath(); ctx.rect(from, 0, to - from, H); ctx.clip();
    const w = size.w * zoom, h = size.h * zoom;
    if (size.alpha) { ctx.fillStyle = checker; ctx.fillRect(x, y, w, h); }
    ctx.imageSmoothingEnabled = zoom < 1;
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(image.canvas, x, y, w, h);
    if (blocks.length && slot !== 'source') {
      ctx.strokeStyle = '#ff6b6b'; ctx.lineWidth = 2 * devicePixelRatio;
      for (const [bx, by, bw, bh] of blocks) ctx.strokeRect(x + bx * zoom, y + by * zoom, bw * zoom, bh * zoom);
    }
    ctx.restore();
  }

  /* the whole image in the middle, never enlarged */
  function place() {
    const margin = 24 * devicePixelRatio;
    zoom = Math.min(1, (canvas.width - 2 * margin) / size.w, (canvas.height - 2 * margin) / size.h);
    x = Math.round((canvas.width - size.w * zoom) / 2);
    y = Math.round((canvas.height - size.h * zoom) / 2);
  }
  function fit() { fitted = true; if (size) place(); draw(); }

  function zoomTo(value, cx = canvas.width / 2, cy = canvas.height / 2) {
    if (!size) return;
    value = clamp(value, 0.02, 64);
    x = Math.round(cx - (cx - x) * value / zoom);
    y = Math.round(cy - (cy - y) * value / zoom);
    zoom = value; fitted = false;
    keepInside(); draw();
  }
  function keepInside() {
    const margin = 60 * devicePixelRatio;
    x = clamp(x, margin - size.w * zoom, canvas.width - margin);
    y = clamp(y, margin - size.h * zoom, canvas.height - margin);
  }

  const onCanvas = e => { const r = box.getBoundingClientRect(); return [(e.clientX - r.left) * devicePixelRatio, (e.clientY - r.top) * devicePixelRatio]; };

  box.addEventListener('wheel', e => {
    e.preventDefault();
    zoomTo(zoom * Math.pow(1.0015, -clamp(e.deltaY, -300, 300)), ...onCanvas(e));
  }, { passive: false });

  /* dragging: the picture, or the divider */
  function drag(target, start, move) {
    target.addEventListener('pointerdown', e => {
      if (!size || (e.button !== 0 && e.button !== 1)) return;
      e.preventDefault(); e.stopPropagation();
      if (document.activeElement) document.activeElement.blur();
      target.setPointerCapture(e.pointerId);
      const from = start(e);
      const moved = m => move(m, from);
      const end = () => { target.removeEventListener('pointermove', moved); box.classList.remove('panning'); };
      target.addEventListener('pointermove', moved);
      target.addEventListener('pointerup', end, { once: true });
      target.addEventListener('pointercancel', end, { once: true });
    });
  }
  drag(box, e => { box.classList.add('panning'); const [px, py] = onCanvas(e); return [px - x, py - y]; }, (e, [dx, dy]) => {
    const [px, py] = onCanvas(e);
    x = Math.round(px - dx); y = Math.round(py - dy); fitted = false;
    keepInside(); draw();
  });
  drag($('#splitLine'), () => null, e => { divider = clamp(onCanvas(e)[0] / canvas.width, 0, 1); draw(); });
  $('#splitLine').addEventListener('dblclick', () => { divider = 0.5; draw(); });

  /* the colours under the pointer, in the status bar */
  box.addEventListener('pointermove', e => {
    const out = $('#pixel');
    out.replaceChildren();
    if (!size) return;
    const [px, py] = onCanvas(e), ix = Math.floor((px - x) / zoom), iy = Math.floor((py - y) / zoom);
    if (ix < 0 || iy < 0 || ix >= size.w || iy >= size.h) return;
    out.append(`${ix}, ${iy}`);
    for (const [slot, name] of [['source', 'Original'], ['a', 'A'], ['b', 'B']]) {
      const image = images[slot];
      if (!image) continue;
      const at = (iy * image.w + ix) * 4, [r, g, b, alpha] = image.pixels.subarray(at, at + 4);
      const swatch = make('span', { className: 'sw' });
      swatch.style.background = `rgb(${r} ${g} ${b} / ${alpha / 255})`;
      out.append(swatch, `${name} ${r} ${g} ${b}` + (size.alpha ? ` ${alpha}` : ''));
    }
  });
  box.addEventListener('pointerleave', () => $('#pixel').replaceChildren());
  new ResizeObserver(draw).observe(box);

  $('#zoomFit').onclick = fit;
  $('#zoom100').onclick = () => zoomTo(1);

  return {
    load, draw, fit, zoomTo,
    zoomBy: factor => zoomTo(zoom * factor),
    /* a new source image: {w, h, alpha}, or null for none */
    reset(info) {
      const same = size && info && size.w === info.w && size.h === info.h;
      size = info; images.source = images.a = images.b = null;
      if (size && !same) fitted = true;           // images of one size keep the zoom and place
      if (size && fitted && canvas.width) place();
      draw();
    },
    /* shows the source on a side ("Original", or nothing encoded yet) */
    clear(slot) { images[slot] = null; draw(); },
    swap() { [images.a, images.b] = [images.b, images.a]; draw(); },
    hold(slot) { if (held !== slot) { held = slot; draw(); } },
    outline(list) { blocks = list; draw(); },
    setSplit(on) { split = on; draw(); },
    flip() { single = single === 'a' ? 'b' : 'a'; draw(); },
  };
})();
