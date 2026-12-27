'use strict';
/* The image list, saving, the Tracers menu, the keyboard and the window. */

let files = [], current = -1, opening = 0;
const prefs = { split: true, save: 'b' };

// ---- messages ----

let toastTimer = 0;
function toast(text, isError = false, path = null) {
  const t = $('#toast');
  t.replaceChildren(text, path && window.__TAURI_INTERNALS__ ? element('button', { className: 'link', textContent: 'Show in folder', onclick: () => run('reveal', path) }) : '');
  t.className = 'show' + (isError ? ' error' : '');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.className = ''; }, isError ? 8000 : 4500);
}
/* a command whose failure is only shown */
const run = (...args) => Bridge.call(...args).catch(e => { toast(e.message, true); return null; });

// ---- the image list ----

function showList() {
  $('#count').textContent = files.length;
  $('#clearBtn').hidden = !files.length;
  $('#processAll').disabled = !files.length;
  $('#processBtn').disabled = current < 0;
  $('#fileList').replaceChildren(...files.map((path, i) => {
    const image = element('img', { loading: 'lazy', alt: '', src: '/thumb?p=' + encodeURIComponent(path) });
    const remove = element('button', { className: 'remove', textContent: '×', title: 'Remove from the list', onclick(e) { e.stopPropagation(); removeFile(i); } });
    return element('li', { className: i === current ? 'current' : '', title: path, onclick: () => open(i) }, image, element('span', { className: 'name', textContent: baseName(path) }), remove);
  }));
}
function addFiles(paths) {
  if (!paths || !paths.length) { if (paths) toast('No images found there', true); return; }
  const known = new Set(files), added = paths.filter(p => !known.has(p));
  files.push(...added);
  // straight to what was dropped, also when it was in the list already
  open(files.indexOf(paths[0]));
}
function removeFile(i) {
  files.splice(i, 1);
  if (i === current) open(Math.min(i, files.length - 1));
  else { if (i < current) current--; showList(); }
}
async function open(i) {
  const id = ++opening;
  current = i;
  showList();
  const row = $('#fileList .current');
  if (row) row.scrollIntoView({ block: 'nearest' });
  $('#fileName').textContent = i < 0 ? 'No image' : baseName(files[i]);
  $('#fileInfo').textContent = '';
  if (i < 0) { View.reset(null); Sides.open(null, null); return; }
  const path = files[i];
  try {
    const source = await Bridge.call('open', path);
    if (id !== opening) return;
    $('#fileInfo').textContent = `${source.w}×${source.h} · ${source.format.toUpperCase()} · ${bytesText(source.bytes)}`;
    const show = await View.load('source', source);
    if (id !== opening) return;
    View.reset({ w: source.w, h: source.h, alpha: source.alpha });
    show();
    Sides.open(path, source);
  } catch (e) {
    if (id !== opening) return;
    View.reset(null); Sides.open(null, null);
    toast(`${baseName(path)}: ${e.message}`, true);
  }
}

// ---- saving ----

const saveSlots = () => (prefs.save === 'ab' ? ['a', 'b'] : [prefs.save]);
let saving = false;

async function process() {
  if (saving || current < 0) return;
  const requests = saveSlots().map(slot => Sides.saveRequest(slot, files[current])).filter(Boolean);
  if (!requests.length) { toast('The original has nothing to save. Choose an encoder.', true); return; }
  saving = true;
  $('#processBtn').disabled = true;
  try {
    const saved = [];
    for (const r of requests) saved.push(await Bridge.call('save', r));
    toast('Saved ' + saved.map(s => `${baseName(s.path)} (${bytesText(s.bytes)})`).join(' and '), false, saved[0].path);
  } catch (e) { toast(e.message, true); }
  saving = false;
  $('#processBtn').disabled = current < 0;
}

async function processAll() {
  const button = $('#processAll');
  if (button.classList.contains('stop')) { button.disabled = true; run('stop'); return; }
  if (saving || !files.length) return;
  const slots = saveSlots().filter(slot => Sides.saveRequest(slot, files[0]));
  if (!slots.length) { toast('The original has nothing to save. Choose an encoder.', true); return; }
  const requests = files.flatMap(path => slots.map(slot => Sides.saveRequest(slot, path)));
  const names = slots.map(slot => Sides.name(slot));
  saving = true;
  button.classList.add('stop'); button.textContent = 'Stop';
  const bar = $('#export .progress'), fill = bar.firstElementChild;
  bar.hidden = false; fill.style.width = '0';
  const timer = setInterval(async () => { fill.style.width = (await run('progress')) / requests.length * 100 + '%'; }, 300);
  const results = await run('save_all', requests);
  clearInterval(timer);
  bar.hidden = true;
  button.classList.remove('stop'); button.disabled = false; button.textContent = 'Process all';
  saving = false;
  if (!results) return;
  const good = results.filter(r => r && r.path), bad = results.filter(r => r && r.error !== undefined);
  // the list of requests goes a, b, a, b …
  const totals = names.map((name, i) => `${name}: ${bytesText(results.filter((r, n) => n % names.length === i && r && r.path).reduce((sum, r) => sum + r.bytes, 0))}`);
  toast(`Saved ${good.length} of ${requests.length} files. ${totals.join(', ')}` + (bad.length ? `. First problem: ${bad[0].error}` : ''), bad.length > 0, good.length ? good[0].path : null);
}

// ---- the Tracers menu ----

let stamp = null, rebuilding = false;

function showTracers(info) {
  $('#tracerSources').replaceChildren(...Object.entries(info.sources).map(([name, source]) => {
    const input = element('input', { type: 'text', value: source, spellcheck: false });
    input.dataset.name = name;
    input.setAttribute('aria-label', 'Source of ' + name);
    return element('div', { className: 'source-row' }, element('span', { textContent: name }), input,
      element('span', { className: 'mono', textContent: (Tracers.versions[name] || 'not built'), title: 'The commit in the current build' }));
  }));
  $('#rebuildBtn').hidden = !info.can_build;
  const kept = info.builds.filter(b => b !== 'tracers');
  $('#buildList').textContent = kept.length ? kept.join(', ') : 'None yet.';
  $('#encodersFolder').hidden = !window.__TAURI_INTERNALS__;
  $('#encodersFolder').onclick = () => run('reveal', info.folder);
}
const Tracers = { versions: {} };

async function openTracers() {
  const pop = $('#tracersPop');
  pop.hidden = !pop.hidden;
  $('#tracersBtn').classList.toggle('on', !pop.hidden);
  if (pop.hidden || rebuilding) return;
  const [info, encoders] = await Promise.all([run('tracers'), run('encoders')]);
  if (!info || !encoders) return;
  Tracers.versions = Object.fromEntries(encoders.list.map(e => [e.id, e.version]));
  showTracers(info);
}
async function rebuild() {
  if (rebuilding) return;
  const button = $('#rebuildBtn'), message = $('#tracersMsg');
  const sources = Object.fromEntries([...document.querySelectorAll('#tracerSources input')].map(i => [i.dataset.name, i.value]));
  rebuilding = true;
  button.disabled = true; button.textContent = 'Building… (up to a few minutes the first time)';
  message.hidden = true;
  try {
    const info = await Bridge.call('update_tracers', sources);
    await checkEncoders();
    Tracers.versions = Object.fromEntries((await Bridge.call('encoders')).list.map(e => [e.id, e.version]));
    showTracers(info);
    message.className = 'msg'; message.textContent = 'Built. Both sides use the new build now.';
  } catch (e) { message.className = 'msg error'; message.textContent = e.message; }
  message.hidden = false;
  button.disabled = false; button.textContent = 'Rebuild';
  rebuilding = false;
}
async function keepBuild() {
  const input = $('#keepName');
  const info = await run('keep_tracers', input.value);
  if (!info) return;
  input.value = '';
  showTracers(info);
  checkEncoders();
}
/* encoder programs can come and go while the inspector runs */
async function checkEncoders() {
  const now = await Bridge.call('encoders_stamp').catch(() => stamp);
  if (now === stamp) return;
  stamp = now;
  await Sides.loadEncoders();
  Sides.refresh();
}

// ---- keyboard, mouse, window ----

function setSplit(on) { prefs.split = on; $('#splitBtn').classList.toggle('on', on); View.setSplit(on); save(); }
function setSaveSide(side) {
  prefs.save = side;
  for (const b of $('#saveSide').children) b.classList.toggle('on', b.dataset.v === side);
  save();
}
let saveTimer = 0;
function save() { clearTimeout(saveTimer); saveTimer = setTimeout(() => run('save_settings', { ...prefs, sides: Sides.prefs }), 400); }

async function pick(what) { const paths = await run(what); if (paths && paths.length) addFiles(paths); }
$('#addFiles').onclick = () => pick('pick_files');
$('#addFolder').onclick = () => pick('pick_folder');
$('#clearBtn').onclick = () => { files = []; open(-1); };
$('#processBtn').onclick = process;
$('#processAll').onclick = processAll;
$('#splitBtn').onclick = () => setSplit(!prefs.split);
$('#saveSide').onclick = e => { if (e.target.dataset.v) setSaveSide(e.target.dataset.v); };
$('#swapBtn').onclick = () => Sides.swap();
$('#tracersBtn').onclick = openTracers;
$('#rebuildBtn').onclick = rebuild;
$('#keepBtn').onclick = keepBuild;
document.addEventListener('pointerdown', e => {
  if (!$('#tracersPop').hidden && !e.target.closest('#tracersPop, #tracersBtn')) openTracers();
}, true);

const HOLD = { a: 'a', b: 'b', '\\': 'source' };
window.addEventListener('keydown', e => {
  const key = e.key.toLowerCase(), typing = e.target.matches('input[type=text], input[type=number]');
  if (e.ctrlKey || e.metaKey) {
    if (key === 's') { e.preventDefault(); process(); }
    else if (key === 'o') { e.preventDefault(); pick('pick_files'); }
    else if (key === 'v' && !typing) { e.preventDefault(); run('paste').then(p => p && addFiles(p)); }
    return;
  }
  if (key === 'escape' && !$('#tracersPop').hidden) { openTracers(); return; }
  if (typing || e.altKey || e.target.closest('#tracersPop')) return;
  const onControl = e.target.matches('button, select, input');
  if (HOLD[key]) View.hold(HOLD[key]);
  else if (key === 'x' && !e.repeat) Sides.swap();
  else if (key === '0') View.fit();
  else if (key === '1') View.zoomTo(1);
  else if (key === '+' || key === '=') View.zoomBy(1.25);
  else if (key === '-') View.zoomBy(0.8);
  else if (key === 'tab' && !prefs.split && !onControl) { e.preventDefault(); View.flip(); }
  else if ((key === 'arrowdown' || key === 'arrowup') && !onControl) {
    e.preventDefault();
    const next = clamp(current + (key === 'arrowdown' ? 1 : -1), 0, files.length - 1);
    if (files.length && next !== current) open(next);
  }
});
window.addEventListener('keyup', e => { if (HOLD[e.key.toLowerCase()]) View.hold(null); });
window.addEventListener('blur', () => View.hold(null));
window.addEventListener('contextmenu', e => { if (!e.target.matches('input')) e.preventDefault(); });

Bridge.on('files', addFiles);
Bridge.on('drag', on => $('#viewport').classList.toggle('dropping', on));
Bridge.on('maximized', on => document.body.classList.toggle('maximized', on));

function frame(info) {
  if (!info || !info.frameless) return;
  document.body.classList.add('frameless');
  document.body.classList.toggle('maximized', info.maximized);
  let last = 0;
  $('#topbar').addEventListener('pointerdown', e => {
    if (e.button !== 0 || e.target.closest('button, input, .seg, .pop')) return;
    e.preventDefault();
    const twice = e.timeStamp - last < 400;
    last = twice ? 0 : e.timeStamp;
    run(twice ? 'window_maximize' : 'window_drag', 'caption');
  });
  for (const edge of document.querySelectorAll('.win-edge')) edge.addEventListener('pointerdown', e => { e.preventDefault(); run('window_drag', edge.dataset.edge); });
  $('#winMin').onclick = () => run('window_minimize');
  $('#winMax').onclick = () => run('window_maximize');
  $('#winClose').onclick = () => run('window_close');
}

(async () => {
  if (window.__TAURI_INTERNALS__) frame(await run('window'));
  const saved = await run('settings') || {};
  const { sides, ...own } = saved;
  Object.assign(prefs, own);
  if (sides) Object.assign(Sides.prefs, sides);
  setSplit(prefs.split); setSaveSide(prefs.save);
  Sides.onChange(save);
  showList();
  stamp = (await Sides.loadEncoders()).stamp;
  Sides.refresh();
  const initial = await run('initial_files');
  if (initial && initial.length) addFiles(initial);
  setInterval(checkEncoders, 2000);
})();
