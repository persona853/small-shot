// The browser side of JavaScript: window, document, elements, events, timers, fetch and so on,
// written on top of a small set of native functions (n) that work with node numbers.
((n) => {
'use strict';
const G = globalThis;
const I = Symbol('id'), L = Symbol('listeners'), H = Symbol('handlers'), C = Symbol('cache'), X = Symbol('inner');
const W = new Map();
const def = (o, k, v) => Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable: false });
const get = (o, k, g, s) => Object.defineProperty(o, k, { get: g, set: s, configurable: true, enumerable: true });
const lower = s => String(s).toLowerCase();
const noop = () => {};
let ver = 1;               // goes up with every change to the page
let doc;

class DOMException extends Error {
  constructor(m = '', name = 'Error') { super(m); def(this, 'name', name); }
  get code() { return { IndexSizeError: 1, HierarchyRequestError: 3, NotFoundError: 8, NotSupportedError: 9, InvalidStateError: 11, SyntaxError: 12, SecurityError: 18, NetworkError: 19, AbortError: 20, QuotaExceededError: 22 }[this.name] || 0; }
}

// ------------------------------------------------------------------ events
const later = [];          // tasks that run as soon as the current one is done
const text = e => e && e.stack !== undefined && e.message !== undefined ? `${e.name}: ${e.message}\n${e.stack}` : String(e);
let reporting = false;
const report = e => {
  n.log(3, text(e));
  if (reporting) return;
  reporting = true;
  try { send(G, 'error', { message: String(e && e.message !== undefined ? `${e.name}: ${e.message}` : e), error: e, cancelable: true }, 'ErrorEvent'); } catch { }
  reporting = false;
};
const seen = new Set();
const listenNative = t => { if (!seen.has(t)) { seen.add(t); n.lis(t); } };

class EventTarget {
  addEventListener(type, cb, opt) {
    if (!cb) return;
    type = String(type);
    const self = this ?? G, capture = typeof opt === 'object' && opt ? !!opt.capture : !!opt;
    if (!self[L]) def(self, L, new Map());
    const all = self[L];
    let l = all.get(type);
    if (!l) all.set(type, l = []);
    for (const x of l) if (x.cb === cb && x.capture === capture) return;
    const signal = opt && opt.signal;
    if (signal && signal.aborted) return;
    l.push({ cb, capture, once: !!(opt && opt.once), passive: !!(opt && opt.passive), gone: false });
    if (signal) signal.addEventListener('abort', () => self.removeEventListener(type, cb, capture), { once: true });
    listenNative(type);
  }
  removeEventListener(type, cb, opt) {
    const self = this ?? G, l = self[L] && self[L].get(String(type));
    if (!l) return;
    const capture = typeof opt === 'object' && opt ? !!opt.capture : !!opt;
    const i = l.findIndex(x => x.cb === cb && x.capture === capture);
    if (i >= 0) { l[i].gone = true; self[L].set(String(type), l.filter((_, j) => j !== i)); }
  }
  dispatchEvent(ev) {
    if (!(ev instanceof Event)) throw new TypeError('not an Event');
    ev[X].trusted = false;
    return fire(this ?? G, ev);
  }
}

class Event {
  constructor(type, o) {
    o = o || {};
    def(this, X, { type: String(type), bubbles: !!o.bubbles, cancelable: !!o.cancelable, composed: !!o.composed, target: null, cur: null, phase: 0, prevented: false, stop: 0, passive: false, path: null, trusted: false, time: n.now() });
  }
  get type() { return this[X].type; }
  get bubbles() { return this[X].bubbles; }
  get cancelable() { return this[X].cancelable; }
  get composed() { return this[X].composed; }
  get target() { return this[X].target; }
  get srcElement() { return this[X].target; }
  get currentTarget() { return this[X].cur; }
  get eventPhase() { return this[X].phase; }
  get defaultPrevented() { return this[X].prevented; }
  get isTrusted() { return this[X].trusted; }
  get timeStamp() { return this[X].time; }
  get returnValue() { return !this[X].prevented; }
  set returnValue(v) { if (v === false) this.preventDefault(); }
  get cancelBubble() { return this[X].stop > 0; }
  set cancelBubble(v) { if (v) this.stopPropagation(); }
  preventDefault() { if (this[X].cancelable && !this[X].passive) this[X].prevented = true; }
  stopPropagation() { if (!this[X].stop) this[X].stop = 1; }
  stopImmediatePropagation() { this[X].stop = 2; }
  composedPath() { return this[X].path ? this[X].path.slice() : []; }
  initEvent(t, b, c) { Object.assign(this[X], { type: String(t), bubbles: !!b, cancelable: !!c }); }
}
for (const [k, v] of [['NONE', 0], ['CAPTURING_PHASE', 1], ['AT_TARGET', 2], ['BUBBLING_PHASE', 3]]) { def(Event, k, v); def(Event.prototype, k, v); }
def(Event.prototype, Symbol.toStringTag, 'Event');

const kinds = { Event };
const kind = (name, base, props) => {
  const P = Object.entries(props);
  const K = { [name]: class extends kinds[base] {
    constructor(t, o) { super(t, o); for (const [k, d] of P) def(this, k, o && o[k] !== undefined ? o[k] : d); }
  } }[name];
  def(K.prototype, Symbol.toStringTag, name);
  def(G, name, K);
  return kinds[name] = K;
};
kind('CustomEvent', 'Event', { detail: null });
kinds.CustomEvent.prototype.initCustomEvent = function (t, b, c, d) { this.initEvent(t, b, c); def(this, 'detail', d); };
kind('UIEvent', 'Event', { view: null, detail: 0 });
const mods = { ctrlKey: false, shiftKey: false, altKey: false, metaKey: false };
const Mouse = kind('MouseEvent', 'UIEvent', { ...mods, clientX: 0, clientY: 0, screenX: 0, screenY: 0, button: 0, buttons: 0, relatedTarget: null, movementX: 0, movementY: 0 });
get(Mouse.prototype, 'x', function () { return this.clientX; });
get(Mouse.prototype, 'y', function () { return this.clientY; });
get(Mouse.prototype, 'pageX', function () { return this.clientX + n.sy()[0]; });
get(Mouse.prototype, 'pageY', function () { return this.clientY + n.sy()[1]; });
get(Mouse.prototype, 'offsetX', function () { const t = this.target; return t && t.getBoundingClientRect ? this.clientX - t.getBoundingClientRect().left : this.clientX; });
get(Mouse.prototype, 'offsetY', function () { const t = this.target; return t && t.getBoundingClientRect ? this.clientY - t.getBoundingClientRect().top : this.clientY; });
get(Mouse.prototype, 'which', function () { return this.button + 1; });
Mouse.prototype.getModifierState = function (k) { return !!this[lower(k).replace('control', 'ctrl') + 'Key']; };
Mouse.prototype.initMouseEvent = function (t, b, c) { this.initEvent(t, b, c); };
kind('PointerEvent', 'MouseEvent', { pointerId: 1, width: 1, height: 1, pressure: 0, tiltX: 0, tiltY: 0, pointerType: 'mouse', isPrimary: true });
kind('WheelEvent', 'MouseEvent', { deltaX: 0, deltaY: 0, deltaZ: 0, deltaMode: 0 });
kind('DragEvent', 'MouseEvent', { dataTransfer: null });
const Keyb = kind('KeyboardEvent', 'UIEvent', { ...mods, key: '', code: '', location: 0, repeat: false, isComposing: false, keyCode: 0, charCode: 0 });
get(Keyb.prototype, 'which', function () { return this.keyCode || this.charCode; });
Keyb.prototype.getModifierState = Mouse.prototype.getModifierState;
kind('InputEvent', 'UIEvent', { data: null, inputType: '', isComposing: false });
kind('CompositionEvent', 'UIEvent', { data: '' });
kind('FocusEvent', 'UIEvent', { relatedTarget: null });
kind('SubmitEvent', 'Event', { submitter: null });
kind('MessageEvent', 'Event', { data: null, origin: '', lastEventId: '', source: null, ports: [] });
kind('ProgressEvent', 'Event', { lengthComputable: false, loaded: 0, total: 0 });
kind('ErrorEvent', 'Event', { message: '', filename: '', lineno: 0, colno: 0, error: null });
kind('PromiseRejectionEvent', 'Event', { promise: null, reason: undefined });
kind('HashChangeEvent', 'Event', { oldURL: '', newURL: '' });
kind('PopStateEvent', 'Event', { state: null });
kind('PageTransitionEvent', 'Event', { persisted: false });
kind('BeforeUnloadEvent', 'Event', {});
kind('CloseEvent', 'Event', { code: 1006, reason: '', wasClean: false });
kind('StorageEvent', 'Event', { key: null, oldValue: null, newValue: null, url: '', storageArea: null });
kind('ClipboardEvent', 'Event', { clipboardData: null });
kind('TransitionEvent', 'Event', { propertyName: '', elapsedTime: 0, pseudoElement: '' });
kind('AnimationEvent', 'Event', { animationName: '', elapsedTime: 0, pseudoElement: '' });
kind('ToggleEvent', 'Event', { oldState: '', newState: '' });

const compiled = new Map();
const handlerOf = (t, type) => {
  const h = t[H];
  if (h && type in h) return h[type];
  if (t[I] === undefined || n.type(t[I]) !== 1) return null;
  const src = n.ga(t[I], 'on' + type);
  if (src === null) return null;
  let f = compiled.get(src);
  if (!f) {
    try { f = new Function('event', `with (document) with (this.form || {}) with (this) {\n${src}\n}`); } catch (e) { report(e); f = noop; }
    compiled.set(src, f);
  }
  return f;
};
const call = (t, ev, x, phase) => {
  x.cur = t; x.phase = phase;
  const l = t[L] && t[L].get(x.type);
  if (l) for (let i = 0, k = l.length; i < k; i++) {
    const e = l[i];
    if (e.gone || (phase === 1 && !e.capture) || (phase === 3 && e.capture)) continue;
    if (e.once) t.removeEventListener(x.type, e.cb, e.capture);
    x.passive = e.passive;
    try { typeof e.cb === 'function' ? e.cb.call(t, ev) : e.cb.handleEvent(ev); } catch (err) { report(err); }
    x.passive = false;
    if (x.stop > 1) return;
  }
  if (phase !== 1) {
    const h = handlerOf(t, x.type);
    if (typeof h === 'function') try {
      const top = x.type === 'error' && t === G;
      const r = top ? h.call(t, ev.message, ev.filename, ev.lineno, ev.colno, ev.error) : h.call(t, ev);
      if (top ? r === true : r === false) x.prevented = x.cancelable || x.prevented;
    } catch (err) { report(err); }
  }
};
const fire = (target, ev) => {
  const x = ev[X];
  x.target = target; x.stop = 0;
  const path = [target];
  if (target[I] !== undefined) {
    for (let p = target; (p = p.parentNode || p.host);) path.push(p);
    if (path[path.length - 1] === doc && x.type !== 'load') path.push(G);
  }
  x.path = path;
  for (let i = path.length - 1; i > 0 && !x.stop; i--) call(path[i], ev, x, 1);
  if (!x.stop) call(target, ev, x, 2);
  if (x.bubbles) for (let i = 1; i < path.length && !x.stop; i++) call(path[i], ev, x, 3);
  x.cur = null; x.phase = 0;
  return !x.prevented;
};
const send = (t, type, o = {}, K = 'Event') => {
  const ev = new kinds[K](type, o);
  ev[X].trusted = true;
  return fire(t, ev);
};
const handlers = (proto, names) => {
  for (const t of names.split(' ')) get(proto, 'on' + t, function () { return handlerOf(this ?? G, t); }, function (f) {
    const s = this ?? G;
    if (!s[H]) def(s, H, Object.create(null));
    s[H][t] = typeof f === 'function' ? f : null;
    if (f) listenNative(t);
  });
};

// ------------------------------------------------------------------ nodes
const wrap = id => {
  if (id < 0) return null;
  let w = W.get(id);
  if (w) return w;
  const t = n.type(id);
  let P;
  if (t === 1) P = protoFor(n.tag(id), n.ns(id));
  else if (t === 3) P = Text.prototype;
  else if (t === 8) P = Comment.prototype;
  else if (t === 9) P = HTMLDocument.prototype;
  else if (t === 11) P = DocumentFragment.prototype;
  else return null;
  w = Object.create(P);
  Object.defineProperty(w, I, { value: id });
  Object.defineProperty(w, C, { value: null, writable: true });
  W.set(id, w);
  n.keep(id);
  return w;
};
const idOf = x => { const i = x === null || x === undefined ? undefined : x[I]; if (i === undefined) throw new TypeError('parameter is not a Node'); return i; };
const nodeOf = x => typeof x === 'object' && x && x[I] !== undefined ? x : doc.createTextNode(x);
const many = l => { if (l.length === 1) return nodeOf(l[0]); const f = doc.createDocumentFragment(); for (const x of l) f.appendChild(nodeOf(x)); return f; };

class List {
  constructor(ids) { for (let i = 0; i < ids.length; i++) this[i] = typeof ids[i] === 'number' ? wrap(ids[i]) : ids[i]; def(this, 'length', ids.length); }
  item(i) { return this[i] ?? null; }
}
const AP = Array.prototype;
for (const k of ['forEach', 'entries', 'keys', 'values']) def(List.prototype, k, AP[k]);
def(List.prototype, Symbol.iterator, AP.values);
class NodeList extends List { }
class HTMLCollection extends List {
  namedItem(k) { for (let i = 0; i < this.length; i++) if (this[i].id === k || this[i].getAttribute('name') === k) return this[i]; return null; }
}
class RadioNodeList extends NodeList { get value() { for (const x of this) if (x.checked) return x.value; return ''; } }
for (const c of [NodeList, HTMLCollection]) def(c.prototype, Symbol.toStringTag, c.name);

// Lists that follow the page as it changes.
const live = (Kind, make) => {
  let at = 0, now;
  const cur = () => { if (at !== ver) { now = new Kind(make()); at = ver; } return now; };
  const named = Kind === HTMLCollection;
  return new Proxy(Object.create(Kind.prototype), {
    get(t, k) { const c = cur(); const v = c[k]; return v !== undefined || !named || typeof k !== 'string' || /^\d+$/.test(k) ? v : c.namedItem(k) ?? undefined; },
    has: (t, k) => k in cur(),
    ownKeys: () => Reflect.ownKeys(cur()).filter(k => k !== 'length'),
    getOwnPropertyDescriptor: (t, k) => { const d = Reflect.getOwnPropertyDescriptor(cur(), k); if (d) d.configurable = true; return d; },
  });
};
const cached = (w, k, make) => { const c = w[C] || (w[C] = Object.create(null)); return c[k] ?? (c[k] = make()); };

const ces = new Map();     // custom elements by name
const observers = [];
let current = null;        // document.currentScript

const connected = (root, on) => {
  if (!ces.size) return;
  for (const id of n.ces(root)) {
    const w = wrap(id);
    if (!w) continue;
    upgrade(w);
    const f = on ? w.connectedCallback : w.disconnectedCallback;
    if (w[X] === 'custom' && f) try { f.call(w); } catch (e) { report(e); }
  }
};
const building = [];
const upgrade = w => {
  if (w[X] === 'custom') return;
  const K = ces.get(n.tag(w[I]));
  if (!K) return;
  def(w, X, 'custom');
  Object.setPrototypeOf(w, K.prototype);
  building.push(w);
  try { Reflect.construct(K, [], K); } catch (e) { report(e); }
  building.pop();
  if (w.attributeChangedCallback) for (const a of K.observedAttributes || []) { const v = n.ga(w[I], a); if (v !== null) try { w.attributeChangedCallback(a, null, v, null); } catch (e) { report(e); } }
};

let moDue = false;
const record = (type, target, more) => {
  let r;
  for (const o of observers) for (const [t, opt] of o[X].on) {
    if (type === 'childList' ? !opt.childList : type === 'attributes' ? !opt.attributes : !opt.characterData) continue;
    if (opt.attributeFilter && type === 'attributes' && !opt.attributeFilter.includes(more.attributeName)) continue;
    if (t !== target && !(opt.subtree && t.contains(target))) continue;
    r = r || Object.assign({ type, target, addedNodes: new NodeList([]), removedNodes: new NodeList([]), previousSibling: null, nextSibling: null, attributeName: null, attributeNamespace: null, oldValue: null }, more);
    o[X].queue.push(r);
    if (!moDue) { moDue = true; Promise.resolve().then(flushMO); }
    break;
  }
};
const flushMO = () => {
  moDue = false;
  for (const o of observers.slice()) {
    const q = o[X].queue;
    if (q.length) { o[X].queue = []; try { o[X].cb.call(o, q, o); } catch (e) { report(e); } }
  }
};

const insert = (parent, node, before) => {
  const p = idOf(parent), c = idOf(node), b = before ? idOf(before) : -1;
  const sh = b < 0 && parent[C] && parent[C].shadow;
  const watch = observers.length > 0;
  if (c === b) return node;
  if (watch || ces.size) {
    if (n.type(c) !== 11) { const old = n.par(c); if (old >= 0) detach(wrap(old), node); }
  }
  const r = n.ins(p, c, b);   // 0: not on the page, 1: on the page, a list: and there are scripts in it
  if (r === -1) {             // a fragment: its children move
    for (const k of n.kids(c)) insert(parent, wrap(k), before);
    return node;
  }
  if (r === -2) throw new DOMException('The new child contains the parent.', 'HierarchyRequestError');
  if (r === -3) throw new DOMException('The node before which the new node is to be inserted is not a child of this node.', 'NotFoundError');
  ver++;
  if (watch) record('childList', parent, { addedNodes: new NodeList([c]), previousSibling: node.previousSibling, nextSibling: node.nextSibling });
  if (sh) slots(parent, sh);
  if (r) {
    connected(c, true);
    if (r !== 1) for (const s of r) start(s);
  }
  return node;
};
const detach = (parent, node) => {
  const c = node[I], on = ces.size && n.con(c), watch = observers.length > 0;
  const prev = watch ? node.previousSibling : null, next = watch ? node.nextSibling : null;
  n.rem(c);
  ver++;
  if (watch) record('childList', parent, { removedNodes: new NodeList([c]), previousSibling: prev, nextSibling: next });
  if (on) connected(c, false);
};
const fill = (el, html) => {
  const id = idOf(el), on = ces.size && n.con(id);
  if (on) for (const k of n.kids(id)) connected(k, false);
  const gone = observers.length ? n.kids(id).map(wrap) : null;
  n.sh(id, String(html));
  ver++;
  if (gone) record('childList', el, { addedNodes: new NodeList(n.kids(id)), removedNodes: new NodeList(gone) });
  if (on) for (const k of n.kids(id)) connected(k, true);
};
// A <script> that has just been put into the page.
const start = id => {
  const w = wrap(id), t = lower(n.ga(id, 'type') ?? '').trim(), module = t === 'module';
  if (!module && t && !/^(text|application)\/(x-)?(java|ecma)script$/.test(t.split(';')[0])) return;
  if (n.ga(id, 'src') !== null || module) return n.load(id);
  const src = n.tc(id);
  if (!src) return;
  n.done(id);
  const was = current;
  current = w;
  try { n.run(src, 'inline script'); } catch (e) { report(e); }
  current = was;
};

class Node extends EventTarget {
  constructor() { super(); throw new TypeError('Illegal constructor'); }
  get nodeType() { return n.type(this[I]); }
  get parentNode() { return wrap(n.par(this[I])); }
  get parentElement() { const p = n.par(this[I]); return p >= 0 && n.type(p) === 1 ? wrap(p) : null; }
  get firstChild() { return wrap(n.first(this[I])); }
  get lastChild() { return wrap(n.last(this[I])); }
  get nextSibling() { return wrap(n.next(this[I])); }
  get previousSibling() { return wrap(n.prev(this[I])); }
  get childNodes() { return cached(this, 'nodes', () => live(NodeList, () => n.kids(this[I]))); }
  get ownerDocument() { return doc; }
  get isConnected() { return n.con(this[I]); }
  get baseURI() { return doc.baseURI; }
  get nodeValue() { return null; }
  set nodeValue(v) { }
  get textContent() { return n.tc(this[I]); }
  set textContent(v) {
    v = v === null || v === undefined ? '' : String(v);
    const first = n.first(this[I]);
    if (first >= 0 && v && !observers.length && n.type(first) === 3 && n.next(first) < 0) { n.st(first, v); ver++; return; }
    if (first >= 0) fill(this, '');
    if (v) insert(this, doc.createTextNode(v), null);
  }
  hasChildNodes() { return n.first(this[I]) >= 0; }
  appendChild(c) { return insert(this, c, null); }
  insertBefore(c, b) { return insert(this, c, b ?? null); }
  removeChild(c) {
    if (n.par(idOf(c)) !== this[I]) throw new DOMException('The node to be removed is not a child of this node.', 'NotFoundError');
    detach(this, c);
    return c;
  }
  replaceChild(c, old) {
    if (n.par(idOf(old)) !== this[I]) throw new DOMException('The node to be replaced is not a child of this node.', 'NotFoundError');
    if (c === old) return old;
    const next = old.nextSibling;
    detach(this, old);
    insert(this, c, next === c ? c.nextSibling : next);
    return old;
  }
  cloneNode(deep) { const c = wrap(n.clone(this[I], !!deep)); if (ces.size && n.type(c[I]) !== 3) for (const id of n.ces(c[I])) upgrade(wrap(id)); return c; }
  contains(o) { return !!o && o[I] !== undefined && (o[I] === this[I] || n.has(this[I], o[I])); }
  compareDocumentPosition(o) { return n.cmp(this[I], idOf(o)); }
  isSameNode(o) { return this === o; }
  isEqualNode(o) { return !!o && this.nodeType === o.nodeType && (this.nodeType === 1 ? this.outerHTML === o.outerHTML : this.nodeValue === o.nodeValue); }
  getRootNode() { let p = this, q; while ((q = p.parentNode)) p = q; return p; }
  normalize() { for (let c = this.firstChild; c;) { const x = c.nextSibling; if (c.nodeType === 3) { if (!c.data) this.removeChild(c); else if (x && x.nodeType === 3) { c.data += x.data; this.removeChild(x); continue; } } else c.normalize(); c = x; } }
  lookupNamespaceURI() { return this.namespaceURI ?? null; }
}
const NC = { ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4, PROCESSING_INSTRUCTION_NODE: 7, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10, DOCUMENT_FRAGMENT_NODE: 11, DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8, DOCUMENT_POSITION_CONTAINED_BY: 16 };
for (const k in NC) { def(Node, k, NC[k]); def(Node.prototype, k, NC[k]); }

class CharacterData extends Node {
  get data() { return n.gt(this[I]); }
  set data(v) { const old = observers.length ? n.gt(this[I]) : null; n.st(this[I], v === null ? '' : String(v)); ver++; if (observers.length) record('characterData', this, { oldValue: old }); }
  get nodeValue() { return this.data; }
  set nodeValue(v) { this.data = v; }
  get textContent() { return this.data; }
  set textContent(v) { this.data = v; }
  get length() { return this.data.length; }
  substringData(a, c) { return this.data.substr(a, c); }
  appendData(s) { this.data += s; }
  insertData(i, s) { const d = this.data; this.data = d.slice(0, i) + s + d.slice(i); }
  deleteData(i, c) { const d = this.data; this.data = d.slice(0, i) + d.slice(i + c); }
  replaceData(i, c, s) { const d = this.data; this.data = d.slice(0, i) + s + d.slice(i + c); }
}
class Text extends CharacterData {
  constructor(s = '') { return doc.createTextNode(s); }
  get nodeName() { return '#text'; }
  get wholeText() { return this.data; }
  splitText(i) { const d = this.data, t = doc.createTextNode(d.slice(i)); this.data = d.slice(0, i); if (this.parentNode) insert(this.parentNode, t, this.nextSibling); return t; }
}
class Comment extends CharacterData {
  constructor(s = '') { return doc.createComment(s); }
  get nodeName() { return '#comment'; }
}
class DocumentType extends Node { get nodeName() { return 'html'; } }

const childMethods = {
  remove() { const p = this.parentNode; if (p) detach(p, this); },
  before(...l) { const p = this.parentNode; if (p) insert(p, many(l), this); },
  after(...l) { const p = this.parentNode, x = this.nextSibling; if (p) insert(p, many(l), x); },
  replaceWith(...l) { const p = this.parentNode; if (!p) return; const x = this.nextSibling, m = many(l); if (this.parentNode === p) detach(p, this); insert(p, m, x && x.parentNode === p ? x : null); },
};
const siblings = {
  nextElementSibling() { let i = this[I]; while ((i = n.next(i)) >= 0) if (n.type(i) === 1) return wrap(i); return null; },
  previousElementSibling() { let i = this[I]; while ((i = n.prev(i)) >= 0) if (n.type(i) === 1) return wrap(i); return null; },
};
const elems = id => n.kids(id).filter(k => n.type(k) === 1);
const parentGet = {
  children() { return cached(this, 'kids', () => live(HTMLCollection, () => elems(this[I]))); },
  firstElementChild() { let i = n.first(this[I]); while (i >= 0 && n.type(i) !== 1) i = n.next(i); return wrap(i); },
  lastElementChild() { let i = n.last(this[I]); while (i >= 0 && n.type(i) !== 1) i = n.prev(i); return wrap(i); },
  childElementCount() { return elems(this[I]).length; },
};
const cssEsc = s => String(s).replace(/[^\w\u0080-\uffff-]/g, c => '\\' + c).replace(/^-?\d/, d => d[0] === '-' ? '-\\3' + d[1] + ' ' : '\\3' + d + ' ');
const css = s => { s = String(s); return s; };
const query = (f, id, s) => { const r = f(id, css(s)); if (r === null) throw new DOMException(`'${s}' is not a valid selector.`, 'SyntaxError'); return r; };
const parentMethods = {
  append(...l) { insert(this, many(l), null); },
  prepend(...l) { insert(this, many(l), this.firstChild); },
  replaceChildren(...l) { const m = l.length ? many(l) : null; fill(this, ''); if (m) insert(this, m, null); },
  querySelector(s) { return wrap(query(n.qs, this[I], s)); },
  querySelectorAll(s) { return new NodeList(query(n.qa, this[I], s)); },
  getElementsByTagName(t) { t = String(t); return cached(this, 't:' + t, () => live(HTMLCollection, () => n.qa(this[I], t === '*' ? '*' : cssEsc(t)) ?? [])); },
  getElementsByTagNameNS(_, t) { return this.getElementsByTagName(t); },
  getElementsByClassName(c) { c = String(c); return cached(this, 'c:' + c, () => live(HTMLCollection, () => { const l = c.split(/\s+/).filter(Boolean); return l.length ? n.qa(this[I], l.map(x => '.' + cssEsc(x)).join('')) ?? [] : []; })); },
};
const mix = (K, methods, getters) => {
  for (const k in methods) def(K.prototype, k, methods[k]);
  for (const k in getters) get(K.prototype, k, getters[k]);
};
mix(CharacterData, childMethods, siblings);

class DocumentFragment extends Node {
  constructor() { return doc.createDocumentFragment(); }
  get nodeName() { return '#document-fragment'; }
  getElementById(k) { return this.querySelector('#' + cssEsc(k)); }
}
mix(DocumentFragment, parentMethods, parentGet);
class ShadowRoot extends DocumentFragment { }
