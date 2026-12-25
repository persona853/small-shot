// ------------------------------------------------------------------ addresses
class URLSearchParams {
  constructor(q = '') {
    def(this, X, []);
    if (typeof q === 'object' && q !== null) { if (q[Symbol.iterator]) for (const [k, v] of q) this.append(k, v); else for (const k of Object.keys(q)) this.append(k, q[k]); return; }
    q = String(q); if (q[0] === '?') q = q.slice(1);
    const d = s => { try { return decodeURIComponent(s.replace(/\+/g, ' ')); } catch { return s; } };
    for (const p of q.split('&')) if (p) { const i = p.indexOf('='); this[X].push(i < 0 ? [d(p), ''] : [d(p.slice(0, i)), d(p.slice(i + 1))]); }
  }
  [C]() { if (this[H]) this[H](this.toString()); }
  append(k, v) { this[X].push([String(k), String(v)]); this[C](); }
  delete(k, v) { this[X] = this[X].filter(p => p[0] !== k || v !== undefined && p[1] !== v); this[C](); }
  get(k) { const p = this[X].find(p => p[0] === String(k)); return p ? p[1] : null; }
  getAll(k) { return this[X].filter(p => p[0] === String(k)).map(p => p[1]); }
  has(k, v) { return this[X].some(p => p[0] === String(k) && (v === undefined || p[1] === v)); }
  set(k, v) { k = String(k); const i = this[X].findIndex(p => p[0] === k); if (i < 0) return this.append(k, v); this[X][i][1] = String(v); this[X] = this[X].filter((p, j) => j <= i || p[0] !== k); this[C](); }
  sort() { this[X].sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); this[C](); }
  get size() { return this[X].length; }
  forEach(f, t) { for (const [k, v] of this[X]) f.call(t, v, k, this); }
  *entries() { for (const p of this[X]) yield [p[0], p[1]]; }
  *keys() { for (const p of this[X]) yield p[0]; }
  *values() { for (const p of this[X]) yield p[1]; }
  [Symbol.iterator]() { return this.entries(); }
  toString() { const e = s => encodeURIComponent(s).replace(/%20/g, '+').replace(/[!'()~]/g, c => '%' + c.charCodeAt(0).toString(16).toUpperCase()); return this[X].map(([k, v]) => e(k) + '=' + e(v)).join('&'); }
}
const blobs = new Map();
class URL {
  constructor(u, b) { const p = n.url(String(u), b === undefined ? null : String(b)); if (!p) throw new TypeError(`Invalid URL: ${u}`); def(this, X, p); def(this, C, null); }
  get href() { return this[X][0]; }
  set href(v) { const p = n.url(String(v), null); if (!p) throw new TypeError('Invalid URL'); this[X] = p; this[C] = null; }
  get origin() { return this[X][10]; }
  get searchParams() { if (!this[C]) { const s = new URLSearchParams(this[X][8]); def(s, H, q => { this[X] = n.urlset(this[X][0], 'search', q) ?? this[X]; }); this[C] = s; } return this[C]; }
  toString() { return this.href; }
  toJSON() { return this.href; }
  static canParse(u, b) { return !!n.url(String(u), b === undefined ? null : String(b)); }
  static parse(u, b) { try { return new URL(u, b); } catch { return null; } }
  static createObjectURL(b) { const u = `blob:${location.origin}/${crypto.randomUUID()}`; blobs.set(u, b); return u; }
  static revokeObjectURL(u) { blobs.delete(u); }
}
parts.forEach((k, i) => get(URL.prototype, k, function () { return this[X][i + 1]; }, function (v) { this[X] = n.urlset(this[X][0], k, String(v)) ?? this[X]; if (k === 'search') this[C] = null; }));

const loc = i => { const u = n.url(n.here(), null); return u ? u[i] : ''; };
const go = (v, r) => {
  const u = n.url(String(v), doc.baseURI);
  if (!u) throw new DOMException(`'${v}' is not a valid URL.`, 'SyntaxError');
  if (/^javascript:/i.test(u[0])) { n.run(decodeURIComponent(u[0].slice(11)), 'link'); return; }
  n.nav(u[0], !!r);
};
class Location { constructor() { throw new TypeError('Illegal constructor'); } }
const location = Object.create(Location.prototype);
get(location, 'href', () => n.here(), v => go(v));
parts.forEach((k, i) => get(location, k, () => loc(i + 1), v => { const u = n.urlset(n.here(), k, String(v)); if (u && u[0] !== n.here()) go(u[0]); }));
get(location, 'origin', () => loc(10));
get(location, 'ancestorOrigins', () => []);
Object.assign(location, { assign: v => go(v), replace: v => go(v, true), reload: () => n.reload(), toString: () => n.here() });

class History { constructor() { throw new TypeError('Illegal constructor'); } }
const history = Object.create(History.prototype);
let hState = null;
const push = (s, u, r) => {
  let t = n.here();
  if (u !== undefined && u !== null) { const p = n.url(String(u), doc.baseURI); if (!p || p[10] !== loc(10)) throw new DOMException('A history entry with that address cannot be made here.', 'SecurityError'); t = p[0]; }
  hState = s === undefined ? null : structuredClone(s);
  let j = null;
  try { j = JSON.stringify(hState) ?? null; } catch { }
  n.push(t, j, r);
};
Object.assign(history, { pushState: (s, _, u) => push(s, u, false), replaceState: (s, _, u) => push(s, u, true), back: () => n.go(-1), forward: () => n.go(1), go: k => k ? n.go(k | 0) : n.reload(), scrollRestoration: 'auto' });
get(history, 'state', () => hState);
get(history, 'length', () => n.hlen());

// ------------------------------------------------------------------ data
const utf8 = s => n.enc(String(s));
const bytesOf = b => b instanceof ArrayBuffer ? new Uint8Array(b) : ArrayBuffer.isView(b) ? new Uint8Array(b.buffer, b.byteOffset, b.byteLength) : new Uint8Array(0);
class TextEncoder {
  get encoding() { return 'utf-8'; }
  encode(s = '') { return utf8(s); }
  encodeInto(s, a) { const b = utf8(s), k = Math.min(b.length, a.length); a.set(b.subarray(0, k)); return { read: s.length, written: k }; }
}
class TextDecoder {
  constructor(l = 'utf-8') { this.encoding = lower(l); this.fatal = false; this.ignoreBOM = false; }
  decode(b) { return b === undefined ? '' : n.dec(bytesOf(b), this.encoding); }
}
class Blob {
  constructor(l = [], o = {}) {
    const bits = [];
    let k = 0;
    for (const p of l) { const b = p instanceof Blob ? p[X] : p instanceof ArrayBuffer || ArrayBuffer.isView(p) ? bytesOf(p) : utf8(p); bits.push(b); k += b.length; }
    const all = new Uint8Array(k);
    let at = 0;
    for (const b of bits) { all.set(b, at); at += b.length; }
    def(this, X, all);
    this.type = lower(o.type ?? '');
  }
  get size() { return this[X].length; }
  text() { return Promise.resolve(n.dec(this[X], 'utf-8')); }
  arrayBuffer() { return Promise.resolve(this[X].slice().buffer); }
  bytes() { return Promise.resolve(this[X].slice()); }
  slice(a, b, type) { return new Blob([this[X].slice(a, b)], { type }); }
  stream() { return streamOf(this[X]); }
}
class File extends Blob { constructor(p, name, o = {}) { super(p, o); this.name = String(name); this.lastModified = o.lastModified ?? Date.now(); this.webkitRelativePath = ''; } }
const A64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const b64 = b => { let s = ''; for (let i = 0; i < b.length; i += 3) { const v = b[i] << 16 | (b[i + 1] ?? 0) << 8 | (b[i + 2] ?? 0); s += A64[v >> 18] + A64[v >> 12 & 63] + (i + 1 < b.length ? A64[v >> 6 & 63] : '=') + (i + 2 < b.length ? A64[v & 63] : '='); } return s; };
const btoa = s => { s = String(s); const b = new Uint8Array(s.length); for (let i = 0; i < s.length; i++) { const c = s.charCodeAt(i); if (c > 255) throw new DOMException('The string contains characters outside of the Latin1 range.', 'InvalidCharacterError'); b[i] = c; } return b64(b); };
const atob = s => { s = String(s).replace(/[\t\n\f\r ]/g, '').replace(/=+$/, ''); let o = '', v = 0, k = 0; for (let j = 0; j < s.length; j++) { const i = A64.indexOf(s[j]); if (i < 0) throw new DOMException('The string to be decoded is not correctly encoded.', 'InvalidCharacterError'); v = (v << 6 | i) & 0xffffff; k += 6; if (k >= 8) { k -= 8; o += String.fromCharCode(v >> k & 255); } } return o; };
class FileReader extends EventTarget {
  constructor() { super(); this.readyState = 0; this.result = null; this.error = null; }
  [C](f) { this.readyState = 1; setTimeout(() => { this.result = f(); this.readyState = 2; send(this, 'load', {}, 'ProgressEvent'); send(this, 'loadend', {}, 'ProgressEvent'); }); }
  readAsText(b) { this[C](() => n.dec(b[X], 'utf-8')); }
  readAsArrayBuffer(b) { this[C](() => b[X].slice().buffer); }
  readAsDataURL(b) { this[C](() => `data:${b.type || 'application/octet-stream'};base64,${b64(b[X])}`); }
  readAsBinaryString(b) { this[C](() => Array.from(b[X], c => String.fromCharCode(c)).join('')); }
  abort() { }
}
handlers(FileReader.prototype, 'load loadend loadstart progress error abort');
class FormData {
  constructor(f, by) {
    def(this, X, []);
    if (!f) return;
    for (const e of f.elements) {
      const t = e.localName;
      if (!e.name || e.disabled || t === 'fieldset' || t === 'output' || t === 'object') continue;
      if (t === 'button' || /^(submit|button|reset|image|file)$/.test(e.type)) { if (e === by) this.append(e.name, e.value); continue; }
      if ((e.type === 'checkbox' || e.type === 'radio') && !e.checked) continue;
      if (t === 'select') for (const o of e.selectedOptions) this.append(e.name, o.value); else this.append(e.name, e.value);
    }
  }
  append(k, v, name) { this[X].push([String(k), v instanceof Blob ? (v instanceof File && name === undefined ? v : new File([v], name ?? 'blob', { type: v.type })) : String(v)]); }
  delete(k) { this[X] = this[X].filter(p => p[0] !== k); }
  get(k) { const p = this[X].find(p => p[0] === k); return p ? p[1] : null; }
  getAll(k) { return this[X].filter(p => p[0] === k).map(p => p[1]); }
  has(k) { return this[X].some(p => p[0] === k); }
  set(k, v, f) { this.append(k, v, f); const x = this[X].pop(), i = this[X].findIndex(p => p[0] === x[0]); if (i < 0) this[X].push(x); else { this[X][i] = x; this[X] = this[X].filter((p, j) => j <= i || p[0] !== x[0]); } }
  forEach(f, t) { for (const [k, v] of this[X]) f.call(t, v, k, this); }
  *entries() { yield* this[X]; }
  *keys() { for (const p of this[X]) yield p[0]; }
  *values() { for (const p of this[X]) yield p[1]; }
  [Symbol.iterator]() { return this.entries(); }
}
class Headers {
  constructor(h) { def(this, X, new Map()); if (h) for (const [k, v] of h[Symbol.iterator] ? h : Object.entries(h)) this.append(k, v); }
  append(k, v) { k = lower(k); const o = this[X].get(k); this[X].set(k, o === undefined ? String(v).trim() : `${o}, ${v}`); }
  set(k, v) { this[X].set(lower(k), String(v).trim()); }
  get(k) { return this[X].get(lower(k)) ?? null; }
  has(k) { return this[X].has(lower(k)); }
  delete(k) { this[X].delete(lower(k)); }
  getSetCookie() { return []; }
  forEach(f, t) { for (const [k, v] of this[X]) f.call(t, v, k, this); }
  entries() { return this[X].entries(); }
  keys() { return this[X].keys(); }
  values() { return this[X].values(); }
  [Symbol.iterator]() { return this[X].entries(); }
}

// ------------------------------------------------------------------ network
class AbortSignal extends EventTarget {
  constructor() { super(); this.aborted = false; this.reason = undefined; }
  throwIfAborted() { if (this.aborted) throw this.reason; }
  static abort(r) { const s = new AbortSignal(); s.aborted = true; s.reason = r ?? new DOMException('signal is aborted without reason', 'AbortError'); return s; }
  static timeout(ms) { const s = new AbortSignal(); setTimeout(() => stop(s, new DOMException('signal timed out', 'TimeoutError')), ms); return s; }
  static any(l) { const s = new AbortSignal(); for (const x of l) if (x.aborted) return AbortSignal.abort(x.reason); else x.addEventListener('abort', () => stop(s, x.reason)); return s; }
}
handlers(AbortSignal.prototype, 'abort');
const stop = (s, r) => { if (s.aborted) return; s.aborted = true; s.reason = r ?? new DOMException('signal is aborted without reason', 'AbortError'); send(s, 'abort'); };
class AbortController { constructor() { this.signal = new AbortSignal(); } abort(r) { stop(this.signal, r); } }

class ReadableStream {
  constructor(src = {}) {
    const q = [], wait = [];
    let closed = false, err;
    const c = {
      desiredSize: 1,
      enqueue: v => { wait.length ? wait.shift()[0]({ value: v, done: false }) : q.push(v); },
      close: () => { closed = true; while (wait.length) wait.shift()[0]({ value: undefined, done: true }); },
      error: e => { err = e; closed = true; while (wait.length) wait.shift()[1](e); },
    };
    this.locked = false;
    def(this, X, {
      async read() {
        if (!q.length && !closed && src.pull) await src.pull(c);
        if (q.length) return { value: q.shift(), done: false };
        if (err) throw err;
        if (closed) return { value: undefined, done: true };
        return new Promise((r, j) => wait.push([r, j]));
      },
      cancel(r) { closed = true; q.length = 0; if (src.cancel) src.cancel(r); },
    });
    if (src.start) src.start(c);
  }
  getReader() { this.locked = true; const s = this[X]; return { read: () => s.read(), cancel: async r => s.cancel(r), releaseLock: () => { this.locked = false; }, closed: new Promise(noop) }; }
  cancel(r) { this[X].cancel(r); return Promise.resolve(); }
  tee() { const got = [], a = this[X]; let done = false; const mk = () => { let i = 0; return new ReadableStream({ async pull(c) { if (i < got.length) return c.enqueue(got[i++]); if (done) return c.close(); const r = await a.read(); if (r.done) { done = true; c.close(); } else { got.push(r.value); i++; c.enqueue(r.value); } } }); }; return [mk(), mk()]; }
  async pipeTo(w) { const r = w.getWriter(); for (;;) { const x = await this[X].read(); if (x.done) break; await r.write(x.value); } await r.close(); }
  pipeThrough(t) { this.pipeTo(t.writable); return t.readable; }
  async *[Symbol.asyncIterator]() { for (;;) { const x = await this[X].read(); if (x.done) return; yield x.value; } }
}
class WritableStream { constructor(s = {}) { def(this, X, s); } getWriter() { const s = this[X]; return { write: async v => s.write && s.write(v), close: async () => s.close && s.close(), abort: async () => { }, releaseLock: noop, ready: Promise.resolve(), closed: Promise.resolve() }; } }
class TransformStream {
  constructor(t = {}) {
    let c;
    this.readable = new ReadableStream({ start: x => { c = x; } });
    const k = { enqueue: v => c.enqueue(v), terminate: () => c.close(), error: e => c.error(e) };
    if (t.start) t.start(k);
    this.writable = new WritableStream({ write: v => t.transform ? t.transform(v, k) : k.enqueue(v), close: async () => { if (t.flush) await t.flush(k); c.close(); } });
  }
}
class TextDecoderStream extends TransformStream { constructor(l) { const d = new TextDecoder(l); super({ transform: (v, c) => c.enqueue(d.decode(v)) }); } }
class TextEncoderStream extends TransformStream { constructor() { super({ transform: (v, c) => c.enqueue(utf8(v)) }); } }
const streamOf = b => { let sent = false; return new ReadableStream({ pull(c) { if (sent) return c.close(); sent = true; c.enqueue(b); c.close(); } }); };

// [bytes or text, content type]
const pack = b => {
  if (b === null || b === undefined) return [null, null];
  if (typeof b === 'string') return [b, 'text/plain;charset=UTF-8'];
  if (b instanceof URLSearchParams) return [b.toString(), 'application/x-www-form-urlencoded;charset=UTF-8'];
  if (b instanceof FormData) {
    const m = '----mehbrowse' + Math.random().toString(16).slice(2), q = s => String(s).replace(/"/g, '%22').replace(/\r?\n/g, '%0D%0A'), l = [];
    for (const [k, v] of b) if (v instanceof Blob) l.push(`--${m}\r\nContent-Disposition: form-data; name="${q(k)}"; filename="${q(v.name)}"\r\nContent-Type: ${v.type || 'application/octet-stream'}\r\n\r\n`, v, '\r\n'); else l.push(`--${m}\r\nContent-Disposition: form-data; name="${q(k)}"\r\n\r\n${v}\r\n`);
    l.push(`--${m}--\r\n`);
    return [new Blob(l)[X], `multipart/form-data; boundary=${m}`];
  }
  if (b instanceof Blob) return [b[X], b.type || null];
  if (b instanceof ArrayBuffer || ArrayBuffer.isView(b)) return [bytesOf(b), null];
  if (b.nodeType === 9) return [b.documentElement.outerHTML, 'text/html;charset=UTF-8'];
  return [String(b), 'text/plain;charset=UTF-8'];
};
const nothing = new Uint8Array(0);
class Payload {
  get body() { return this[X].null ? null : cached(this, 'stream', () => { if (this[X].stream) return this[X].stream; return streamOf(this[X].raw()); }); }
  get bodyUsed() { return this[X].used; }
  async [H]() {
    const x = this[X];
    if (x.used) throw new TypeError('body stream already read');
    x.used = true;
    if (!x.stream) return x.raw();
    const l = [];
    for await (const c of x.stream) l.push(c);
    return new Blob(l)[X];
  }
  async text() { return n.dec(await this[H](), 'utf-8'); }
  async json() { return JSON.parse(await this.text()); }
  async arrayBuffer() { return (await this[H]()).slice().buffer; }
  async bytes() { return (await this[H]()).slice(); }
  async blob() { return new Blob([await this[H]()], { type: this.headers.get('content-type') ?? '' }); }
  async formData() { const f = new FormData(); for (const [k, v] of new URLSearchParams(await this.text())) f.append(k, v); return f; }
}
const rawOf = raw => () => typeof raw === 'string' ? utf8(raw) : raw ?? nothing;
class Response extends Payload {
  constructor(b = null, o = {}) {
    super();
    const stream = b instanceof ReadableStream ? b : null, [raw, type] = stream ? [null, null] : pack(b);
    def(this, X, { raw: rawOf(raw), used: false, null: b === null, stream }); def(this, C, null);
    this.status = o.status ?? 200; this.statusText = o.statusText ?? ''; this.headers = new Headers(o.headers);
    if (type && !this.headers.has('content-type')) this.headers.set('content-type', type);
    this.url = o.url ?? ''; this.redirected = !!o.redirected; this.type = o.type ?? 'default';
  }
  get ok() { return this.status >= 200 && this.status < 300; }
  clone() { return new Response(this[X].null ? null : this[X].raw(), this); }
  static json(v, o = {}) { return new Response(JSON.stringify(v), { ...o, headers: { 'content-type': 'application/json', ...o.headers } }); }
  static error() { return new Response(null, { status: 0, type: 'error' }); }
  static redirect(u, s = 302) { return new Response(null, { status: s, headers: { location: u } }); }
}
class Request extends Payload {
  constructor(u, o = {}) {
    super();
    const r = u instanceof Request ? u : null, p = n.url(r ? r.url : String(u), doc.baseURI);
    if (!p) throw new TypeError(`Failed to parse URL from ${u}`);
    this.url = p[0]; this.method = String(o.method ?? (r ? r.method : 'GET')).toUpperCase(); this.headers = new Headers(o.headers ?? (r ? r.headers : undefined));
    this.credentials = o.credentials ?? (r ? r.credentials : 'same-origin'); this.mode = o.mode ?? (r ? r.mode : 'cors'); this.cache = o.cache ?? 'default'; this.redirect = o.redirect ?? 'follow';
    this.referrer = 'about:client'; this.signal = o.signal ?? (r ? r.signal : new AbortSignal()); this.integrity = ''; this.keepalive = false; this.destination = '';
    const b = o.body ?? null, [raw, type] = b === null && r ? [r[X].src, null] : pack(b);
    if (raw && /^(GET|HEAD)$/.test(this.method)) throw new TypeError('Request with GET/HEAD method cannot have body.');
    if (type && !this.headers.has('content-type')) this.headers.set('content-type', type);
    def(this, X, { src: raw, raw: rawOf(raw), used: false, null: raw === null }); def(this, C, null);
  }
  clone() { return new Request(this); }
}
const asked = new Map();
let askId = 0;
const flat = h => { const l = []; for (const [k, v] of h) l.push(k, v); return l; };
const ask = (method, url, headers, body, creds, done) => { const id = ++askId; asked.set(id, done); n.net(id, method, url, flat(headers), typeof body === 'string' ? utf8(body) : body ?? nothing, creds); return id; };
const answer = (id, status, url, heads, body, err) => { const f = asked.get(id); asked.delete(id); if (f) f(status, url, heads, body, err); };
const pairs = l => { const r = []; for (let i = 0; i < l.length; i += 2) r.push([l[i], l[i + 1]]); return r; };
const fetch = (u, o) => new Promise((ok, no) => {
  const r = new Request(u, o), s = r.signal;
  if (s && s.aborted) return no(s.reason);
  if (r.url.startsWith('blob:')) { const b = blobs.get(r.url); return b ? ok(new Response(b)) : no(new TypeError('Failed to fetch')); }
  const id = ask(r.method, r.url, r.headers, r[X].src, r.credentials, (status, url, heads, body, err) => {
    if (err) return no(new TypeError(`Failed to fetch (${err})`));
    ok(new Response(status === 204 || status === 304 ? null : body, { status, url, headers: pairs(heads), redirected: url !== r.url, type: 'basic', statusText: status === 200 ? 'OK' : '' }));
  });
  if (s) s.addEventListener('abort', () => { if (asked.delete(id)) { n.abort(id); no(s.reason); } });
});
class XMLHttpRequestEventTarget extends EventTarget { }
handlers(XMLHttpRequestEventTarget.prototype, 'load loadend loadstart progress error abort timeout');
class XMLHttpRequestUpload extends XMLHttpRequestEventTarget { }
class XMLHttpRequest extends XMLHttpRequestEventTarget {
  constructor() { super(); def(this, X, { h: new Headers(), id: 0 }); this.readyState = 0; this.status = 0; this.statusText = ''; this.responseURL = ''; this.responseType = ''; this.timeout = 0; this.withCredentials = false; this.upload = new XMLHttpRequestUpload(); }
  open(m, u, async = true) {
    const p = n.url(String(u), doc.baseURI);
    if (!p) throw new DOMException('Invalid URL', 'SyntaxError');
    this[H](true);
    Object.assign(this[X], { m: String(m).toUpperCase(), u: p[0], async: async !== false, h: new Headers(), heads: null, raw: null, res: undefined, text: undefined });
    this.status = 0;
    this[C](1);
  }
  [C](s) { this.readyState = s; send(this, 'readystatechange'); }
  [H](quiet) { const x = this[X]; if (!x.id) return; asked.delete(x.id); n.abort(x.id); x.id = 0; if (!quiet) { this[C](4); send(this, 'abort', {}, 'ProgressEvent'); send(this, 'loadend', {}, 'ProgressEvent'); this.readyState = 0; } }
  setRequestHeader(k, v) { this[X].h.append(k, v); }
  overrideMimeType() { }
  getResponseHeader(k) { return this[X].heads ? this[X].heads.get(k) : null; }
  getAllResponseHeaders() { return this[X].heads ? [...this[X].heads].map(([k, v]) => `${k}: ${v}\r\n`).join('') : ''; }
  send(b) {
    const x = this[X], [body, type] = pack(/^(GET|HEAD)$/.test(x.m) ? null : b);
    if (this.readyState !== 1) throw new DOMException('The object is in an invalid state.', 'InvalidStateError');
    if (type && !x.h.has('content-type')) x.h.set('content-type', type);
    const done = (status, url, heads, raw, err) => {
      x.id = 0;
      if (x.t) clearTimeout(x.t);
      if (err) { this[C](4); send(this, 'error', {}, 'ProgressEvent'); send(this, 'loadend', {}, 'ProgressEvent'); return; }
      this.status = status; this.statusText = status === 200 ? 'OK' : String(status); this.responseURL = url; x.heads = new Headers(pairs(heads)); x.raw = raw;
      if (x.async) { this[C](2); this[C](3); }
      this[C](4);
      const p = { lengthComputable: true, loaded: raw.length, total: raw.length };
      send(this, 'progress', p, 'ProgressEvent'); send(this, 'load', p, 'ProgressEvent'); send(this, 'loadend', p, 'ProgressEvent');
    };
    if (!x.async) {
      const r = n.sync(x.m, x.u, flat(x.h), typeof body === 'string' ? utf8(body) : body ?? nothing);
      if (r[4]) { done(0, '', [], null, r[4]); throw new DOMException(r[4], 'NetworkError'); }
      return done(...r);
    }
    send(this, 'loadstart', {}, 'ProgressEvent');
    x.id = ask(x.m, x.u, x.h, body, this.withCredentials ? 'include' : 'same-origin', done);
    if (this.timeout) x.t = setTimeout(() => { if (x.id && asked.delete(x.id)) { n.abort(x.id); x.id = 0; this[C](4); send(this, 'timeout', {}, 'ProgressEvent'); send(this, 'loadend', {}, 'ProgressEvent'); } }, this.timeout);
  }
  abort() { this[H](false); }
  get responseText() { const x = this[X]; if (this.responseType && this.responseType !== 'text') throw new DOMException('responseText is only available if responseType is text', 'InvalidStateError'); return x.raw ? x.text ??= n.dec(x.raw, (/charset=([\w-]+)/i.exec(x.heads.get('content-type') ?? '') || [])[1] ?? 'utf-8') : ''; }
  get responseXML() { return this[X].raw && /xml|html/.test(this.getResponseHeader('content-type') ?? '') ? new DOMParser().parseFromString(n.dec(this[X].raw, 'utf-8'), 'text/xml') : null; }
  get response() {
    const x = this[X], t = this.responseType;
    if (!t || t === 'text') return this.responseText;
    if (!x.raw) return null;
    if (x.res !== undefined) return x.res;
    try { x.res = t === 'json' ? JSON.parse(n.dec(x.raw, 'utf-8')) : t === 'arraybuffer' ? x.raw.slice().buffer : t === 'blob' ? new Blob([x.raw], { type: x.heads.get('content-type') ?? '' }) : new DOMParser().parseFromString(n.dec(x.raw, 'utf-8'), 'text/html'); } catch { x.res = null; }
    return x.res;
  }
}
handlers(XMLHttpRequest.prototype, 'readystatechange');
const RS = { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 };
for (const k in RS) { def(XMLHttpRequest, k, RS[k]); def(XMLHttpRequest.prototype, k, RS[k]); }
class WebSocket extends EventTarget {
  constructor(u) { super(); this.url = String(u); this.readyState = 0; this.bufferedAmount = 0; this.protocol = ''; this.extensions = ''; this.binaryType = 'blob'; setTimeout(() => { this.readyState = 3; send(this, 'error'); send(this, 'close', {}, 'CloseEvent'); }, 50); }
  send() { if (this.readyState !== 1) throw new DOMException('Still in CONNECTING state.', 'InvalidStateError'); }
  close() { this.readyState = 3; }
}
handlers(WebSocket.prototype, 'open message error close');
['CONNECTING', 'OPEN', 'CLOSING', 'CLOSED'].forEach((k, i) => { def(WebSocket, k, i); def(WebSocket.prototype, k, i); });
class EventSource extends EventTarget { constructor(u) { super(); this.url = String(u); this.readyState = 0; setTimeout(() => { this.readyState = 2; send(this, 'error'); }, 50); } close() { this.readyState = 2; } }
handlers(EventSource.prototype, 'open message error');

// ---- storage
class Storage { constructor() { throw new TypeError('Illegal constructor'); } }
const flushes = [];
const storage = kind => {
  let m = null, due = false;
  const map = () => { if (!m) { try { m = new Map(Object.entries(JSON.parse(n.sget(kind) || '{}'))); } catch { m = new Map(); } } return m; };
  const save = () => { if (due) { due = false; n.sput(kind, JSON.stringify(Object.fromEntries(map()))); } };
  const changed = () => { if (!due) { due = true; setTimeout(save, 700); } };
  flushes.push(save);
  const f = {
    getItem: k => map().get(String(k)) ?? null,
    setItem(k, v) { k = String(k); v = String(v); let s = v.length; for (const [a, b] of map()) if (a !== k) s += a.length + b.length; if (s > 3e6) throw new DOMException('The quota has been exceeded.', 'QuotaExceededError'); map().set(k, v); changed(); },
    removeItem(k) { if (map().delete(String(k))) changed(); }, clear() { map().clear(); changed(); }, key: i => [...map().keys()][i] ?? null,
  };
  return new Proxy(Object.create(Storage.prototype), {
    get: (t, k) => k === 'length' ? map().size : typeof k === 'symbol' ? t[k] : f[k] ?? map().get(k) ?? t[k],
    set(t, k, v) { f.setItem(k, v); return true; }, has: (t, k) => map().has(k) || k in f, deleteProperty(t, k) { f.removeItem(k); return true; },
    ownKeys: () => [...map().keys()], getOwnPropertyDescriptor: (t, k) => map().has(k) ? { value: map().get(k), enumerable: true, configurable: true, writable: true } : undefined,
  });
};
