'use strict';
/* The clip, the two sides, the chart, the regions, and the running work. */

const ORIGINAL = 'src';
const FAMILY = ['aom', 'svt', 'tracer'];                 // the encoders that are selected at the first start
const prefs = { a: 'aom', b: 'tracer', use: null, opts: {}, mode: 'size', split: true, metric: 'ssimu2', seconds: 10, build: 'tracer' };
let encoders = [], stamp = null;
let video = null, clip = null, notes = null;
let results = {};                                        // finished encodes: by encoder, with the settings they are for
let wanted = {};                                         // the results that fit the settings as they are now
let regions = [], region = -1, frame = 0, playing = null;
let trimmingNow = false;

// ---- messages ----

let toastTimer = 0;
function toast(text, isError = false, path = null) {
  const t = $('#toast');
  t.replaceChildren(text, path ? make('button', { className: 'link', textContent: 'Show in folder', onclick: () => run('reveal', path) }) : '');
  t.className = 'show' + (isError ? ' error' : '');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.className = ''; }, isError ? 9000 : 4500);
}
/* a command whose failure is only shown */
const run = (...args) => Bridge.call(...args).catch(e => { toast(e.message, true); return null; });
/* mistakes in the page go to the log */
const report = text => { Bridge.call('log', text).catch(() => {}); };
window.addEventListener('error', e => report(`${e.message} at ${e.filename}:${e.lineno}`));
window.addEventListener('unhandledrejection', e => report(`${(e.reason && e.reason.stack) || e.reason}`));
let saveTimer = 0;
function save() { clearTimeout(saveTimer); saveTimer = setTimeout(() => run('save_settings', prefs), 400); }

// ---- encoders and settings ----

const encoderOf = id => encoders.find(e => e.id === id) || null;
/* a side keeps an encoder that is missing now, because it can come back */
const nameOf = id => id === ORIGINAL ? 'Original' : (encoderOf(id) || { name: id }).name;
const optsOf = id => prefs.opts[id] = prefs.opts[id] || {};
const valueOf = (id, param) => { const v = optsOf(id)[param.key]; return v === undefined ? param.default : v; };
const settingsOf = id => Object.fromEntries(encoderOf(id).params.map(p => [p.key, valueOf(id, p)]));
/* the ticked encoders: only these start on their own, after a clip is made */
const ticked = () => prefs.use.filter(encoderOf);
/* the encoders that take part: the ticked ones, and those on the sides, which only the Encode button starts */
const lanes = () => [...new Set([...prefs.use, prefs.a, prefs.b])].filter(encoderOf);
const isTracer = id => !!(encoderOf(id) || {}).own;
const codecOf = id => (encoderOf(id) || {}).codec;
/* the encoder whose problems are listed, and to which the others are matched: a tracer, or B without one */
const subject = (ids = lanes()) => { const order = [prefs.b, prefs.a, ...ids].filter(id => ids.includes(id)); return order.find(isTracer) || order[0]; };
/* the finished encodes that the subject is compared with: those of the same codec, and one that was put next to it */
const rivalKeys = () => lanes().filter(l => l !== subject() && !isTracer(l) && results[l] && (codecOf(l) === codecOf(subject()) || l === prefs.a || l === prefs.b)).map(l => results[l].key);
const fresh = id => id !== ORIGINAL && !!wanted[id];
const color = id => id === prefs.a ? 'var(--a)' : id === prefs.b ? 'var(--b)' : '#77777e';

async function loadEncoders() {
  const answer = await run('encoders');
  if (!answer) return;
  encoders = answer.list; stamp = answer.stamp;
  showPrograms(answer);
  if (Object.keys(results).some(id => !encoderOf(id))) results = Object.fromEntries(Object.entries(results).filter(([id]) => encoderOf(id)));
}

/* asks which encodes exist for the settings as they are, and shows them */
let asked = 0;
async function refresh() {
  const id = ++asked;
  const found = clip ? await run('results', Object.fromEntries(lanes().map(l => [l, settingsOf(l)]))) : {};
  if (id !== asked || !found) return;
  wanted = found;
  for (const [l, r] of Object.entries(found)) if (r) results[l] = r;
  await findRegions(id);
}
async function findRegions(id) {
  const s = results[subject()];
  const found = s ? await run('regions', s.key, rivalKeys()) : [];
  if (id !== asked || !found) return;
  const at = regions[region] && regions[region].worst;
  regions = [...(notes ? notes.added : []), ...found];
  region = regions.findIndex(r => r.worst === at);
  cards();
  if (region < 0 && regions.length) open(notes.added.length < regions.length ? notes.added.length : 0);
  else { list(); verdict(); chart(); showFrame(); }
}
let refreshTimer = 0;
function changed(id) { wanted[id] = null; save(); showResults(); chart(); clearTimeout(refreshTimer); refreshTimer = setTimeout(refresh, 250); }

// ---- the picture ----

const time = (f, fps = clip.fps) => clock(f * fps[1] / fps[0]);
function clock(s, digits = 1) {
  s = Math.max(0, s);
  const unit = 10 ** digits, all = Math.floor(s * unit + 1e-6), rest = all % (60 * unit), minutes = Math.floor(all / 60 / unit), hours = Math.floor(minutes / 60);
  return (hours ? `${hours}:${String(minutes % 60).padStart(2, '0')}` : minutes) + ':' + (rest / unit).toFixed(digits).padStart(digits ? 3 + digits : 2, '0');
}
const keyOf = id => id === ORIGINAL ? ORIGINAL : results[id] ? results[id].key : null;

let showing = false, again = false, blocksFor = '';
async function showFrame() {
  if (!clip || !$('#trim').hidden) return;
  if (showing) { again = true; return; }                  // one at a time, and the newest wins
  showing = true;
  do {
    again = false;
    const f = frame;
    try { (await loadFrame(f, true))(); } catch (e) { toast(e.message, true); }
    showBlocks(f);
  } while (again && !playing);
  showing = false;
}
/* gets a frame of both sides; the function it gives puts them on screen */
async function loadFrame(f, source, how = '') {
  const slots = [['a', keyOf(prefs.a)], ['b', keyOf(prefs.b)]];
  if (source || slots.some(s => !s[1])) slots.push(['source', ORIGINAL]);
  const shows = await Promise.all(slots.map(([slot, key]) => key ? View.load(slot, { token: `${key}-${f}${how}`, w: clip.w, h: clip.h }) : () => View.clear(slot)));
  return () => { for (const show of shows) show(); };
}
/* red squares around the parts that lost the most, on the worst frame of a region */
async function showBlocks(f) {
  const r = regions[region], s = subject(), seen = prefs.b === s || prefs.a === s;
  const show = r && r.worst === f && seen && results[s] && !playing;
  const rivals = rivalKeys();
  const id = blocksFor = show ? [f, results[s].key, ...rivals].join() : '';
  if (!show) { View.outline([]); return; }
  const blocks = await Bridge.call('blocks', f, results[s].key, rivals).catch(() => []);
  if (id === blocksFor) View.outline(blocks);
}
function labels() {
  if (trimmingNow) return;
  for (const slot of ['a', 'b']) {
    const id = prefs[slot], out = $('#label' + slot.toUpperCase()), r = results[id];
    out.replaceChildren(make('b', { textContent: slot.toUpperCase() }), nameOf(id) + (r ? ` q${r.opts.q}` : ''),
      id === ORIGINAL ? '' : make('span', { className: 'mono', textContent: r ? scores(r)[frame].toFixed(1) : 'not encoded' }));
  }
  $('#clock').textContent = clip ? `${time(frame)}  frame ${frame}` : '';
}

// ---- the chart ----

const scores = r => prefs.metric === 'butter' ? r.butter.norm : r.ssimu2;
const mean = list => list.reduce((sum, v) => sum + v, 0) / list.length;
const low = list => Float64Array.from(list).sort()[Math.floor(list.length * 0.05)];
let base = '';                                            // all of the chart but the line at the shown frame

function chart() {
  const box = $('#chart'), W = box.clientWidth, H = box.clientHeight, have = lanes().filter(id => results[id]);
  if (!W || !H) return;
  $('#keys').replaceChildren(...have.map(id => { const k = make('span', { className: 'key', textContent: nameOf(id) }); k.style.setProperty('--c', color(id)); return k; }));
  if (!clip || !have.length) {
    box.replaceChildren(make('div', { className: 'none', textContent: clip ? 'Press Encode to see the score of every frame here' : '' }));
    labels(); return;
  }
  const left = 34, bottom = 14, n = clip.frames, lines = have.map(id => scores(results[id]));
  let from = Infinity, to = -Infinity;
  for (const l of lines) for (const v of l) { if (v < from) from = v; if (v > to) to = v; }
  const pad = Math.max((to - from) * 0.08, 0.05); from -= pad; to += pad;
  const X = f => left + f / (n - 1) * (W - left - 4);
  const Y = v => { const t = (v - from) / (to - from); return 4 + (prefs.metric === 'butter' ? t : 1 - t) * (H - bottom - 8); };
  const step = niceStep((to - from) / 4), digits = Math.max(0, -Math.floor(Math.log10(step) + 1e-9)), parts = [];
  for (let v = Math.ceil(from / step) * step; v <= to; v += step) parts.push(`<line x1="${left}" x2="${W}" y1="${Y(v)}" y2="${Y(v)}" stroke="var(--line)"/><text x="${left - 6}" y="${Y(v) + 3}" text-anchor="end">${v.toFixed(digits)}</text>`);
  regions.forEach((r, i) => parts.push(`<rect x="${X(r.from)}" y="2" width="${Math.max(3, X(r.to) - X(r.from))}" height="${H - bottom - 4}" rx="3" fill="${i === region ? 'rgba(255,107,107,.26)' : 'rgba(255,107,107,.11)'}"/>`));
  if (clip.cuts.length < W / 12) for (const cut of clip.cuts) parts.push(`<line x1="${X(cut)}" x2="${X(cut)}" y1="2" y2="${H - bottom}" stroke="#5d5d60" stroke-dasharray="2 3"/>`);
  const fps = clip.fps[0] / clip.fps[1], tick = niceStep(n / fps / (W / 90), true);
  for (let s = 0; s <= n / fps; s += tick) parts.push(`<text x="${Math.min(X(s * fps), W - 14)}" y="${H - 2}" text-anchor="middle">${tick < 1 ? s.toFixed(1) : clock(s, 0)}</text>`);
  const front = id => id === prefs.a || id === prefs.b;
  for (const id of [...have].sort((p, q) => front(p) - front(q))) parts.push(`<path fill="none" stroke="${color(id)}" stroke-width="${front(id) ? 1.75 : 1}" stroke-linejoin="round" opacity="${fresh(id) ? 1 : .35}" d="${line(scores(results[id]), X, Y, W)}"/>`);
  parts.push(`<line id="now" y1="0" y2="${H - bottom}" stroke="rgba(255,255,255,.9)" stroke-width="2"/>`);
  box.innerHTML = `<svg role="img" aria-label="Score of every frame">${parts.join('')}</svg>`;
  box.dataset.left = left;
  cursor();
}
/* a long clip has many frames for each screen column: then a column shows its lowest and highest */
function line(values, X, Y, W) {
  const n = values.length;
  if (n <= W * 2) return 'M' + values.map((v, f) => `${X(f).toFixed(1)},${Y(v).toFixed(1)}`).join('L');
  const points = [], size = n / W;
  for (let c = 0; c < W; c++) {
    let small = Infinity, large = -Infinity;
    const start = Math.floor(c * size), end = Math.min(n, Math.floor((c + 1) * size));
    for (let f = start; f < end; f++) { if (values[f] < small) small = values[f]; if (values[f] > large) large = values[f]; }
    points.push(`${X(start).toFixed(1)},${Y(small).toFixed(1)}`, `${X(start).toFixed(1)},${Y(large).toFixed(1)}`);
  }
  return 'M' + points.join('L');
}
function niceStep(rough, seconds = false) {
  if (seconds && rough > 5) return [10, 15, 30, 60, 120, 300, 600, 1200, 1800, 3600, 7200].find(s => s >= rough) || 14400;
  const unit = 10 ** Math.floor(Math.log10(rough));
  return unit * [1, 2, 5, 10].find(m => m * unit >= rough);
}
function cursor() {
  const now = $('#now'), box = $('#chart');
  if (now) { const left = +box.dataset.left, x = left + frame / (clip.frames - 1) * (box.clientWidth - left - 4); now.setAttribute('x1', x); now.setAttribute('x2', x); }
  labels();
}
function seek(f) { if (!clip) return; frame = clamp(Math.round(f), 0, clip.frames - 1); cursor(); showFrame(); }

// ---- the regions ----

const REASONS = {
  behind: ['Behind rivals', v => `${v.toFixed(1)} points under the better rival`],
  weak: ['Weak frame', v => `Scores ${v.toFixed(1)}, among the lowest 5%`],
  local: ['Local damage', v => `Worst spot ${v.toFixed(1)} in Butteraugli`],
  sudden: ['Sudden change', v => `Jumps ${v.toFixed(1)} points in one frame`],
  yours: ['Added by you', () => ''],
};
const reasonsText = r => r.why.map(w => REASONS[w.reason][0]).join(', ');
const noteOf = r => notes.verdicts[r.worst] || {};
function setNote(r, value) { notes.verdicts[r.worst] = { ...noteOf(r), ...value }; run('save_notes', notes); }

function list() {
  $('#count').textContent = regions.length;
  $('#addRegion').disabled = !clip; $('#exportBtn').disabled = !regions.length;
  const key = clip && (keyOf(subject()) || ORIGINAL);
  $('#fileList').replaceChildren(...regions.map((r, i) => make('li', {
    className: (i === region ? 'current ' : '') + ({ real: 'fault', no: 'hidden-fault' }[noteOf(r).verdict] || ''), title: reasonsText(r), onclick: () => open(i) },
  make('img', { alt: '', loading: 'lazy', src: `/thumb/${key}-${r.worst}` }),
  make('span', { className: 'two' }, make('span', { className: 'mono', textContent: `${time(r.from)} – ${time(r.to + 1)}` }), make('span', { className: 'muted', textContent: reasonsText(r) })),
  r.why[0].reason === 'yours' ? make('button', { className: 'remove', textContent: '×', title: 'Remove from the list', onclick(e) { e.stopPropagation(); removeRegion(r); } }) : null)));
}
function open(i) {
  stop(); region = i;
  list(); verdict(); chart(); seek(regions[i].worst);
  const row = $('#fileList .current');
  if (row) row.scrollIntoView({ block: 'nearest' });
}
function verdict() {
  const r = regions[region], box = $('#verdict');
  box.hidden = !r;
  if (!r) return;
  const note = noteOf(r), mark = (value, text) => make('button', { textContent: text, className: note.verdict === value ? 'on' : '', onclick() { setNote(r, { verdict: noteOf(r).verdict === value ? null : value }); list(); verdict(); } });
  const input = make('input', { type: 'text', placeholder: 'Note', value: note.note || '', onchange: () => setNote(r, { note: input.value }), onkeydown(e) { if (e.key === 'Enter') input.blur(); } });
  box.replaceChildren(make('h2', { textContent: `Region ${region + 1}`, title: `${clock(clip.start + r.worst * clip.fps[1] / clip.fps[0], 3)} in the original video` }),
    ...r.why.map(w => make('div', { className: 'why' }, make('b', { textContent: REASONS[w.reason][0] }), make('span', { className: 'muted', textContent: REASONS[w.reason][1](w.value) }))),
    make('div', { className: 'seg' }, mark('real', 'Real fault'), mark('no', 'Not visible')), input);
}
function addRegion() {
  if (!clip) return;
  if (regions.some(r => r.worst === frame)) { toast('This frame is in the list already'); return; }
  const half = Math.round(clip.fps[0] / clip.fps[1] / 2);
  notes.added.push({ from: Math.max(0, frame - half), to: Math.min(clip.frames - 1, frame + half), worst: frame, why: [{ reason: 'yours', value: 0 }] });
  run('save_notes', notes);
  regions.splice(notes.added.length - 1, 0, notes.added[notes.added.length - 1]);
  region = notes.added.length - 1;
  list(); verdict(); chart(); showBlocks(frame);
}
function removeRegion(r) {
  notes.added = notes.added.filter(o => o !== r); regions = regions.filter(o => o !== r);
  run('save_notes', notes);
  region = Math.min(region, regions.length - 1);
  list(); verdict(); chart();
}
async function exportList() {
  const saved = await run('export', regions.map(r => ({ from: r.from, to: r.to, worst: r.worst, reasons: reasonsText(r), verdict: { real: 'Real fault', no: 'Not visible' }[noteOf(r).verdict] || '', note: noteOf(r).note || '' })), keyOf(subject()) || ORIGINAL);
  if (saved) toast('Saved ' + baseName(saved.path), false, saved.path);
}

// ---- which encoders run ----

let vacant = [];                                          // the sides that show the original only because their encoder was taken out
function picker() {
  const box = $('#use'), focused = box.contains(document.activeElement) ? document.activeElement.value : null;
  box.replaceChildren(...encoders.map(e => {
    const input = make('input', { type: 'checkbox', value: e.id, checked: prefs.use.includes(e.id), disabled: encoding, onchange: () => select(e.id, input.checked) });
    return make('label', { title: encoding ? 'Stop the encoding to change this' : e.version }, input, e.name);
  }));
  if (focused !== null) { const again = [...box.querySelectorAll('input')].find(i => i.value === focused); if (again) again.focus(); }
}
function select(id, on) {
  prefs.use = prefs.use.filter(u => u !== id);
  if (on) {
    prefs.use.push(id);
    const slot = (isTracer(id) ? ['b', 'a'] : ['a', 'b']).find(s => vacant.includes(s));
    if (slot && id !== prefs.a && id !== prefs.b) { prefs[slot] = id; vacant = vacant.filter(s => s !== slot); }
  } else for (const slot of ['a', 'b']) if (prefs[slot] === id) {
    const free = ticked().find(l => l !== prefs.a && l !== prefs.b);
    prefs[slot] = free || ORIGINAL;
    if (!free) vacant.push(slot);
  }
  sidesChanged();
}

// ---- the two sides ----

function card(slot) {
  const id = prefs[slot], current = encoderOf(id), box = $('#side' + slot.toUpperCase());
  const select = make('select', { title: 'Encoder', onchange() { choose(slot, select.value); } }, make('option', { value: ORIGINAL, textContent: 'Original' }),
    ...encoders.map(e => make('option', { value: e.id, textContent: e.name })));
  if (id !== ORIGINAL && !current) select.append(make('option', { value: id, textContent: `${{ aom: 'aom', svt: 'SVT-AV1', tracer: 'av1-tracer', r264: 'r264-tracer', x264: 'x264', av2: 'av2-tracer', svtav2: 'SVT-AV2' }[id] || id} (missing)` }));
  select.setAttribute('aria-label', 'Encoder of side ' + slot.toUpperCase());
  select.value = id;
  const version = current ? current.version : '';
  box.replaceChildren(make('div', { className: 'card-head' }, make('span', { className: 'letter', textContent: slot.toUpperCase() }), select,
    version ? make('span', { className: 'version mono', textContent: version, title: version }) : null),
  ...(current ? current.params.map(p => control(slot, id, p)) : []),
  make('div', { className: 'result', id: 'result-' + slot }), make('div', { className: 'match', id: 'match-' + slot }));
}
function control(slot, id, param) {
  const set = value => { optsOf(id)[param.key] = value; changed(id); };
  const label = make('label', { textContent: param.label });
  if (param.type === 'number') {
    const range = { min: param.min, max: param.max, step: param.step, value: valueOf(id, param) };
    const slider = make('input', { type: 'range' }), number = make('input', { type: 'number' });
    for (const input of [slider, number]) { Object.assign(input, range); input.setAttribute('aria-label', param.label); }
    slider.oninput = () => { number.value = slider.value; set(+slider.value); };
    slider.onchange = () => slider.blur();
    number.onchange = () => {
      slider.value = number.value === '' || isNaN(+number.value) ? param.default : clamp(+number.value, param.min, param.max);
      number.value = slider.value; set(+slider.value);
    };
    number.onkeydown = e => { if (e.key === 'Enter') number.blur(); };
    return make('div', { className: 'param number' }, label, slider, number);
  }
  if (param.type === 'text') {
    const input = make('input', { type: 'text', value: valueOf(id, param), spellcheck: false, placeholder: '--option value', title: 'Added to the command line as it is', onchange: () => set(input.value), onkeydown(e) { if (e.key === 'Enter') input.blur(); } });
    input.setAttribute('aria-label', param.label);
    return make('div', { className: 'param' }, label, input);
  }
  return make('div', { className: 'param' }, label, make('div', { className: 'seg' }, ...param.options.map(([value, text]) => make('button', {
    textContent: text, className: value === valueOf(id, param) ? 'on' : '', onclick() { set(value); card(slot); showResults(); } }))));
}

const pair = (title, value, className = '') => make('dl', { className }, make('dt', { textContent: title }), make('dd', { textContent: value }));
const fpsText = v => (v < 9.95 ? v.toFixed(v < 0.995 ? 2 : 1) : Math.round(v)) + ' fps';
/* the time, with the frames per second in small */
function timePair(r) {
  const out = pair('Encode time', longTime(r.seconds));
  if (clip && r.seconds > 0) out.lastChild.append(make('small', { textContent: fpsText(clip.frames / r.seconds), title: 'Frames per second, over all passes and with reading the clip' }));
  return out;
}
const longTime = s => s < 60 ? timeText(s * 1000) : clock(s, 0) + ' min';
function showResults() {
  const seconds = clip ? clip.frames * clip.fps[1] / clip.fps[0] : 1;
  for (const slot of ['a', 'b']) {
    const id = prefs[slot], out = $('#result-' + slot), r = results[id], other = prefs[slot === 'a' ? 'b' : 'a'], name = slot === 'a' ? 'B' : 'A', match = $('#match-' + slot);
    if (!out) continue;
    out.classList.toggle('stale', !!r && !fresh(id));
    match.replaceChildren();
    if (id === ORIGINAL) { out.replaceChildren(make('div', { className: 'more', textContent: 'The clip as the encoders get it' })); continue; }
    if (!r) { out.replaceChildren(make('div', { className: 'more', textContent: !encoderOf(id) ? 'Add it in the Encoders menu' : clip ? 'Not encoded yet' : '' })); }
    else out.replaceChildren(pair('Size', bytesText(r.size), 'size'), timePair(r), pair('SSIMULACRA 2', mean(r.ssimu2).toFixed(2)),
      make('div', { className: 'more mono', textContent: fresh(id) ? `${(r.size * 8 / seconds / 1e6).toFixed(2)} Mbit/s · lowest 5%: ${low(r.ssimu2).toFixed(1)} · CVVDP ${r.cvvdp.toFixed(2)}`
        : `These are for ${Object.values(r.opts).filter(Boolean).length > 1 ? 'the earlier settings, ' : ''}q${r.opts.q}. Encode to update.` }));
    if (encoderOf(other) && encoderOf(id)) for (const by of ['size', 'score']) match.append(make('button', { textContent: `Match ${name}'s ${by}`, disabled: !!job || !clip || ![other, id].every(i => prefs.use.includes(i)), onclick: () => encode([other, id], by, other),
      title: [other, id].every(i => prefs.use.includes(i)) ? `Find the quality whose ${by} is closest to ${name}'s` : 'Tick both encoders under Encode with to use this' }));
  }
  versus(); labels();
  const tracer = lanes().find(isTracer);
  $('#rivals').replaceChildren(...[...lanes().filter(id => !isTracer(id)), ORIGINAL].map(id => make('button', { textContent: `vs ${nameOf(id)}`, title: nameOf(id), className: prefs.a === id && (isTracer(prefs.b) || !tracer) ? 'on' : '',
    onclick() {
      const fits = lanes().find(l => isTracer(l) && codecOf(l) === codecOf(id));
      if (fits ? !isTracer(prefs.b) || codecOf(prefs.b) !== codecOf(id) : tracer && !isTracer(prefs.b)) { prefs.b = fits || tracer; prefs.a = id; }
      choose('a', id);
    } })));
  $('#encodeBtn').disabled = !job && (!clip || !lanes().length);
}
function versus() {
  const text = $('#versusText'), a = results[prefs.a], b = results[prefs.b];
  text.replaceChildren();
  if (!a || !b || prefs.a === prefs.b || !fresh(prefs.a) || !fresh(prefs.b)) return;
  const percent = (b.size / a.size - 1) * 100, d = mean(b.ssimu2) - mean(a.ssimu2), times = b.seconds / a.seconds;
  const size = Math.abs(percent) < 0.05 ? 'B has the same size' : `B is ${Math.abs(percent).toFixed(1)}% ${percent < 0 ? 'smaller' : 'larger'}`;
  text.append(prefs.mode === 'size' && Math.abs(percent) > 5 ? make('span', { className: 'off', title: 'The sizes are not close enough for a fair comparison of the scores', textContent: size }) : size,
    Math.abs(d) < 0.005 ? ', same score' : `, scores ${Math.abs(d).toFixed(2)} ${d > 0 ? 'higher' : 'lower'}`, make('br'),
    times >= 1 ? `and took ${times.toFixed(1)}x as long` : `and was ${(1 / times).toFixed(1)}x as fast`);
}
function cards() { picker(); card('a'); card('b'); showResults(); }
function sidesChanged() { save(); stop(); cards(); refresh(); }
function choose(slot, id) {
  const other = slot === 'a' ? 'b' : 'a';
  if (id === prefs[other]) prefs[other] = prefs[slot];    // the same on both sides says nothing, so they change places
  prefs[slot] = id; vacant = [];
  sidesChanged();
}
function swap() { vacant = vacant.map(s => s === 'a' ? 'b' : 'a'); [prefs.a, prefs.b] = [prefs.b, prefs.a]; View.swap(); save(); cards(); chart(); showFrame(); }

// ---- running work ----

let job = null;                                           // what to do when it ends
let encoding = false;                                     // whether the job encodes, so that the selection has to wait
async function start(name, args, ended) {
  if (job) return;
  if (await run(name, ...args) === null) return;
  job = ended; encoding = name === 'run';
  busy(true); picker(); showResults();
  for (;;) {
    await new Promise(r => setTimeout(r, 250));
    const now = await Bridge.call('job').catch(() => null);
    if (!now) continue;
    $('#export .progress i').style.width = now.part * 100 + '%';
    $('#note').textContent = now.running ? `${now.text} · ${Math.round(now.part * 100)}%` : '';
    if (now.running) continue;
    job = null; encoding = false;
    busy(false); picker(); showResults();
    if (now.problem) toast(now.problem, true);
    await ended(now.result, now.problem);
    return;
  }
}
function busy(on) {
  $('#export .progress').hidden = !on;
  $('#export .progress i').style.width = '0';
  const button = $('#encodeBtn');
  button.classList.toggle('primary', !on);
  button.replaceChildren(...(on ? ['Stop'] : ['Encode ', make('kbd', { textContent: 'Ctrl+Enter' })]));
  for (const id of ['#makeClip', '#asIs', '#rebuildBtn', '#keepBtn', '#clearWork', '#openVideo']) $(id).disabled = on;
}
function encode(ids = lanes(), mode = prefs.mode, reference = subject(ids)) {
  if (!clip) return;
  if (!ids.length) { toast('Select an encoder first.', true); return; }
  start('run', [Object.fromEntries(ids.map(id => [id, settingsOf(id)])), mode, reference], async result => {
    if (result) for (const [id, opts] of Object.entries(result.opts)) prefs.opts[id] = opts;
    save(); cards();
    await refresh();
  });
}

// ---- playing: the region in a loop ----

function stop() { if (playing) { playing.on = false; playing = null; $('#playBtn').classList.remove('on'); $('#note').textContent = ''; } }
async function play() {
  if (playing) { stop(); showFrame(); return; }
  const r = regions[region] || { from: frame, to: clip ? clip.frames - 1 : 0 };
  if (!clip) return;
  const me = playing = { on: true }, wait = 1000 * clip.fps[1] / clip.fps[0];
  $('#playBtn').classList.add('on'); View.outline([]); blocksFor = '';
  const after = f => f >= r.to ? r.from : f + 1, ahead = [];
  let next = performance.now(), slow = 0, counted = 0, coming = r.from;
  while (me.on) {
    // some frames are always on their way, so that waiting for one does not hold up the others
    while (ahead.length < 4) { const f = coming; ahead.push([f, loadFrame(f, false, '?quick')]); ahead[ahead.length - 1][1].catch(() => {}); coming = after(coming); }
    const [f, loading] = ahead.shift();
    let show;
    try { show = await loading; } catch (e) { toast(e.message, true); stop(); return; }
    const early = next - performance.now();
    await new Promise(done => setTimeout(done, Math.max(0, early)));
    if (!me.on) return;
    show(); frame = f; cursor();
    next += wait;
    if (early < -wait) { slow++; next = performance.now(); }   // so slow that the motion is not real: say so
    if (++counted > r.to - r.from) {
      $('#note').textContent = slow > counted / 4 ? 'Slower than the video' + ($('#mpvBtn').hidden ? '' : '. Open it in mpv for the real speed.') : '';
      slow = counted = 0;
    }
  }
}

// ---- the video and the clip ----

async function openVideo(path) {
  if (job) { toast('Stop the encoding before you open another video.', true); return; }
  const info = await run('open', path);
  if (!info) return;
  stop();
  video = info; clip = null; notes = null; results = {}; wanted = {}; regions = []; region = -1; frame = 0;
  $('#fileName').textContent = info.name;
  $('#fileName').title = info.path;
  const fps = info.fps[0] / info.fps[1], kind = { 16: ' · HDR10', 18: ' · HLG' }[info.transfer] || '';
  $('#fileInfo').textContent = `${info.w}×${info.h} · ${+fps.toFixed(3)} fps${kind} · ${clock(info.seconds, 0)}`;
  $('#clipCard').hidden = true;
  const length = Math.min(info.seconds, prefs.seconds), from = Math.max(0, (info.seconds - length) / 2);
  range.from = from; range.to = from + length;
  $('#trim').replaceChildren();
  View.reset(null); View.outline([]);
  cards(); list(); verdict(); trimming(true);
}
const range = { from: 0, to: 1 };                          // seconds in the video
const frameSeconds = () => video.fps[1] / video.fps[0];
const countOf = () => Math.max(2, Math.round((range.to - range.from) / frameSeconds()));

function trimming(on) {
  if (!video) return;
  trimmingNow = on;
  View.setSplit(!on && prefs.split);
  for (const id of ['headScores', 'chart']) $('#' + id).hidden = on;
  for (const id of ['headTrim', 'trim']) $('#' + id).hidden = !on;
  $('#clipCard').classList.toggle('on', on);
  if (on) { stop(); View.outline([]); trim(); peek(range.from); }
  else { View.reset({ w: clip.w, h: clip.h, alpha: false }); chart(); showFrame(); }
}
function setRange(key, value) {
  const least = 2 * frameSeconds();
  value = Math.round(value / frameSeconds()) * frameSeconds();
  range[key] = key === 'from' ? clamp(value, 0, range.to - least) : clamp(value, range.from + least, video.seconds);
  trim(); peek(key === 'from' ? range.from : range.to - frameSeconds());
}
/* the frame of the video at an edge of the clip */
let peekAt = null, peeking = false;
async function peek(second) {
  peekAt = Math.max(0, second);
  if (peeking) return;
  peeking = true;
  while (peekAt !== null) {
    const at = peekAt, from = video; peekAt = null;
    try {
      const show = await View.load('source', { token: 'video@' + at.toFixed(4), w: video.w, h: video.h });
      if ($('#trim').hidden || from !== video) continue;
      View.reset({ w: video.w, h: video.h, alpha: false });
      show(); for (const id of ['#labelA', '#labelB']) $(id).replaceChildren('Original', make('span', { className: 'mono', textContent: clock(at, 3) }));
    } catch (e) { if (peekAt === null) toast(e.message, true); }
  }
  peeking = false;
}
function trim() {
  const box = $('#trim'), all = video.seconds;
  if (!box.children.length) {
    for (let i = 0; i < 14; i++) box.append(make('img', { src: `/film?t=${((i + 0.5) / 14 * all).toFixed(3)}&v=${encodeURIComponent(video.stamp.join())}`, alt: '' }));
    box.append(make('div', { className: 'out', id: 'outL' }), make('div', { className: 'out', id: 'outR' }));
    for (const key of ['from', 'to']) {
      const edge = make('button', { className: 'edge', id: 'edge-' + key });
      edge.setAttribute('aria-label', key === 'from' ? 'Start of the clip' : 'End of the clip');
      edge.onpointerdown = e => { e.stopPropagation(); edge.setPointerCapture(e.pointerId); edge.onpointermove = m => setRange(key, at(m)); };
      edge.onpointerup = edge.onpointercancel = () => { edge.onpointermove = null; };
      edge.onkeydown = e => { const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key]; if (by) { e.preventDefault(); e.stopPropagation(); setRange(key, range[key] + by * frameSeconds() * (e.shiftKey ? 24 : 1)); } };
      box.append(edge);
    }
    const at = e => { const r = box.getBoundingClientRect(); return (e.clientX - r.left) / r.width * video.seconds; };
    /* a press on the strip moves the whole clip there */
    box.onpointerdown = e => {
      box.setPointerCapture(e.pointerId);
      const move = m => { const length = range.to - range.from; range.from = clamp(at(m) - length / 2, 0, video.seconds - length); range.from = Math.round(range.from / frameSeconds()) * frameSeconds(); range.to = range.from + length; trim(); peek(range.from); };
      move(e); box.onpointermove = move;
    };
    box.onpointerup = box.onpointercancel = () => { box.onpointermove = null; };
  }
  $('#outL').style.cssText = `left:0;width:${range.from / all * 100}%`;
  $('#outR').style.cssText = `right:0;width:${(1 - range.to / all) * 100}%`;
  $('#edge-from').style.left = range.from / all * 100 + '%'; $('#edge-to').style.left = range.to / all * 100 + '%';
  $('#trimFrom').value = clock(range.from, 3); $('#trimTo').value = clock(range.to, 3);
  $('#trimText').textContent = `${countOf()} frames`;
  $('#asIs').title = video.as_is ? 'Compare the whole video, without making a clip' : 'Compare the whole video. It is stored without loss as 10-bit 4:2:0 first, because the encoders can\'t take it as it is';
}
function typed(key) {
  const parts = $(key === 'from' ? '#trimFrom' : '#trimTo').value.trim().split(':').map(Number);
  if (parts.some(isNaN)) { trim(); return; }
  setRange(key, parts.reduce((sum, v) => sum * 60 + v, 0));
}
function makeClip(whole) {
  if (!video) return;
  if (!whole) { prefs.seconds = Math.round((range.to - range.from) * 1000) / 1000; save(); }
  start('make_clip', whole ? [0, 0] : [range.from, countOf()], async made => {
    if (!made) return;
    clip = made; notes = made.notes; results = {}; wanted = {}; regions = []; region = -1; frame = 0;
    $('#clipThumb').src = `/thumb/src-0?c=${clip.id}`;
    $('#clipText').textContent = whole ? 'Whole video' : `${clock(clip.start)} – ${clock(clip.start + clip.frames * clip.fps[1] / clip.fps[0])}`;
    $('#clipCard').hidden = false;
    trimming(false);
    await refresh();
    if (!ticked().every(fresh)) encode(ticked());
  });
}
async function pick() { const paths = await run('pick'); if (paths && paths.length) openVideo(paths[0]); }

// ---- the Encoders menu ----

let programsInfo = null;
function showPrograms(info) {
  programsInfo = info;
  const tracer = encoderOf(prefs.build);
  $('#tracerName').textContent = [...$('#buildKind').children].find(b => b.dataset.v === prefs.build).textContent;
  if (document.activeElement !== $('#tracerSource')) $('#tracerSource').value = info.sources[prefs.build];
  $('#tracerVersion').textContent = tracer ? tracer.version || 'built' : 'not built';
  $('#buildList').textContent = encoders.map(e => e.name + (e.version && !e.name.includes(e.version) ? ` ${e.version}` : '')).join(', ') || 'None yet.';
  $('#mpvBtn').hidden = !info.programs.mpv.found;
  $('#encodersFolder').onclick = () => run('reveal', info.folder);
  $('#programs').replaceChildren(...[['ffvship', 'FFVship'], ['ffmpeg', 'FFmpeg'], ['mpv', 'mpv']].map(([name, title]) => {
    const { given, found } = info.programs[name];
    const input = make('input', { type: 'text', value: given, placeholder: found || 'Path of the program', title: found, spellcheck: false, async onchange() { const now = await run('set_program', name, input.value); if (now) showPrograms(now); } });
    input.setAttribute('aria-label', 'Path of ' + title);
    return make('div', { className: 'source-row' }, make('span', { textContent: title }), input, make('span', { className: 'mono' + (found || name === 'mpv' ? '' : ' missing'), textContent: found ? 'found' : 'not found' }));
  }));
}
async function toggleMenu() {
  const pop = $('#pop2');
  pop.hidden = !pop.hidden;
  $('#encodersBtn').classList.toggle('on', !pop.hidden);
  if (pop.hidden) return;
  loadEncoders();
  const space = await run('space');
  if (space !== null) $('#space').textContent = `${(space / 2 ** 30).toFixed(2)} GB on the disk`;
}
function rebuild() {
  const message = $('#buildMsg');
  message.hidden = false; message.className = 'msg'; message.textContent = 'Building… (up to a few minutes the first time)';
  start('rebuild', [prefs.build, $('#tracerSource').value], async (_, error) => {
    message.className = 'msg' + (error ? ' error' : '');
    message.textContent = error || 'Built. Encode to use the new build.';
    await loadEncoders(); cards(); refresh();
  }).then(() => { if (message.textContent.startsWith('Building')) message.hidden = true; });
}
/* encoder programs can come and go while the inspector runs */
async function checkEncoders() {
  if (job) return;
  const now = await Bridge.call('encoders_stamp').catch(() => stamp);
  if (now === stamp || job) return;
  await loadEncoders(); cards(); refresh();
}

// ---- buttons and keys ----

function setSplit(on) { prefs.split = on; $('#splitBtn').classList.toggle('on', on); View.setSplit(on); save(); }
function seg(id, key, after) {
  const box = $(id), show = () => { for (const b of box.children) b.classList.toggle('on', b.dataset.v === prefs[key]); };
  box.onclick = e => { if (e.target.dataset.v) { prefs[key] = e.target.dataset.v; show(); save(); after(); } };
  return show;
}
const showMode = seg('#mode', 'mode', () => versus());
const showMetric = seg('#metric', 'metric', () => chart());
const showBuild = seg('#buildKind', 'build', () => { if (programsInfo) showPrograms(programsInfo); });
const next = by => { if (regions.length) open((region + by + regions.length) % regions.length); };
const encodeOrStop = () => { if (job) run('stop'); else encode(); };
$('#openVideo').onclick = pick;
$('#clipCard').onclick = () => { if (!job) trimming($('#trim').hidden); };
$('#makeClip').onclick = () => makeClip(false);
$('#asIs').onclick = () => makeClip(true);
$('#trimFrom').onchange = () => typed('from');
$('#trimTo').onchange = () => typed('to');
$('#prevBtn').onclick = () => next(-1);
$('#nextBtn').onclick = () => next(1);
$('#playBtn').onclick = play;
$('#mpvBtn').onclick = () => {
  const r = regions[region], a = keyOf(prefs.a), b = keyOf(prefs.b);
  if (clip && a && b) { stop(); run('mpv', a, b, r ? r.from : 0, r ? r.to : clip.frames - 1); } else toast('Encode first');
};
$('#swapBtn').onclick = swap;
$('#splitBtn').onclick = () => setSplit(!prefs.split);
$('#encodeBtn').onclick = encodeOrStop;
$('#addRegion').onclick = addRegion;
$('#exportBtn').onclick = exportList;
$('#encodersBtn').onclick = toggleMenu;
$('#rebuildBtn').onclick = rebuild;
$('#keepBtn').onclick = async () => { if (await run('keep', prefs.build, $('#keepName').value)) { $('#keepName').value = ''; await loadEncoders(); cards(); } };
$('#clearWork').onclick = async () => { const left = await run('clear_work'); if (left !== null) $('#space').textContent = `${(left / 2 ** 30).toFixed(2)} GB on the disk`; };
document.addEventListener('pointerdown', e => { if (!$('#pop2').hidden && !e.target.closest('#pop2, #encodersBtn')) toggleMenu(); }, true);
const frameAt = e => { const r = $('#chart').getBoundingClientRect(), left = +$('#chart').dataset.left; return (e.clientX - r.left - left) / (r.width - left - 4) * (clip.frames - 1); };
$('#chart').onpointerdown = e => {
  if (!clip || !$('#now')) return;
  stop(); $('#chart').setPointerCapture(e.pointerId);
  const f = frameAt(e), hit = regions.findIndex(r => f >= r.from && f <= r.to);
  if (hit >= 0 && hit !== region) { region = hit; list(); verdict(); chart(); }
  seek(f); $('#chart').onpointermove = m => seek(frameAt(m));
};
$('#chart').onpointerup = $('#chart').onpointercancel = () => { $('#chart').onpointermove = null; };

const HOLD = { a: 'a', b: 'b', '\\': 'source' };
window.addEventListener('keydown', e => {
  const key = e.key.toLowerCase(), typing = e.target.matches('input[type=text], input[type=number]');
  if (e.ctrlKey || e.metaKey) {
    if (key === 'enter') { e.preventDefault(); if (!job) encode(); }
    else if (key === 'o') { e.preventDefault(); if (!job) pick(); }
    return;
  }
  if (key === 'escape' && !$('#pop2').hidden) { toggleMenu(); return; }
  if (typing || e.altKey || e.target.closest('#pop2')) return;
  const onControl = e.target.matches('button, select, input');
  if (HOLD[key]) View.hold(HOLD[key]);
  else if (key === '0') View.fit();
  else if (key === '1') View.zoomTo(1);
  else if (key === '+' || key === '=') View.zoomBy(1.25);
  else if (key === '-') View.zoomBy(0.8);
  else if (key === 'tab' && !prefs.split && !onControl) { e.preventDefault(); View.flip(); }
  else if (!clip || !$('#trim').hidden) return;
  else if (key === 'x' && !e.repeat) swap();
  else if (key === 'n') next(1);
  else if (key === 'p') next(-1);
  else if (key === 'm') addRegion();
  else if (key === ' ' && !e.target.matches('select, input')) { e.preventDefault(); if (onControl) e.target.blur(); play(); }
  else if ((key === 'arrowleft' || key === 'arrowright') && !e.target.matches('select, input')) { e.preventDefault(); stop(); seek(frame + (key === 'arrowright' ? 1 : -1)); }
});
window.addEventListener('keyup', e => { if (HOLD[e.key.toLowerCase()]) View.hold(null); else if (e.key === ' ' && e.target.matches('button')) e.preventDefault(); });
window.addEventListener('blur', () => View.hold(null));
window.addEventListener('contextmenu', e => { if (!e.target.matches('input')) e.preventDefault(); });
window.addEventListener('dragover', e => e.preventDefault());
window.addEventListener('drop', e => e.preventDefault());
Bridge.on('files', paths => { if (paths.length) openVideo(paths[0]); });

(async () => {
  const state = await run('state') || { settings: {}, initial: [] };
  Object.assign(prefs, state.settings);
  prefs.use = prefs.use || [...new Set([...FAMILY, prefs.a, prefs.b])].filter(id => id !== ORIGINAL);
  if (!state.window) $('#openVideo').title = 'Start the app with a video, or open it in its window';
  setSplit(prefs.split); showMode(); showMetric(); showBuild();
  await loadEncoders();
  cards(); list(); verdict(); chart();
  if (!encoders.length) toast('No encoders yet. Open the Encoders menu to add them.', true);
  new ResizeObserver(() => { if ($('#trim').hidden) chart(); }).observe($('#chart'));
  setInterval(checkEncoders, 2000);
  if (state.initial.length) openVideo(state.initial[0]);
})();
