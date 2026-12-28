'use strict';
/* How the page reaches the program: the window's one command, or a web server (examples/serve.rs). */
const Bridge = (() => {
  const tauri = window.__TAURI_INTERNALS__, handlers = {};
  return {
    /* The answer of a command. Failures are thrown; a request that a newer one replaced gives null. */
    async call(name, ...args) {
      const answer = tauri ? await tauri.invoke('call', { name, args })
        : await (await fetch('/call', { method: 'POST', body: JSON.stringify({ name, args }) })).json();
      if (answer && answer.error !== undefined) throw new Error(answer.error);
      return answer && answer.cancelled ? null : answer;
    },
    on(name, handler) { (handlers[name] = handlers[name] || []).push(handler); },
    /* called by the window (src/window.rs): 'files', 'drag', 'maximized' */
    emit(name, value) { for (const handler of handlers[name] || []) handler(value); },
  };
})();

const $ = selector => document.querySelector(selector);
/* pywebview keeps a global of its own named element, so this has another name.
   make('div', {className: 'x', onclick: f}, child, 'text', …) */
function make(tag, properties = {}, ...children) {
  const e = Object.assign(document.createElement(tag), properties);
  e.append(...children.filter(c => c !== null && c !== undefined));
  return e;
}
const clamp = (v, low, high) => Math.min(high, Math.max(low, v));
const baseName = path => path.split(/[\\/]/).pop();
const bytesText = n => n >= 1048576 ? (n / 1048576).toFixed(2) + ' MB' : (n / 1024).toFixed(n < 10240 ? 2 : 1) + ' KB';
const timeText = ms => ms < 1000 ? (ms < 10 ? ms.toFixed(1) : Math.round(ms)) + ' ms' : (ms / 1000).toFixed(2) + ' s';
