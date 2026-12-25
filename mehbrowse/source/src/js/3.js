// ------------------------------------------------------------------ document
class Document extends Node {
  constructor() { return new DOMParser().parseFromString('', 'text/html'); }
}
mix(Document, parentMethods, parentGet);
let state = 'loading', aside = false;
class HTMLDocument extends Document {
  get nodeName() { return '#document'; }
  get ownerDocument() { return null; }
  get documentElement() { return this.firstElementChild; }
  get doctype() { return cached(this, 'doctype', () => ({ name: 'html', publicId: '', systemId: '', nodeType: 10, nodeName: 'html' })); }
  get head() { return wrap(n.qs(this[I], 'head')); }
  get body() { return wrap(n.qs(this[I], 'body')); }
  set body(b) { const o = this.body; if (o) this.documentElement.replaceChild(b, o); else this.documentElement.appendChild(b); }
  get title() { const t = n.qs(this[I], 'head title'); return t < 0 ? '' : n.tc(t).replace(/\s+/g, ' ').trim(); }
  set title(v) { let t = this.querySelector('head title'); if (!t && this.head) t = insert(this.head, this.createElement('title'), null); if (t) t.textContent = v; }
  get readyState() { return state; }
  get URL() { return n.here(); }
  get documentURI() { return n.here(); }
  get baseURI() { return n.base(); }
  get location() { return location; }
  set location(v) { location.href = v; }
  get domain() { return location.hostname; }
  set domain(v) { }
  get referrer() { return n.ref(); }
  get cookie() { return n.ck(); }
  set cookie(v) { n.sck(String(v)); }
  get defaultView() { return G; }
  get activeElement() { const a = n.active(); return a >= 0 ? wrap(a) : this.body; }
  get currentScript() { return current; }
  get hidden() { return aside; }
  get visibilityState() { return aside ? 'hidden' : 'visible'; }
  get compatMode() { return 'CSS1Compat'; }
  get characterSet() { return 'UTF-8'; }
  get charset() { return 'UTF-8'; }
  get inputEncoding() { return 'UTF-8'; }
  get contentType() { return 'text/html'; }
  get lastModified() { return new Date().toLocaleString(); }
  get designMode() { return 'off'; }
  get dir() { return this.documentElement.dir; }
  get forms() { return this.getElementsByTagName('form'); }
  get images() { return this.getElementsByTagName('img'); }
  get scripts() { return this.getElementsByTagName('script'); }
  get embeds() { return this.getElementsByTagName('embed'); }
  get plugins() { return this.embeds; }
  get all() { return this.getElementsByTagName('*'); }
  get links() { return live(HTMLCollection, () => n.qa(this[I], 'a[href],area[href]')); }
  get anchors() { return live(HTMLCollection, () => n.qa(this[I], 'a[name]')); }
  get scrollingElement() { return this.documentElement; }
  get styleSheets() { return new List([...this.querySelectorAll('style,link[rel=stylesheet]')].map(sheetOf)); }
  get adoptedStyleSheets() { return adopted; }
  set adoptedStyleSheets(l) { for (const s of l) if (!s.adopted) { s.adopted = this.createElement('style'); s.adopted.textContent = s.css; insert(this.head, s.adopted, null); } for (const s of adopted) if (!l.includes(s) && s.adopted) { s.adopted.remove(); s.adopted = null; } adopted = [...l]; }
  get implementation() { return { createHTMLDocument: t => new DOMParser().parseFromString(`<title>${t ?? ''}</title>`, 'text/html'), createDocument: () => new DOMParser().parseFromString('', 'text/html'), createDocumentType: () => ({}), hasFeature: () => true }; }
  get fonts() { return fonts; }
  get fullscreenElement() { return null; }
  get fullscreenEnabled() { return false; }
  get pictureInPictureEnabled() { return false; }
  get pointerLockElement() { return null; }
  get timeline() { return { currentTime: n.now() }; }
  createElement(t, o) {
    t = lower(t);
    if (!/^[a-z][^\s\/>\0]*$/.test(t)) throw new DOMException(`'${t}' is not a valid name.`, 'InvalidCharacterError');
    const w = wrap(n.mk(t, 0));
    if (ces.size && ces.has(t)) upgrade(w);
    return w;
  }
  createElementNS(ns, t) { const i = Math.max(0, NS.indexOf(ns)); return i === 0 ? this.createElement(t) : wrap(n.mk(String(t).replace(/^.*:/, ''), i)); }
  createTextNode(s) { return wrap(n.mkt(String(s))); }
  createComment(s) { return wrap(n.mkc(String(s))); }
  createCDATASection(s) { return this.createTextNode(s); }
  createProcessingInstruction(t, s) { return this.createComment(`?${t} ${s}`); }
  createDocumentFragment() { return wrap(n.mk('#document-fragment', 0)); }
  createAttribute(k) { return new Attr(null, lower(k)); }
  createEvent(k) { const m = lower(k).replace(/s$/, ''), K = m === 'htmlevent' ? 'Event' : Object.keys(kinds).find(x => lower(x) === m); if (!K) throw new DOMException('unknown event', 'NotSupportedError'); return new kinds[K](''); }
  createRange() { return new Range(); }
  createTreeWalker(root, show = 0xffffffff, f = null) { return new TreeWalker(root, show, f); }
  createNodeIterator(root, show = 0xffffffff, f = null) { const w = new TreeWalker(root, show, f); let first = true; return { root, nextNode() { if (first) { first = false; if (w.ok(root) === 1) return root; } return w.nextNode(); }, previousNode: () => w.previousNode(), detach: noop }; }
  evaluate(x, ctx = this) { const m = /^\.?\/\/([\w*-]+)(?:\[@([\w-]+)=['"]([^'"]*)['"]\])?$/.exec(x), l = m ? [...(ctx || this).querySelectorAll(m[1] + (m[2] ? `[${m[2]}="${m[3]}"]` : ''))] : []; let i = 0; return { singleNodeValue: l[0] ?? null, snapshotLength: l.length, snapshotItem: k => l[k] ?? null, iterateNext: () => l[i++] ?? null }; }
  importNode(x, deep) { return x.cloneNode(deep); }
  adoptNode(x) { if (x.parentNode) x.remove(); return x; }
  getElementById(k) { return wrap(n.byid(String(k))); }
  getElementsByName(k) { return live(NodeList, () => n.qa(this[I], `[name="${String(k).replace(/["\\]/g, '\\$&')}"]`) ?? []); }
  elementFromPoint(x, y) { return wrap(n.hit(+x, +y)); }
  elementsFromPoint(x, y) { const l = []; for (let e = this.elementFromPoint(x, y); e; e = e.parentElement) l.push(e); return l; }
  hasFocus() { return true; }
  getSelection() { return selection; }
  getAnimations() { return []; }
  execCommand(c) { if (lower(c) !== 'copy') return false; const t = selection.toString() || (n.active() >= 0 ? n.val(n.active()) : ''); n.copy(t); return !!t; }
  queryCommandSupported(c) { return lower(c) === 'copy'; }
  queryCommandEnabled() { return false; }
  queryCommandState() { return false; }
  exitFullscreen() { return Promise.resolve(); }
  open() { if (state === 'complete') fill(this.body, ''); return this; }
  close() { }
  write(...s) {
    const b = this.body;
    if (!b) return;
    const f = fragment(s.join(''), b);
    if (state === 'complete') { fill(b, ''); insert(b, f, null); return; }
    const at = current && n.con(current[I]) && !current.closest('head') ? current : null;
    if (!at) { insert(b, f, b.firstChild); return; }
    const last = f.lastChild, was = at[C] && at[C].wrote;
    insert(at.parentNode, f, was && was.parentNode === at.parentNode ? was.nextSibling : at.nextSibling);
    if (last) { cached(at, 'wrote', () => last); at[C].wrote = last; }
  }
  writeln(...s) { this.write(...s, '\n'); }
}
handlers(Document.prototype, EV + ' readystatechange DOMContentLoaded visibilitychange fullscreenchange fullscreenerror');
def(HTMLDocument.prototype, Symbol.toStringTag, 'HTMLDocument');

class TreeWalker {
  constructor(root, show, f) { this.root = this.currentNode = root; this.whatToShow = show; this.filter = f; }
  ok(x) { if (!(this.whatToShow >>> (x.nodeType - 1) & 1)) return 3; const f = this.filter; return f ? (typeof f === 'function' ? f(x) : f.acceptNode(x)) : 1; }
  nextNode() {
    let x = this.currentNode, r = 1;
    for (;;) {
      let y = r !== 2 && x.firstChild;
      if (!y) { while (x && x !== this.root && !x.nextSibling) x = x.parentNode; if (!x || x === this.root) return null; y = x.nextSibling; }
      x = y; r = this.ok(x);
      if (r === 1) return this.currentNode = x;
    }
  }
  previousNode() { let x = this.currentNode; while (x !== this.root) { let p = x.previousSibling; if (p) { while (p.lastChild) p = p.lastChild; x = p; } else x = x.parentNode; if (!x) return null; if (this.ok(x) === 1) return this.currentNode = x; } return null; }
  parentNode() { let x = this.currentNode; while (x && x !== this.root) { x = x.parentNode; if (x && this.ok(x) === 1) return this.currentNode = x; } return null; }
  step(a, b) { let x = this.currentNode[a]; while (x) { if (this.ok(x) === 1) return this.currentNode = x; x = x[b]; } return null; }
  firstChild() { return this.step('firstChild', 'nextSibling'); }
  lastChild() { return this.step('lastChild', 'previousSibling'); }
  nextSibling() { return this.step('nextSibling', 'nextSibling'); }
  previousSibling() { return this.step('previousSibling', 'previousSibling'); }
}
const NodeFilter = { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128, SHOW_DOCUMENT: 256 };
const indexIn = x => n.kids(n.par(x[I])).indexOf(x[I]);
class Range {
  constructor() { this.startContainer = this.endContainer = doc; this.startOffset = this.endOffset = 0; }
  get collapsed() { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; }
  get commonAncestorContainer() { let a = this.startContainer; while (a && !a.contains(this.endContainer)) a = a.parentNode; return a; }
  setStart(x, o) { this.startContainer = x; this.startOffset = o; }
  setEnd(x, o) { this.endContainer = x; this.endOffset = o; }
  setStartBefore(x) { this.setStart(x.parentNode, indexIn(x)); }
  setStartAfter(x) { this.setStart(x.parentNode, indexIn(x) + 1); }
  setEndBefore(x) { this.setEnd(x.parentNode, indexIn(x)); }
  setEndAfter(x) { this.setEnd(x.parentNode, indexIn(x) + 1); }
  selectNode(x) { this.setStartBefore(x); this.setEndAfter(x); }
  selectNodeContents(x) { this.setStart(x, 0); this.setEnd(x, x.nodeType === 3 ? x.length : x.childNodes.length); }
  collapse(s) { if (s) this.setEnd(this.startContainer, this.startOffset); else this.setStart(this.endContainer, this.endOffset); }
  cloneRange() { return Object.assign(new Range(), this); }
  detach() { }
  createContextualFragment(h) { const c = this.startContainer; return fragment(h, c && c.nodeType === 1 ? c : doc.body); }
  inside() { const c = this.startContainer; return c === this.endContainer && c.nodeType !== 3 ? [...c.childNodes].slice(this.startOffset, this.endOffset) : []; }
  deleteContents() { const c = this.startContainer; if (c === this.endContainer && c.nodeType === 3) c.deleteData(this.startOffset, this.endOffset - this.startOffset); else for (const x of this.inside()) x.remove(); this.setEnd(c, this.startOffset); }
  cloneContents() { const f = doc.createDocumentFragment(), c = this.startContainer; if (c === this.endContainer && c.nodeType === 3) f.append(c.data.slice(this.startOffset, this.endOffset)); else for (const x of this.inside()) f.appendChild(x.cloneNode(true)); return f; }
  extractContents() { const f = this.cloneContents(); this.deleteContents(); return f; }
  insertNode(x) { const c = this.startContainer; if (c.nodeType === 3) insert(c.parentNode, x, this.startOffset ? c.splitText(this.startOffset) : c); else insert(c, x, c.childNodes[this.startOffset] ?? null); }
  surroundContents(x) { x.appendChild(this.extractContents()); this.insertNode(x); }
  getBoundingClientRect() { const c = this.startContainer, e = c.nodeType === 1 ? c : c.parentElement; return e ? e.getBoundingClientRect() : new DOMRect(); }
  getClientRects() { return new List([this.getBoundingClientRect()]); }
  toString() { return this.startContainer === this.endContainer && this.startContainer.nodeType === 3 ? this.startContainer.data.slice(this.startOffset, this.endOffset) : this.cloneContents().textContent; }
}
const selection = {
  range: null,
  get type() { return this.toString() ? 'Range' : 'None'; },
  get rangeCount() { return this.range ? 1 : 0; },
  get isCollapsed() { return !this.toString(); },
  get anchorNode() { return this.range ? this.range.startContainer : null; },
  get focusNode() { return this.range ? this.range.endContainer : null; },
  get anchorOffset() { return this.range ? this.range.startOffset : 0; },
  get focusOffset() { return this.range ? this.range.endOffset : 0; },
  getRangeAt() { return this.range; }, addRange(r) { this.range = r; }, removeAllRanges() { this.range = null; n.unsel(); }, empty() { this.removeAllRanges(); }, removeRange() { this.range = null; },
  collapse(x, o = 0) { this.range = new Range(); if (x) { this.range.setStart(x, o); this.range.setEnd(x, o); } },
  selectAllChildren(x) { this.range = new Range(); this.range.selectNodeContents(x); },
  setBaseAndExtent(a, b, c, d) { this.range = new Range(); this.range.setStart(a, b); this.range.setEnd(c, d); },
  extend: noop, modify: noop, containsNode: () => false, deleteFromDocument: noop, collapseToEnd: noop, collapseToStart: noop,
  toString() { return n.sel(); },
};
const fonts = Object.assign(new EventTarget(), { status: 'loaded', size: 0, load: () => Promise.resolve([]), check: () => true, add() { return this; }, delete: () => false, clear: noop, forEach: noop, [Symbol.iterator]: () => [].values() });
fonts.ready = Promise.resolve(fonts);

class DOMParser {
  parseFromString(s, type) {
    s = String(s);
    const xml = /xml/.test(type) && !/xhtml/.test(type);
    const html = wrap(n.mk('html', 0)), head = wrap(n.mk('head', 0)), body = wrap(n.mk('body', 0));
    html.append(head, body);
    if (xml) s = s.replace(/<\?xml[^>]*\?>/, '').replace(/<!\[CDATA\[([^]*?)\]\]>/g, (_, t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;')).replace(/<([\w:-]+)([^<>]*)\/>/g, '<$1$2></$1>');
    n.sh(body[I], s);
    ver++;
    if (!xml) for (const e of [...body.children]) if (/^(title|meta|link|base|style)$/.test(e.localName)) head.appendChild(e); else break;
    const d = Object.create(HTMLDocument.prototype, { [I]: { value: html[I] }, [C]: { value: null, writable: true } });
    const own = { documentElement: xml ? body.firstElementChild || body : html, head, body, nodeType: 9, defaultView: null, parentNode: null, getElementById: k => html.querySelector('#' + cssEsc(k)), appendChild: x => body.appendChild(x) };
    for (const k in own) def(d, k, own[k]);
    get(d, 'title', () => { const t = head.querySelector('title'); return t ? t.textContent : ''; }, noop);
    return d;
  }
}
class XMLSerializer { serializeToString(x) { return x.nodeType === 9 ? x.documentElement.outerHTML : x.outerHTML ?? x.textContent; } }

// ------------------------------------------------------------------ observers
class MutationObserver {
  constructor(cb) { def(this, X, { cb, on: new Map(), queue: [] }); }
  observe(t, o = {}) { o = { ...o }; if (o.attributes === undefined && (o.attributeFilter || o.attributeOldValue)) o.attributes = true; if (o.characterData === undefined && o.characterDataOldValue) o.characterData = true; this[X].on.set(t, o); if (!observers.includes(this)) observers.push(this); }
  disconnect() { this[X].on.clear(); this[X].queue = []; const i = observers.indexOf(this); if (i >= 0) observers.splice(i, 1); }
  takeRecords() { const q = this[X].queue; this[X].queue = []; return q; }
}
const sights = new Set(), sizes = new Set();
class IntersectionObserver {
  constructor(cb, o = {}) {
    const m = String(o.rootMargin ?? '0px').trim().split(/\s+/).map(v => v.endsWith('%') ? parseFloat(v) / 100 * n.view()[1] : parseFloat(v) || 0);
    def(this, X, { cb, on: new Map(), root: o.root && o.root.nodeType === 1 ? o.root : null, m: [m[0], m[1] ?? m[0], m[2] ?? m[0], m[3] ?? m[1] ?? m[0]] });
    this.thresholds = [].concat(o.threshold ?? 0); this.root = o.root ?? null; this.rootMargin = o.rootMargin ?? '0px';
  }
  observe(t) { if (!this[X].on.has(t)) this[X].on.set(t, null); sights.add(this); n.look(); }
  unobserve(t) { this[X].on.delete(t); }
  disconnect() { this[X].on.clear(); sights.delete(this); }
  takeRecords() { return []; }
}
class ResizeObserver {
  constructor(cb) { def(this, X, { cb, on: new Map() }); }
  observe(t) { if (!this[X].on.has(t)) this[X].on.set(t, null); sizes.add(this); n.look(); }
  unobserve(t) { this[X].on.delete(t); }
  disconnect() { this[X].on.clear(); sizes.delete(this); }
}
const look = () => {   // after layout or scrolling
  for (const o of [...sights]) {
    const x = o[X], out = [], size = n.view();
    const v = x.root ? x.root.getBoundingClientRect() : new DOMRect(0, 0, size[0], size[1]);
    for (const [t, was] of x.on) {
      const r = t.getBoundingClientRect();
      const l = Math.max(r.left, v.left - x.m[3]), rr = Math.min(r.right, v.right + x.m[1]), tt = Math.max(r.top, v.top - x.m[0]), b = Math.min(r.bottom, v.bottom + x.m[2]);
      const hit = rr >= l && b >= tt && n.con(t[I]) && (r.width > 0 || r.height > 0 || n.cs(t[I], 'display') !== 'none');
      const area = r.width * r.height, ratio = hit ? area ? (rr - l) * (b - tt) / area : 1 : 0;
      const step = hit ? 1 + o.thresholds.filter(k => k > 0 && ratio >= k).length : 0;
      if (step === was) continue;
      x.on.set(t, step);
      out.push({ target: t, isIntersecting: hit && (o.thresholds.includes(0) || step > 1), intersectionRatio: ratio, boundingClientRect: r, intersectionRect: hit ? new DOMRect(l, tt, rr - l, b - tt) : new DOMRect(), rootBounds: v, time: n.now(), isVisible: hit });
    }
    if (out.length) try { x.cb.call(o, out, o); } catch (e) { report(e); }
  }
  for (const o of [...sizes]) {
    const out = [];
    for (const [t, was] of o[X].on) {
      const b = n.box(t[I]), k = b[2] + 'x' + b[3];
      if (k === was) continue;
      o[X].on.set(t, k);
      const s = [{ inlineSize: b[4], blockSize: b[5] }];
      out.push({ target: t, contentRect: new DOMRect(0, 0, b[4], b[5]), borderBoxSize: [{ inlineSize: b[2], blockSize: b[3] }], contentBoxSize: s, devicePixelContentBoxSize: s });
    }
    if (out.length) try { o[X].cb.call(o, out, o); } catch (e) { report(e); }
  }
};
class PerformanceObserver { observe() { } disconnect() { } takeRecords() { return []; } }
PerformanceObserver.supportedEntryTypes = [];

// ------------------------------------------------------------------ timers
let timers = [], timerId = 0, frames = [], nesting = 0, running = null;
const place2 = t => { let i = timers.length; while (i > 0 && timers[i - 1].at > t.at) i--; timers.splice(i, 0, t); };
const addTimer = (f, ms, args, every) => {
  if (typeof f !== 'function') { const s = String(f); f = () => n.run(s, 'timer'); }
  ms = Math.max(nesting > 4 ? 4 : 0, +ms || 0);
  const t = { id: ++timerId, at: n.now() + ms, f, args, every: every ? Math.max(10, ms) : 0, nest: nesting + 1 };
  place2(t);
  return t.id;
};
const setTimeout = (f, ms, ...a) => addTimer(f, ms, a, false);
const setInterval = (f, ms, ...a) => addTimer(f, ms, a, true);
const clearTimeout = id => { const i = timers.findIndex(t => t.id === id); if (i >= 0) timers.splice(i, 1); else if (running && running.id === id) running.every = 0; };
// Runs what is due. Returns how many milliseconds until the next one, -1 for never.
const tick = frame => {
  const t0 = n.now();
  while (later.length) { const f = later.shift(); try { f(); } catch (e) { report(e); } n.jobs(); if (n.now() - t0 > 60) return 0; }
  while (timers.length && timers[0].at <= t0) {
    const t = timers.shift();
    running = t; nesting = t.nest;
    try { t.f.apply(G, t.args); } catch (e) { report(e); }
    n.jobs();
    nesting = 0; running = null;
    if (t.every) { t.at = Math.max(n.now(), t.at + t.every); place2(t); }
    if (n.now() - t0 > 60) return 0;   // let the window breathe
  }
  if (frame && frames.length) {
    const l = frames, now = n.now();
    frames = [];
    for (const f of l) if (!f.gone) { try { f.f.call(G, now); } catch (e) { report(e); } n.jobs(); }
  }
  if (later.length) return 0;
  return timers.length ? Math.max(0, timers[0].at - n.now()) : -1;
};
const requestAnimationFrame = f => { const t = { id: ++timerId, f, gone: false }; frames.push(t); n.frame(); return t.id; };
const cancelAnimationFrame = id => { for (const f of frames) if (f.id === id) f.gone = true; };
const requestIdleCallback = f => setTimeout(() => { const t = n.now(); f({ didTimeout: false, timeRemaining: () => Math.max(0, 30 - (n.now() - t)) }); }, 30);

class MessagePort extends EventTarget {
  postMessage(d) { const o = this[X]; if (o) later.push(() => send(o, 'message', { data: d }, 'MessageEvent')); }
  start() { }
  close() { }
}
handlers(MessagePort.prototype, 'message messageerror');
class MessageChannel { constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); def(this.port1, X, this.port2); def(this.port2, X, this.port1); } }
class BroadcastChannel extends EventTarget { constructor(k) { super(); this.name = k; } postMessage() { } close() { } }
handlers(BroadcastChannel.prototype, 'message messageerror');
const structuredClone = v => {
  const m = new Map();
  const c = x => {
    if (typeof x === 'function' || typeof x === 'symbol' || x && x[I] !== undefined && x.nodeType) throw new DOMException('This value could not be cloned.', 'DataCloneError');
    if (typeof x !== 'object' || x === null) return x;
    if (m.has(x)) return m.get(x);
    let r;
    if (Array.isArray(x)) { m.set(x, r = []); x.forEach((v, i) => r[i] = c(v)); return r; }
    if (x instanceof Date) return new Date(+x);
    if (x instanceof RegExp) return new RegExp(x.source, x.flags);
    if (x instanceof Map) { m.set(x, r = new Map()); for (const [k, v] of x) r.set(c(k), c(v)); return r; }
    if (x instanceof Set) { m.set(x, r = new Set()); for (const v of x) r.add(c(v)); return r; }
    if (x instanceof ArrayBuffer) return x.slice(0);
    if (ArrayBuffer.isView(x)) return x.slice ? x.slice() : new DataView(x.buffer.slice(0));
    if (x instanceof Error) return new x.constructor(x.message);
    if (x instanceof Blob) return x;
    m.set(x, r = {});
    for (const k of Object.keys(x)) r[k] = c(x[k]);
    return r;
  };
  return c(v);
};
