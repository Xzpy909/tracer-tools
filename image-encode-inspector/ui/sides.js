'use strict';
/* The two sides: which encoder with which settings, its result, and the comparison between them. */
const Sides = (() => {
  const ORIGINAL = 'original';
  const FORMATS = ['WEBP', 'PNG', 'JPEG', 'AVIF', 'GIF'];
  const sides = {};
  let encoders = [];
  let path = null, source = null;      // the open image
  let requests = Date.now();           // newer requests have larger numbers, also after the page is loaded again
  let changed = () => {};              // the settings changed (app.js saves them)
  /* what is remembered: the encoder of each side, the settings of each encoder on each side, the last pair of each format */
  const prefs = { a: { encoder: 'libwebp', opts: {} }, b: { encoder: 'webp-tracer', opts: {} }, pairs: {} };

  for (const slot of ['a', 'b']) {
    sides[slot] = { slot, box: $('#side' + slot.toUpperCase()), label: $('#label' + slot.toUpperCase()), result: null, score: null, error: null, busy: '', id: 0, timer: 0 };
  }
  const other = side => side === sides.a ? sides.b : sides.a;
  const encoderOf = side => encoders.find(e => e.id === prefs[side.slot].encoder) || null;
  const optsOf = side => { const p = prefs[side.slot]; return p.opts[p.encoder] = p.opts[p.encoder] || {}; };
  const valueOf = (side, param) => { const v = optsOf(side)[param.key]; return v === undefined ? param.default : v; };
  const shown = (side, param) => !param.when || Object.entries(param.when).every(([key, value]) => {
    const p = encoderOf(side).params.find(p => p.key === key);
    return p && valueOf(side, p) === value;
  });
  const qualityOf = side => { const e = encoderOf(side); return e && e.params.find(p => p.key === 'q' && shown(side, p)); };

  // ---- the cards ----

  function build(side) {
    const { slot } = side, current = encoderOf(side);
    const select = element('select', { title: 'Encoder', onchange() { choose(slot, select.value); select.blur(); } },
      element('option', { value: ORIGINAL, textContent: 'Original' }));
    select.setAttribute('aria-label', 'Encoder of side ' + slot.toUpperCase());
    for (const format of FORMATS) {
      const group = element('optgroup', { label: format });
      for (const e of encoders) if (e.format === format) group.append(element('option', { value: e.id, textContent: e.name }));
      if (group.children.length) select.append(group);
    }
    select.value = current ? current.id : ORIGINAL;
    const version = current ? current.version : '';
    side.box.replaceChildren(
      element('div', { className: 'card-head' }, element('span', { className: 'letter', textContent: slot.toUpperCase() }), select,
        version ? element('span', { className: 'version mono', textContent: version, title: version }) : null),
      current && current.note ? element('p', { className: 'note', textContent: current.note }) : '',
      ...(current ? current.params.filter(p => shown(side, p)).map(p => control(side, p)) : []),
      side.out = element('div', { className: 'result' }),
      side.match = element('div', { className: 'match' }));
    showResult(side);
  }

  function control(side, param) {
    const set = (value, wait) => { optsOf(side)[param.key] = value; changed(); request(side, wait); };
    const label = element('label', { textContent: param.label });
    if (param.type === 'number') {
      const range = { min: param.min, max: param.max, step: param.step, value: valueOf(side, param) };
      const slider = element('input', { type: 'range' }), number = element('input', { type: 'number' });
      for (const input of [slider, number]) { Object.assign(input, range); input.setAttribute('aria-label', param.label); }
      slider.oninput = () => { number.value = slider.value; set(+slider.value, 200); };
      slider.onchange = () => slider.blur();
      number.onchange = () => {
        const value = number.value === '' || isNaN(+number.value) ? param.default : clamp(+number.value, param.min, param.max);
        slider.value = number.value = value; set(value, 0);
      };
      number.onkeydown = e => { if (e.key === 'Enter') number.blur(); };
      return element('div', { className: 'param number' }, label, slider, number);
    }
    const buttons = param.options.map(([value, text]) => element('button', {
      textContent: text, className: value === valueOf(side, param) ? 'on' : '',
      onclick() { set(value, 0); build(side); },          // other settings can depend on this one
    }));
    return element('div', { className: 'param' }, label, element('div', { className: 'seg' }, ...buttons));
  }

  const pair = (title, value, className = '') => element('dl', { className }, element('dt', { textContent: title }), element('dd', { textContent: value }));
  /* Butteraugli and CVVDP, which need the graphics card, and what computed the scores */
  function moreScores(score) {
    const texts = [];
    if (score.butteraugli !== null) texts.push('Butteraugli ' + score.butteraugli.toFixed(3));
    if (score.cvvdp !== null) texts.push('CVVDP ' + score.cvvdp.toFixed(3));
    if (!texts.length) texts.push('scored with ' + score.scorer);
    return element('div', { className: 'more mono', textContent: texts.join(' · '), title: score.problem || (score.scorer ? 'Scored with ' + score.scorer + '.' : 'Every pixel is identical.') + ' Butteraugli (3-norm, 203 nits): 0 is identical, lower is better. CVVDP (Full HD display): 10 is identical.' });
  }
  const scoreText = s => s.ssimulacra2 === null ? '–' : s.ssimulacra2.toFixed(2);

  function showResult(side) {
    const { out, result, score, error } = side, current = encoderOf(side);
    if (!out) return;
    out.classList.toggle('stale', !!side.busy);
    const parts = [];
    if (error) parts.push(element('div', { className: 'error', textContent: error }));
    else if (!current && source) parts.push(pair('File size', bytesText(source.bytes), 'size'));
    else if (result) {
      parts.push(pair('Size', bytesText(result.bytes), 'size'),
        pair('Encode time', timeText(result.ms)),
        pair('SSIMULACRA 2', score ? scoreText(score) : '…'),
        element('div', { className: 'more mono', textContent: `${(result.bytes * 8 / (result.w * result.h)).toFixed(3)} bits per pixel`
          + (score ? ` · ${score.psnr === null ? 'every pixel identical' : 'PSNR ' + score.psnr.toFixed(2) + ' dB'}` : '') }));
      if (score && score.ssimulacra2 !== null) parts.push(moreScores(score));
    } else if (side.busy) parts.push(element('div', { className: 'more', textContent: side.busy }));
    out.replaceChildren(...parts);

    const them = other(side), name = them.slot.toUpperCase(), ready = qualityOf(side) && them.result && !them.busy;
    side.match.hidden = !qualityOf(side) || !encoderOf(them);
    side.match.replaceChildren(
      element('button', { textContent: `Match ${name}'s size`, disabled: !ready || !!side.busy, title: `Find the quality whose file is closest in size to ${name}'s`, onclick: () => match(side, 'bytes') }),
      element('button', { textContent: `Match ${name}'s score`, disabled: !ready || !!side.busy || !them.score || them.score.ssimulacra2 === null, title: `Find the quality whose SSIMULACRA 2 score is closest to ${name}'s`, onclick: () => match(side, 'score') }));

    const quality = qualityOf(side);
    side.label.replaceChildren(element('b', { textContent: side.slot.toUpperCase() }), current ? current.name + (quality ? ` q${valueOf(side, quality)}` : '') : 'Original',
      side.busy || result ? element('span', { className: 'mono', textContent: side.busy || bytesText(result.bytes) }) : '');
  }

  function showBoth() {
    showResult(sides.a); showResult(sides.b);
    const { a, b } = sides, text = $('#versusText');
    text.replaceChildren();
    if (!a.result || !b.result || a.busy || b.busy) return;
    const percent = (b.result.bytes / a.result.bytes - 1) * 100, times = b.result.ms / a.result.ms;
    text.append(Math.abs(percent) < 0.05 ? 'B has the same size' : `B is ${Math.abs(percent).toFixed(1)}% ${percent < 0 ? 'smaller' : 'larger'}`);
    const comparable = a.score && b.score && (a.score.scorer === b.score.scorer || !a.score.scorer || !b.score.scorer);
    if (comparable && a.score.ssimulacra2 !== null && b.score.ssimulacra2 !== null) {
      const d = b.score.ssimulacra2 - a.score.ssimulacra2;
      text.append(Math.abs(d) < 0.005 ? ', same score' : `, scores ${Math.abs(d).toFixed(2)} ${d > 0 ? 'higher' : 'lower'}`);
    }
    text.append(element('br'), times >= 1 ? `and took ${times.toFixed(1)}x as long` : `and was ${(1 / times).toFixed(1)}x as fast`);
  }

  // ---- encoding ----

  const requestOf = (side, id = ++requests, file = path) => ({ path: file, encoder: prefs[side.slot].encoder, opts: optsOf(side), slot: side.slot, id });

  /* encode again after `wait` ms without another change */
  function request(side, wait = 0) {
    clearTimeout(side.timer);
    side.id = ++requests;
    Bridge.call('cancel', side.slot, side.id).catch(() => {});
    side.error = null;
    if (!source || !encoderOf(side)) {
      Object.assign(side, { result: null, score: null, busy: '' });
      View.clear(side.slot); showBoth();
      if (!busy()) scores();
      return;
    }
    side.busy = 'encoding…';
    showBoth();
    side.timer = setTimeout(() => encode(side), wait);
  }
  const busy = () => sides.a.busy || sides.b.busy;

  async function encode(side) {
    const id = side.id = ++requests;
    try {
      const result = await Bridge.call('encode', requestOf(side, id));
      if (!result || id !== side.id) return;
      const show = await View.load(side.slot, result);
      if (id !== side.id) return;
      if (!side.result || side.result.token !== result.token) side.score = null;
      side.result = result;
      show();
    } catch (e) {
      if (id !== side.id) return;
      Object.assign(side, { result: null, score: null, error: e.message });
      View.clear(side.slot);
    }
    side.busy = '';
    showBoth();
    if (!busy()) scores();             // after both images are there, so that a score never delays one
  }

  function scores() {
    for (const side of [sides.a, sides.b]) {
      if (!side.result || side.score) continue;
      const { id, result } = side;
      Bridge.call('score', requestOf(side, id)).then(score => {
        if (score && side.result === result) { side.score = score; showBoth(); }
      }).catch(e => toast(e.message, true));
    }
  }

  async function match(side, by) {
    const them = other(side), id = side.id = ++requests;
    side.busy = 'matching…'; showBoth();
    try {
      const found = await Bridge.call('match', requestOf(side, id), by, by === 'score' ? them.score.ssimulacra2 : them.result.bytes);
      if (!found || id !== side.id) return;
      optsOf(side).q = found.q;
      changed(); build(side);
    } catch (e) {
      if (id !== side.id) return;
      toast(e.message, true);
    }
    encode(side);
  }

  // ---- choosing ----

  function choose(slot, id) {
    prefs[slot].encoder = id;
    remember(); changed();
    build(sides[slot]); request(sides[slot]); showFormats();
  }
  const formatNow = () => { const a = encoderOf(sides.a), b = encoderOf(sides.b); return a && b && a.format === b.format ? a.format : null; };
  function remember() {
    const format = formatNow();
    if (format) prefs.pairs[format] = [prefs.a.encoder, prefs.b.encoder];
  }
  function showFormats() {
    const now = formatNow();
    $('#formats').replaceChildren(...FORMATS.map(f => element('button', { textContent: f, className: f === now ? 'on' : '', onclick: () => chooseFormat(f),
      title: `Compare ${f} encoders` })));
  }
  /* both sides to a format: the pair used last, or the first standard encoder against the tracer */
  function chooseFormat(format) {
    const those = encoders.filter(e => e.format === format), has = id => those.some(e => e.id === id);
    if (!those.length) return;
    const [a, b] = prefs.pairs[format] || [];
    const standard = those.find(e => e.standard) || those[0], tracer = those.find(e => !e.standard) || those[those.length - 1];
    prefs.a.encoder = has(a) ? a : standard.id;
    prefs.b.encoder = has(b) ? b : tracer.id;
    changed(); refresh();
  }
  function refresh() {
    for (const side of [sides.a, sides.b]) { build(side); request(side); }
    showFormats();
  }

  async function loadEncoders() {
    const before = JSON.stringify(encoders), answer = await Bridge.call('encoders');
    encoders = answer.list;
    for (const problem of answer.problems) toast(problem, true);
    for (const slot of ['a', 'b']) {   // a build that was removed
      if (prefs[slot].encoder !== ORIGINAL && !encoderOf(sides[slot])) prefs[slot].encoder = encoders.some(e => e.id === 'webp-tracer') && slot === 'b' ? 'webp-tracer' : 'libwebp';
    }
    return { stamp: answer.stamp, news: before !== JSON.stringify(encoders) };
  }

  return {
    prefs, loadEncoders, refresh,
    onChange(f) { changed = f; },
    /* a newly opened image, or null */
    open(newPath, newSource) {
      path = newPath; source = newSource;
      for (const side of [sides.a, sides.b]) Object.assign(side, { result: null, score: null, error: null });
      for (const side of [sides.a, sides.b]) request(side);
    },
    swap() {
      [prefs.a, prefs.b] = [prefs.b, prefs.a];
      for (const key of ['result', 'score', 'error']) [sides.a[key], sides.b[key]] = [sides.b[key], sides.a[key]];
      View.swap();
      remember(); changed(); refresh();
    },
    /* what "Process" sends for a side; null for the original */
    saveRequest(slot, file) {
      return encoderOf(sides[slot]) ? { ...requestOf(sides[slot], ++requests, file), slot: 'save' } : null;
    },
    name: slot => (encoderOf(sides[slot]) || { name: 'Original' }).name,
  };
})();
