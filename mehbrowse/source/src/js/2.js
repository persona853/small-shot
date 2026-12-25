// ---- classes and styles
class DOMTokenList {
  constructor(el, attr) { def(this, I, el); def(this, X, attr); }
  get value() { return n.ga(this[I][I], this[X]) ?? ''; }
  set value(v) { this[I].setAttribute(this[X], v); }
  get length() { return this[C]().length; }
  [C]() { const v = this.value; return v ? [...new Set(v.split(/\s+/).filter(Boolean))] : []; }
  item(i) { return this[C]()[i] ?? null; }
  contains(t) { t = String(t); const v = this.value; return v === t || v.includes(t) && this[C]().includes(t); }
  add(...t) { const l = this[C](), k = l.length; for (const x of t) { if (x === '' || /\s/.test(x)) throw new DOMException('bad token', x === '' ? 'SyntaxError' : 'InvalidCharacterError'); if (!l.includes(String(x))) l.push(String(x)); } if (l.length !== k) this.value = l.join(' '); }
  remove(...t) { t = t.map(String); const l = this[C](), m = l.filter(x => !t.includes(x)); if (l.length !== m.length) this.value = m.join(' '); }
  toggle(t, on) { const h = this.contains(t); if (on === undefined ? h : !on) { if (h) this.remove(t); return false; } if (!h) this.add(t); return true; }
  replace(a, b) { const l = this[C](), i = l.indexOf(a); if (i < 0) return false; l[i] = b; this.value = [...new Set(l)].join(' '); return true; }
  supports() { return true; }
  toString() { return this.value; }
  forEach(f, t) { this[C]().forEach(f, t); }
  keys() { return this[C]().keys(); }
  values() { return this[C]().values(); }
  entries() { return this[C]().entries(); }
  [Symbol.iterator]() { return this[C]().values(); }
}
for (let i = 0; i < 8; i++) get(DOMTokenList.prototype, i, function () { return this.item(i) ?? undefined; });

const dash = k => k === 'cssFloat' ? 'float' : k.startsWith('--') ? k : k.replace(/[A-Z]/g, c => '-' + c.toLowerCase()).replace(/^(webkit|moz|ms)-/, '-$1-');
const okCss = new Map();
const plain = /^(-?[\d.]+(px|%|em|rem|vh|vw|s|ms|deg)?|none|block|inline|flex|auto|hidden|visible|absolute|relative|fixed|inherit|initial|inline-block)$/;
const valid = (p, v) => {
  if (p.startsWith('--') || plain.test(v)) return true;
  const k = p + ':' + v;
  let r = okCss.get(k);
  if (r === undefined) { if (okCss.size > 400) okCss.clear(); okCss.set(k, r = n.sup(p, v)); }
  return r;
};
const known = p => { let r = okCss.get(p); if (r === undefined) okCss.set(p, r = n.sup(p, 'inherit')); return r; };
const splitCss = s => {
  const m = new Map();
  let depth = 0, q = '', from = 0;
  const add = to => {
    const d = s.slice(from, to), i = d.indexOf(':');
    from = to + 1;
    if (i <= 0) return;
    let k = d.slice(0, i).trim(), v = d.slice(i + 1).trim(), p = '';
    if (!k.startsWith('--')) k = k.toLowerCase();
    const b = /\s*!\s*important$/i.exec(v);
    if (b) { v = v.slice(0, b.index); p = 'important'; }
    if (v) { m.delete(k); m.set(k, [v, p]); }
  };
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (q) { if (c === '\\') i++; else if (c === q) q = ''; }
    else if (c === '"' || c === "'") q = c;
    else if (c === '(') depth++;
    else if (c === ')') depth--;
    else if (c === ';' && depth <= 0) add(i);
  }
  add(s.length);
  return m;
};
class CSSStyleDeclaration {
  get cssText() { return this[X].text(); }
  set cssText(v) { this[X].write(String(v)); }
  get length() { return this[X].map().size; }
  get parentRule() { return null; }
  item(i) { return [...this[X].map().keys()][i] ?? ''; }
  getPropertyValue(k) { k = String(k); return this[X].read(k.startsWith('--') ? k : lower(k)); }
  getPropertyPriority(k) { const v = this[X].map().get(lower(k)); return v ? v[1] : ''; }
  setProperty(k, v, p) { k = String(k); this[X].set(k.startsWith('--') ? k : lower(k), v, p); }
  removeProperty(k) { const old = this[X].read(k); this[X].set(k, ''); return old; }
  [Symbol.iterator]() { return this[X].map().keys(); }
}
const styleTraps = {
  get(t, k) {
    if (typeof k !== 'string' || k in t) return Reflect.get(t, k, t);
    if (/^\d+$/.test(k)) return t.item(+k);
    const p = dash(k);
    return k.startsWith('--') || known(p) ? t[X].read(p) : undefined;
  },
  set(t, k, v) { if (typeof k !== 'string' || k === 'cssText') t[k] = v; else t[X].set(dash(k), v); return true; },
  has(t, k) { return k in t || typeof k === 'string' && known(dash(k)); },
};
const sides = ['top', 'right', 'bottom', 'left'];
const styleOf = (readText, writeText) => {
  const d = new CSSStyleDeclaration();
  let was = null, map = new Map();
  def(d, X, {
    text: () => readText() ?? '',
    write: writeText,
    map() { const t = readText() ?? ''; if (t !== was) { was = t; map = splitCss(t); } return map; },
    read(k) {
      const m = this.map(), v = m.get(k);
      if (v) return v[0];
      const s = /^(margin|padding)-(top|right|bottom|left)$/.exec(k), a = s && m.get(s[1]);
      if (a) { const p = a[0].split(/\s+/), i = sides.indexOf(s[2]); return p[i] ?? p[i - 2] ?? p[0]; }
      return '';
    },
    set(k, v, p) {
      const m = this.map();
      v = v === null || v === undefined ? '' : String(v).trim();
      const had = m.get(k);
      if (v === '') { if (!had) return; m.delete(k); }
      else { if (had && had[0] === v && had[1] === (p || '') || !valid(k, v)) return; m.set(k, [v, p || '']); }
      let s = '';
      for (const [a, b] of m) s += (s ? ' ' : '') + a + ': ' + b[0] + (b[1] ? ' !important' : '') + ';';
      was = s;
      writeText(s);
    },
  });
  return new Proxy(d, styleTraps);
};
const computed = id => {
  const d = new CSSStyleDeclaration();
  def(d, X, { text: () => '', write: noop, map: () => new Map(), read: k => n.cs(id, k) ?? '', set: noop });
  return new Proxy(d, styleTraps);
};

class Attr {
  constructor(el, name) { def(this, I, undefined); def(this, X, el); this.name = this.nodeName = this.localName = name; this.nodeType = 2; this.specified = true; this.namespaceURI = null; this.prefix = null; }
  get value() { return this[X] ? this[X].getAttribute(this.name) ?? '' : this[C] ?? ''; }
  set value(v) { if (this[X]) this[X].setAttribute(this.name, v); else def(this, C, String(v)); }
  get nodeValue() { return this.value; }
  get textContent() { return this.value; }
  get ownerElement() { return this[X]; }
}
class NamedNodeMap {
  constructor(el) { const l = n.an(el[I]); l.forEach((k, i) => { this[i] = new Attr(el, k); if (!(k in this)) def(this, k, this[i]); }); def(this, 'length', l.length); def(this, X, el); }
  item(i) { return this[i] ?? null; }
  getNamedItem(k) { return this[X].getAttributeNode(k); }
  setNamedItem(a) { return this[X].setAttributeNode(a); }
  removeNamedItem(k) { const a = this[X].getAttributeNode(k); this[X].removeAttribute(k); return a; }
  [Symbol.iterator]() { return AP.values.call(this); }
}
class DOMRect {
  constructor(x = 0, y = 0, w = 0, h = 0) { this.x = x; this.y = y; this.width = w; this.height = h; }
  get left() { return this.x; }
  get top() { return this.y; }
  get right() { return this.x + this.width; }
  get bottom() { return this.y + this.height; }
  toJSON() { return { x: this.x, y: this.y, width: this.width, height: this.height, top: this.top, left: this.left, right: this.right, bottom: this.bottom }; }
  static fromRect(r = {}) { return new DOMRect(r.x, r.y, r.width, r.height); }
}
const NS = ['http://www.w3.org/1999/xhtml', 'http://www.w3.org/2000/svg', 'http://www.w3.org/1998/Math/MathML'];
const upper = new Map();
const badName = /[\s"'<>\/=\0]/;

// ------------------------------------------------------------------ elements
class Element extends Node {
  get tagName() { const t = n.tag(this[I]); if (n.ns(this[I])) return t; let u = upper.get(t); if (!u) upper.set(t, u = t.toUpperCase()); return u; }
  get nodeName() { return this.tagName; }
  get localName() { return n.tag(this[I]); }
  get namespaceURI() { return NS[n.ns(this[I])]; }
  get prefix() { return null; }
  get id() { return n.ga(this[I], 'id') ?? ''; }
  set id(v) { this.setAttribute('id', v); }
  get className() { return n.ga(this[I], 'class') ?? ''; }
  set className(v) { this.setAttribute('class', v); }
  get classList() { return cached(this, 'classes', () => new DOMTokenList(this, 'class')); }
  set classList(v) { this.className = v; }
  get slot() { return n.ga(this[I], 'slot') ?? ''; }
  set slot(v) { this.setAttribute('slot', v); }
  get part() { return cached(this, 'part', () => new DOMTokenList(this, 'part')); }
  get attributes() { return new NamedNodeMap(this); }
  getAttribute(k) { return n.ga(this[I], String(k)); }
  getAttributeNS(_, k) { return n.ga(this[I], String(k).replace(/^.*:/, '')); }
  hasAttribute(k) { return n.ga(this[I], String(k)) !== null; }
  hasAttributeNS(_, k) { return this.hasAttribute(k); }
  hasAttributes() { return n.an(this[I]).length > 0; }
  getAttributeNames() { return n.an(this[I]); }
  getAttributeNode(k) { return this.hasAttribute(k) ? new Attr(this, lower(k)) : null; }
  getAttributeNodeNS(_, k) { return this.getAttributeNode(k); }
  setAttributeNode(a) { this.setAttribute(a.name, a.value); return null; }
  removeAttributeNode(a) { this.removeAttribute(a.name); return a; }
  setAttribute(k, v) {
    k = String(k); v = String(v);
    if (k === '' || badName.test(k)) throw new DOMException(`'${k}' is not a valid attribute name.`, 'InvalidCharacterError');
    const watch = observers.length || this[X] === 'custom', old = watch ? n.ga(this[I], k) : null;
    n.sa(this[I], k, v);
    ver++;
    if (watch) attrChanged(this, lower(k), old, v);
  }
  setAttributeNS(ns, k, v) { this.setAttribute(String(k).replace(/^xlink:/, ''), v); }
  removeAttribute(k) {
    k = String(k);
    const old = n.ga(this[I], k);
    if (old === null) return;
    n.ra(this[I], k);
    ver++;
    attrChanged(this, lower(k), old, null);
  }
  removeAttributeNS(_, k) { this.removeAttribute(k); }
  toggleAttribute(k, on) { const h = this.hasAttribute(k); if (on === undefined) on = !h; if (on && !h) this.setAttribute(k, ''); if (!on && h) this.removeAttribute(k); return !!on; }
  matches(s) { return query(n.mt, this[I], s); }
  webkitMatchesSelector(s) { return this.matches(s); }
  closest(s) { return wrap(query(n.cl, this[I], s)); }
  get innerHTML() { return n.gh(this[I]); }
  set innerHTML(v) { fill(this, v === null ? '' : v); }
  get outerHTML() { return n.oh(this[I]); }
  set outerHTML(v) { const p = this.parentNode; if (!p) return; insert(p, fragment(v, p), this); detach(p, this); }
  getHTML() { return this.innerHTML; }
  setHTMLUnsafe(v) { this.innerHTML = v; }
  insertAdjacentHTML(where, html) { adjacent(this, where, fragment(html, /^(beforebegin|afterend)$/i.test(where) ? this.parentNode : this)); }
  insertAdjacentElement(where, el) { adjacent(this, where, el); return el; }
  insertAdjacentText(where, t) { adjacent(this, where, doc.createTextNode(t)); }
  getBoundingClientRect() { const r = n.rect(this[I]); return new DOMRect(r[0], r[1], r[2], r[3]); }
  getClientRects() { const r = this.getBoundingClientRect(); return new List(r.width || r.height ? [r] : []); }
  checkVisibility() { return n.cs(this[I], 'display') !== 'none' && this.getClientRects().length > 0; }
  get clientWidth() { return n.box(this[I])[4]; }
  get clientHeight() { return n.box(this[I])[5]; }
  get clientTop() { return n.box(this[I])[10]; }
  get clientLeft() { return n.box(this[I])[11]; }
  get scrollWidth() { return n.box(this[I])[6]; }
  get scrollHeight() { return n.box(this[I])[7]; }
  get scrollTop() { return isRoot(this) ? n.sy()[1] : n.box(this[I])[8]; }
  set scrollTop(v) { this.scrollTo(this.scrollLeft, v); }
  get scrollLeft() { return isRoot(this) ? n.sy()[0] : n.box(this[I])[9]; }
  set scrollLeft(v) { this.scrollTo(v, this.scrollTop); }
  scrollTo(x, y) { if (typeof x === 'object' && x) { y = x.top ?? this.scrollTop; x = x.left ?? this.scrollLeft; } isRoot(this) ? n.ssc(+x || 0, +y || 0) : n.sct(this[I], +x || 0, +y || 0); }
  scroll(x, y) { this.scrollTo(x, y); }
  scrollBy(x, y) { if (typeof x === 'object' && x) { y = x.top ?? 0; x = x.left ?? 0; } this.scrollTo(this.scrollLeft + (+x || 0), this.scrollTop + (+y || 0)); }
  scrollIntoView(o) { n.into(this[I], typeof o === 'object' && o && o.block || (o === false ? 'end' : 'start')); }
  scrollIntoViewIfNeeded() { n.into(this[I], 'nearest'); }
  attachShadow(o) {
    if (this[C] && this[C].shadow) throw new DOMException('This element already has a shadow root.', 'NotSupportedError');
    const s = wrap(n.mk('shadow-root', 0));
    Object.setPrototypeOf(s, ShadowRoot.prototype);
    def(s, 'host', this); def(s, 'mode', o && o.mode || 'open'); def(s, 'nodeType', 11);
    def(s, 'parentNode', null); def(s, 'parentElement', null);
    const tag = n.tag(this[I]);
    let sheets = [];
    get(s, 'adoptedStyleSheets', () => sheets, l => {
      for (const x of s.querySelectorAll('style[data-adopted]')) detach(x.parentNode, x);
      sheets = [...l];
      for (const x of sheets) { const e = doc.createElement('style'); e.setAttribute('data-adopted', ''); e.textContent = hostCss(x.css, tag); insert(s, e, s.firstChild); }
    });
    get(s, 'innerHTML', () => n.gh(s[I]), v => { fill(s, String(v).replace(/(<style[^>]*>)([^]*?)(<\/style>)/gi, (_, a, b, c) => a + hostCss(b, tag) + c)); slots(this, s); });
    for (const k of ['appendChild', 'append', 'prepend', 'insertBefore', 'replaceChildren']) { const f = s[k]; def(s, k, (...a) => { const r = f.apply(s, a); for (const e of s.querySelectorAll('style:not([data-host])')) { const t = e.textContent; if (/:host|::slotted/.test(t)) e.textContent = hostCss(t, tag); e.setAttribute('data-host', ''); } slots(this, s); return r; }); }
    get(s, 'activeElement', () => doc.activeElement);
    n.ins(this[I], s[I], -1); ver++;
    cached(this, 'shadow', () => s);
    return s;
  }
  get shadowRoot() { const s = this[C] && this[C].shadow; return s && s.mode === 'open' ? s : null; }
  attachInternals() { return { setFormValue: noop, setValidity: noop, checkValidity: () => true, reportValidity: () => true, states: new Set(), form: null, shadowRoot: this[C] && this[C].shadow || null }; }
  animate(f, o) { return new Animation(this, f, o); }
  getAnimations() { return []; }
  setPointerCapture() { }
  releasePointerCapture() { }
  hasPointerCapture() { return false; }
  requestFullscreen() { return Promise.reject(new TypeError('not supported')); }
  computedStyleMap() { const id = this[I]; return { get: k => ({ value: parseFloat(n.cs(id, k)), toString: () => n.cs(id, k) }) }; }
}
// Shadow roots are ordinary children here, so their styles need the name of the element around them.
const hostCss = (t, tag) => t.replace(/:host-context\(([^)]*)\)/g, '$1').replace(/:host\(((?:[^()]|\([^()]*\))*)\)/g, tag + '$1').replace(/:host\b/g, tag).replace(/::slotted\(([^)]*)\)/g, 'slot > $1');
// Put the children of an element where its shadow root has slots for them.
const slots = (host, s) => {
  const l = n.qa(s[I], 'slot');
  if (!l || !l.length) return;
  const named = new Map(l.map(k => [n.ga(k, 'name') ?? '', k]));
  for (const k of n.kids(host[I])) {
    if (k === s[I]) continue;
    const to = named.get(n.type(k) === 1 ? n.ga(k, 'slot') ?? '' : '');
    if (to === undefined) { if (n.type(k) === 1) n.sa(k, 'hidden', ''); continue; }
    if (!slotted.has(to)) { slotted.add(to); n.sh(to, ""); }
    n.ins(to, k, -1);
  }
  ver++;
};
const slotted = new Set();
mix(Element, { ...childMethods, ...parentMethods }, { ...siblings, ...parentGet });
const attrChanged = (el, k, old, v) => {
  if (observers.length) record('attributes', el, { attributeName: k, oldValue: old });
  if (el[X] === 'custom' && el.attributeChangedCallback) { const l = el.constructor.observedAttributes; if (l && l.includes(k)) try { el.attributeChangedCallback(k, old, v, null); } catch (e) { report(e); } }
};
const isRoot = el => { const t = n.tag(el[I]); return t === 'html' || t === 'body' && n.cs(el[I], 'overflow-y') === 'visible'; };
const fragment = (html, ctx) => { const f = doc.createDocumentFragment(); n.frag(f[I], String(html), ctx && ctx.nodeType === 1 ? n.tag(ctx[I]) : 'body'); return f; };
const adjacent = (el, where, node) => {
  switch (lower(where)) {
    case 'beforebegin': return el.parentNode && insert(el.parentNode, node, el);
    case 'afterbegin': return insert(el, node, el.firstChild);
    case 'beforeend': return insert(el, node, null);
    case 'afterend': return el.parentNode && insert(el.parentNode, node, el.nextSibling);
  }
  throw new DOMException('bad position', 'SyntaxError');
};
class Animation extends EventTarget {
  constructor(el, f, o) {
    super();
    const last = Array.isArray(f) ? f[f.length - 1] : f && Object.fromEntries(Object.entries(f).map(([k, v]) => [k, Array.isArray(v) ? v[v.length - 1] : v]));
    this.playState = 'running'; this.currentTime = 0; this.effect = null;
    this.finished = new Promise(r => setTimeout(() => {
      if (o && typeof o === 'object' && /forwards|both/.test(o.fill) && last && el && el.style) for (const k in last) if (!/^(offset|easing|composite)$/.test(k)) el.style[k] = last[k];
      this.playState = 'finished';
      send(this, 'finish');
      r(this);
    }, 10));
    this.ready = Promise.resolve(this);
  }
  cancel() { } finish() { } play() { } pause() { } reverse() { } persist() { } commitStyles() { } updatePlaybackRate() { }
}
handlers(Animation.prototype, 'finish cancel');

class HTMLElement extends Element {
  constructor() {
    const w = building[building.length - 1];
    if (w) { building[building.length - 1] = null; return w; }
    for (const [name, K] of ces) if (K === new.target) {
      const el = wrap(n.mk(name, 0));
      Object.setPrototypeOf(el, K.prototype);
      def(el, X, 'custom');
      return el;
    }
    throw new TypeError('Illegal constructor');
  }
  get style() { return cached(this, 'style', () => styleOf(() => n.ga(this[I], 'style'), v => v ? this.setAttribute('style', v) : this.removeAttribute('style'))); }
  set style(v) { this.style.cssText = v; }
  get dataset() {
    return cached(this, 'data', () => {
      const a = k => 'data-' + k.replace(/[A-Z]/g, c => '-' + c.toLowerCase());
      return new Proxy({}, {
        get: (t, k) => typeof k === 'string' ? n.ga(this[I], a(k)) ?? undefined : t[k],
        set: (t, k, v) => { this.setAttribute(a(k), v); return true; },
        has: (t, k) => typeof k === 'string' && this.hasAttribute(a(k)),
        deleteProperty: (t, k) => { this.removeAttribute(a(k)); return true; },
        ownKeys: () => n.an(this[I]).filter(k => k.startsWith('data-')).map(k => k.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase())),
        getOwnPropertyDescriptor: (t, k) => typeof k === 'string' && this.hasAttribute(a(k)) ? { value: n.ga(this[I], a(k)), enumerable: true, configurable: true, writable: true } : undefined,
      });
    });
  }
  get innerText() { return n.it(this[I]); }
  set innerText(v) { fill(this, ''); String(v ?? '').split(/\r?\n/).forEach((l, i) => { if (i) insert(this, doc.createElement('br'), null); if (l) insert(this, doc.createTextNode(l), null); }); }
  get outerText() { return this.innerText; }
  get offsetLeft() { return n.box(this[I])[0]; }
  get offsetTop() { return n.box(this[I])[1]; }
  get offsetWidth() { return n.box(this[I])[2]; }
  get offsetHeight() { return n.box(this[I])[3]; }
  get offsetParent() { return wrap(n.box(this[I])[12]); }
  click() { if (!this.disabled) n.click(this[I]); }
  focus() { n.focus(this[I]); }
  blur() { if (n.active() === this[I]) n.focus(-1); }
  get tabIndex() { const v = parseInt(n.ga(this[I], 'tabindex')); return isNaN(v) ? (/^(a|button|input|select|textarea)$/.test(n.tag(this[I])) ? 0 : -1) : v; }
  set tabIndex(v) { this.setAttribute('tabindex', v); }
  get hidden() { return this.hasAttribute('hidden'); }
  set hidden(v) { this.toggleAttribute('hidden', !!v); }
  get isContentEditable() { return !!this.closest('[contenteditable=""],[contenteditable=true]'); }
  get contentEditable() { return this.getAttribute('contenteditable') ?? 'inherit'; }
  set contentEditable(v) { this.setAttribute('contenteditable', v); }
  get draggable() { return this.getAttribute('draggable') === 'true'; }
  set draggable(v) { this.setAttribute('draggable', !!v); }
  showPopover() { this.style.display = 'block'; }
  hidePopover() { this.style.display = 'none'; }
}
const EV = 'click dblclick auxclick contextmenu mousedown mouseup mousemove mouseover mouseout mouseenter mouseleave pointerdown pointerup pointermove pointerover pointerout pointerenter pointerleave pointercancel wheel keydown keyup keypress input beforeinput change focus blur focusin focusout submit reset select selectstart selectionchange invalid load error abort scroll scrollend resize toggle copy cut paste drag dragstart dragend dragenter dragleave dragover drop transitionend transitionstart transitionrun transitioncancel animationstart animationend animationiteration animationcancel play playing pause ended timeupdate canplay canplaythrough loadstart loadeddata loadedmetadata progress volumechange waiting seeking seeked stalled suspend durationchange ratechange emptied';
handlers(HTMLElement.prototype, EV);

class SVGElement extends Element {
  get ownerSVGElement() { return this.closest('svg'); }
  getBBox() { const r = this.getBoundingClientRect(); return new DOMRect(0, 0, r.width, r.height); }
  getComputedTextLength() { return this.getBoundingClientRect().width; }
  getTotalLength() { return 100; }
  getPointAtLength() { return { x: 0, y: 0 }; }
  createSVGPoint() { return { x: 0, y: 0, matrixTransform() { return this; } }; }
  createSVGRect() { return new DOMRect(); }
  getScreenCTM() { const r = this.getBoundingClientRect(); return { a: 1, b: 0, c: 0, d: 1, e: r.x, f: r.y, inverse() { return this; }, multiply() { return this; } }; }
  getCTM() { return this.getScreenCTM(); }
  get className() { return { baseVal: n.ga(this[I], 'class') ?? '', animVal: '' }; }
  set className(v) { this.setAttribute('class', v); }
}
for (const k of ['style', 'dataset', 'focus', 'blur', 'tabIndex']) Object.defineProperty(SVGElement.prototype, k, Object.getOwnPropertyDescriptor(HTMLElement.prototype, k));
handlers(SVGElement.prototype, EV);
class SVGSVGElement extends SVGElement { }

// ---- the many kinds of HTML elements
const tags = Object.create(null);
const protoFor = (t, ns) => ns === 1 ? (t === 'svg' ? SVGSVGElement : SVGElement).prototype : (tags[t] || HTMLElement).prototype;
const elem = (name, list, base = HTMLElement) => {
  const K = { [name]: class extends base { } }[name];
  def(K.prototype, Symbol.toStringTag, name);
  for (const t of list.split(' ')) if (t) tags[t] = K;
  def(G, name, K);
  return K;
};
const each = (l, f) => { for (const p of l.split(' ')) { const [k, a = lower(k), d] = p.split(':'); f(k, a, d); } };
const str = (K, l) => each(l, (k, a) => get(K.prototype, k, function () { return n.ga(this[I], a) ?? ''; }, function (v) { this.setAttribute(a, v); }));
const bool = (K, l) => each(l, (k, a) => get(K.prototype, k, function () { return n.ga(this[I], a) !== null; }, function (v) { this.toggleAttribute(a, !!v); }));
const num = (K, l) => each(l, (k, a, d = 0) => get(K.prototype, k, function () { const v = parseInt(n.ga(this[I], a)); return isNaN(v) ? +d : v; }, function (v) { this.setAttribute(a, v); }));
const href = (K, l) => each(l, (k, a) => get(K.prototype, k, function () { const v = n.ga(this[I], a); if (v === null) return ''; const u = n.url(v, doc.baseURI); return u ? u[0] : v; }, function (v) { this.setAttribute(a, v); }));
const parts = ['protocol', 'username', 'password', 'host', 'hostname', 'port', 'pathname', 'search', 'hash'];
const urlParts = K => {
  parts.forEach((k, i) => get(K.prototype, k, function () { const u = n.url(this.href, null); return u ? u[i + 1] : ''; }, function (v) { const u = n.urlset(this.href, k, String(v)); if (u) this.href = u[0]; }));
  get(K.prototype, 'origin', function () { const u = n.url(this.href, null); return u ? u[10] : ''; });
  def(K.prototype, 'toString', function () { return this.href; });
};
const textProp = (K, k = 'text') => get(K.prototype, k, function () { return this.textContent; }, function (v) { this.textContent = v; });
const relList = K => get(K.prototype, 'relList', function () { return cached(this, 'rel', () => new DOMTokenList(this, 'rel')); });

str(HTMLElement, 'title lang dir accessKey popover enterKeyHint inputMode nonce autocapitalize');
str(Element, 'role ariaLabel:aria-label ariaHidden:aria-hidden ariaExpanded:aria-expanded ariaSelected:aria-selected ariaChecked:aria-checked ariaDisabled:aria-disabled');
bool(HTMLElement, 'inert autofocus');
const Anchor = elem('HTMLAnchorElement', 'a');
href(Anchor, 'href'); str(Anchor, 'target rel download hreflang type name ping'); urlParts(Anchor); relList(Anchor); textProp(Anchor);
const MapArea = elem('HTMLAreaElement', 'area');
href(MapArea, 'href'); urlParts(MapArea); str(MapArea, 'target alt coords shape');
const Img = elem('HTMLImageElement', 'img');
str(Img, 'alt srcset sizes loading decoding crossOrigin useMap referrerPolicy fetchPriority');
get(Img.prototype, 'src', function () { const v = n.ga(this[I], 'src'); if (v === null) return ''; const u = n.url(v, doc.baseURI); return u ? u[0] : v; }, function (v) {
  this.setAttribute('src', v);
  if (v && !n.con(this[I])) n.preload(this[I], this.src);   // pictures that scripts load without putting them on the page
});
for (const [k, i] of [['width', 2], ['height', 3]]) get(Img.prototype, k, function () { return n.con(this[I]) ? n.box(this[I])[i] : parseInt(this.getAttribute(k)) || n.img(this[I])[i - 2]; }, function (v) { this.setAttribute(k, v); });
get(Img.prototype, 'naturalWidth', function () { return n.img(this[I])[0]; });
get(Img.prototype, 'naturalHeight', function () { return n.img(this[I])[1]; });
get(Img.prototype, 'complete', function () { return !this.getAttribute('src') || n.img(this[I])[2] > 0; });
get(Img.prototype, 'currentSrc', function () { return this.src; });
Img.prototype.decode = function () { return this.complete ? Promise.resolve() : new Promise((r, j) => { this.addEventListener('load', () => r(), { once: true }); this.addEventListener('error', () => j(new DOMException('The source image cannot be decoded.', 'EncodingError')), { once: true }); }); };
function Image(w, h) { const i = doc.createElement('img'); if (w !== undefined) i.width = w; if (h !== undefined) i.height = h; return i; }
Image.prototype = Img.prototype;
const Script = elem('HTMLScriptElement', 'script');
href(Script, 'src'); str(Script, 'type charset crossOrigin integrity referrerPolicy event'); bool(Script, 'defer noModule'); textProp(Script);
get(Script.prototype, 'async', function () { return !(this[C] && this[C].ordered); }, function (v) { this.toggleAttribute('async', !!v); cached(this, 'ordered', () => true); this[C].ordered = !v; n.order(this[I], !v); });
Script.supports = t => t === 'classic' || t === 'module' || t === 'importmap';
const switchable = K => get(K.prototype, 'disabled', function () { return n.isoff(this[I]); }, function (v) { n.off(this[I], !!v); ver++; });
const LinkEl = elem('HTMLLinkElement', 'link');
href(LinkEl, 'href'); str(LinkEl, 'rel type media as crossOrigin integrity hreflang sizes'); switchable(LinkEl); relList(LinkEl);
get(LinkEl.prototype, 'sheet', function () { return /stylesheet/i.test(this.rel) && n.con(this[I]) ? sheetOf(this) : null; });
const StyleEl = elem('HTMLStyleElement', 'style');
str(StyleEl, 'type media'); switchable(StyleEl);
get(StyleEl.prototype, 'sheet', function () { return n.con(this[I]) ? sheetOf(this) : null; });
str(elem('HTMLMetaElement', 'meta'), 'name content httpEquiv:http-equiv charset media');
const BaseEl = elem('HTMLBaseElement', 'base'); href(BaseEl, 'href'); str(BaseEl, 'target');
elem('HTMLHtmlElement', 'html'); elem('HTMLHeadElement', 'head'); textProp(elem('HTMLTitleElement', 'title')); elem('HTMLBodyElement', 'body');
elem('HTMLDivElement', 'div'); elem('HTMLSpanElement', 'span'); elem('HTMLParagraphElement', 'p'); elem('HTMLHeadingElement', 'h1 h2 h3 h4 h5 h6');
elem('HTMLUListElement', 'ul'); num(elem('HTMLOListElement', 'ol'), 'start:start:1'); num(elem('HTMLLIElement', 'li'), 'value');
elem('HTMLDListElement', 'dl'); elem('HTMLPreElement', 'pre listing'); elem('HTMLQuoteElement', 'q blockquote'); elem('HTMLBRElement', 'br'); elem('HTMLHRElement', 'hr');
elem('HTMLPictureElement', 'picture');
const SourceEl = elem('HTMLSourceElement', 'source'); href(SourceEl, 'src'); str(SourceEl, 'type srcset sizes media');
elem('HTMLUnknownElement', ''); elem('HTMLModElement', 'ins del'); str(elem('HTMLTimeElement', 'time'), 'dateTime');
str(elem('HTMLDataElement', 'data'), 'value'); elem('HTMLMapElement', 'map'); elem('HTMLMenuElement', 'menu'); str(elem('HTMLFontElement', 'font'), 'color size face');
const Slot = elem('HTMLSlotElement', 'slot'); str(Slot, 'name'); Slot.prototype.assignedNodes = Slot.prototype.assignedElements = () => [];
const Tpl = elem('HTMLTemplateElement', 'template');
get(Tpl.prototype, 'content', function () { return wrap(n.tpl(this[I])); });
get(Tpl.prototype, 'innerHTML', function () { return n.gh(n.tpl(this[I])); }, function (v) { fill(this.content, v); });
const Frame = elem('HTMLIFrameElement', 'iframe frame');
href(Frame, 'src'); str(Frame, 'name width height allow srcdoc loading referrerPolicy sandbox'); bool(Frame, 'allowFullscreen');
get(Frame.prototype, 'contentWindow', function () { return n.con(this[I]) ? cached(this, 'win', () => ({ postMessage: noop, closed: false, parent: G, top: G, location: { href: this.src, replace: noop }, focus: noop, document: null, frames: [], length: 0 })) : null; });
get(Frame.prototype, 'contentDocument', () => null);
class HTMLMediaElement extends HTMLElement {
  play() { return Promise.reject(new DOMException('MehBrowse does not play media.', 'NotSupportedError')); }
  pause() { } load() { } canPlayType() { return ''; } fastSeek() { } addTextTrack() { return {}; }
  get paused() { return true; }
  get ended() { return false; }
  get duration() { return NaN; }
  get readyState() { return 0; }
  get networkState() { return 3; }
  get error() { return null; }
  get buffered() { return { length: 0, start: noop, end: noop }; }
  get played() { return this.buffered; }
  get seekable() { return this.buffered; }
  get textTracks() { return []; }
  get currentSrc() { return this.src; }
}
def(G, 'HTMLMediaElement', HTMLMediaElement);
href(HTMLMediaElement, 'src'); str(HTMLMediaElement, 'preload crossOrigin'); bool(HTMLMediaElement, 'autoplay loop controls');
for (const [k, d] of [['volume', 1], ['currentTime', 0], ['playbackRate', 1], ['muted', false]]) get(HTMLMediaElement.prototype, k, function () { return this[C] && this[C][k] !== undefined ? this[C][k] : d; }, function (v) { cached(this, k, () => v); this[C][k] = v; });
const VideoEl = elem('HTMLVideoElement', 'video', HTMLMediaElement);
num(VideoEl, 'width height'); href(VideoEl, 'poster'); get(VideoEl.prototype, 'videoWidth', () => 0); get(VideoEl.prototype, 'videoHeight', () => 0);
elem('HTMLAudioElement', 'audio', HTMLMediaElement);
function Audio(src) { const a = doc.createElement('audio'); if (src) a.src = src; return a; }
Audio.prototype = tags.audio.prototype;
const ObjectEl = elem('HTMLObjectElement', 'object'); href(ObjectEl, 'data'); str(ObjectEl, 'type');
elem('HTMLEmbedElement', 'embed'); elem('HTMLParamElement', 'param'); elem('HTMLTrackElement', 'track');
const Details = elem('HTMLDetailsElement', 'details'); bool(Details, 'open'); str(Details, 'name');
const Dialog = elem('HTMLDialogElement', 'dialog'); bool(Dialog, 'open');
Object.assign(Dialog.prototype, {
  show() { this.setAttribute('open', ''); }, showModal() { this.setAttribute('open', ''); this.setAttribute('data-modal', ''); },
  close(v) { if (!this.open) return; this.removeAttribute('open'); this.removeAttribute('data-modal'); if (v !== undefined) this.returnValue = v; setTimeout(() => send(this, 'close')); },
});
handlers(Dialog.prototype, 'close cancel');

// ---- tables
const Table = elem('HTMLTableElement', 'table'), Sect = elem('HTMLTableSectionElement', 'thead tbody tfoot'), Row = elem('HTMLTableRowElement', 'tr'), Cell = elem('HTMLTableCellElement', 'td th');
elem('HTMLTableCaptionElement', 'caption'); elem('HTMLTableColElement', 'col colgroup');
num(Cell, 'colSpan:colspan:1 rowSpan:rowspan:1'); str(Cell, 'scope headers abbr align vAlign:valign');
const kidsBy = (w, re) => elems(w[I]).filter(k => re.test(n.tag(k)));
get(Table.prototype, 'tBodies', function () { return new HTMLCollection(kidsBy(this, /^tbody$/)); });
for (const [k, re] of [['tHead', /^thead$/], ['tFoot', /^tfoot$/], ['caption', /^caption$/]]) get(Table.prototype, k, function () { return wrap(kidsBy(this, re)[0] ?? -1); });
get(Table.prototype, 'rows', function () { return live(HTMLCollection, () => elems(this[I]).flatMap(k => n.tag(k) === 'tr' ? [k] : /^t(head|body|foot)$/.test(n.tag(k)) ? elems(k) : [])); });
get(Sect.prototype, 'rows', function () { return live(HTMLCollection, () => kidsBy(this, /^tr$/)); });
get(Row.prototype, 'cells', function () { return live(HTMLCollection, () => kidsBy(this, /^t[dh]$/)); });
const place = (p, l, tag, i) => { const el = doc.createElement(tag); insert(p, el, i === undefined || i < 0 || i >= l.length ? null : l[i]); return el; };
Row.prototype.insertCell = function (i) { return place(this, this.cells, 'td', i); };
Row.prototype.deleteCell = function (i) { this.cells[i < 0 ? this.cells.length - 1 : i].remove(); };
Sect.prototype.insertRow = function (i) { return place(this, this.rows, 'tr', i); };
Table.prototype.insertRow = function (i) { const r = this.rows[i]; if (r) return insert(r.parentNode, doc.createElement('tr'), r); const b = this.tBodies; return insert(b[b.length - 1] || insert(this, doc.createElement('tbody'), null), doc.createElement('tr'), null); };
Sect.prototype.deleteRow = Table.prototype.deleteRow = function (i) { this.rows[i < 0 ? this.rows.length - 1 : i].remove(); };
Table.prototype.createTHead = function () { return this.tHead || insert(this, doc.createElement('thead'), this.firstChild); };
Table.prototype.createTBody = function () { return insert(this, doc.createElement('tbody'), null); };
get(Row.prototype, 'rowIndex', function () { const t = this.closest('table'); return t ? [...t.rows].indexOf(this) : -1; });
get(Row.prototype, 'sectionRowIndex', function () { return [...this.parentNode.rows].indexOf(this); });
get(Cell.prototype, 'cellIndex', function () { return [...this.parentNode.cells].indexOf(this); });

// ---- forms
const Field = K => {
  str(K, 'name'); bool(K, 'disabled required');
  get(K.prototype, 'form', function () { const f = this.getAttribute('form'); return f ? doc.getElementById(f) : this.closest('form'); });
  get(K.prototype, 'labels', function () { const l = this.id ? n.qa(doc[I], `label[for="${cssEsc(this.id)}"]`) ?? [] : [], c = this.closest('label'); return new NodeList(c && !l.includes(c[I]) ? [...l, c[I]] : l); });
  get(K.prototype, 'validity', function () {
    const v = this.value, valueMissing = this.required && !(this.type === 'checkbox' || this.type === 'radio' ? this.checked : v), customError = !!(this[C] && this[C].bad);
    const typeMismatch = !!v && (this.type === 'email' && !/^[^\s@]+@[^\s@]+$/.test(v) || this.type === 'url' && !n.url(v, null));
    let patternMismatch = false;
    const re = this.getAttribute('pattern');
    if (re && v) try { patternMismatch = !new RegExp(`^(?:${re})$`, 'u').test(v); } catch { }
    return { valueMissing, typeMismatch, patternMismatch, customError, tooLong: false, tooShort: false, rangeOverflow: false, rangeUnderflow: false, stepMismatch: false, badInput: false, valid: !valueMissing && !customError && !typeMismatch && !patternMismatch };
  });
  get(K.prototype, 'validationMessage', function () { const v = this.validity; return v.valid ? '' : this[C] && this[C].bad || (v.valueMissing ? 'Please fill in this field.' : 'Please check this field.'); });
  get(K.prototype, 'willValidate', function () { return !this.disabled; });
  K.prototype.setCustomValidity = function (s) { cached(this, 'bad', () => ''); this[C].bad = String(s ?? ''); };
  K.prototype.checkValidity = function () { const ok = this.disabled || this.validity.valid; if (!ok) send(this, 'invalid', { cancelable: true }); return ok; };
  K.prototype.reportValidity = function () { const ok = this.checkValidity(); if (!ok) { this.focus(); n.say(this.validationMessage); } return ok; };
};
const Input = elem('HTMLInputElement', 'input');
Field(Input); str(Input, 'placeholder accept autocomplete min max step pattern formAction:formaction alt defaultValue:value'); bool(Input, 'multiple readOnly defaultChecked:checked'); href(Input, 'src'); num(Input, 'size:size:20 maxLength:maxlength:-1 minLength:minlength:-1');
const inputTypes = new Set('hidden text search tel url email password date month week time datetime-local number range color checkbox radio file submit image reset button'.split(' '));
get(Input.prototype, 'type', function () { const t = lower(n.ga(this[I], 'type') ?? 'text'); return inputTypes.has(t) ? t : 'text'; }, function (v) { this.setAttribute('type', v); });
const attrValue = /^(checkbox|radio|hidden|submit|button|reset|image)$/;
get(Input.prototype, 'value', function () { const t = this.type; return attrValue.test(t) ? n.ga(this[I], 'value') ?? (t === 'checkbox' || t === 'radio' ? 'on' : '') : n.val(this[I]); }, function (v) { v = v === null || v === undefined ? '' : String(v); if (attrValue.test(this.type)) this.setAttribute('value', v); else n.sval(this[I], v); });
get(Input.prototype, 'valueAsNumber', function () { return parseFloat(this.value); }, function (v) { this.value = v; });
get(Input.prototype, 'valueAsDate', function () { return this.value ? new Date(this.value) : null; });
get(Input.prototype, 'checked', function () { return n.chk(this[I]); }, function (v) { n.schk(this[I], !!v); ver++; });
get(Input.prototype, 'indeterminate', function () { return !!(this[C] && this[C].ind); }, function (v) { cached(this, 'ind', () => false); this[C].ind = !!v; });
get(Input.prototype, 'files', function () { return this.type === 'file' ? new List([]) : null; }, noop);
get(Input.prototype, 'list', function () { return doc.getElementById(this.getAttribute('list') ?? ''); });
Input.prototype.stepUp = function (k = 1) { this.value = String((+this.value || 0) + k * (+this.step || 1)); };
Input.prototype.stepDown = function (k = 1) { this.stepUp(-k); };
const TextArea = elem('HTMLTextAreaElement', 'textarea');
Field(TextArea); str(TextArea, 'placeholder autocomplete wrap'); bool(TextArea, 'readOnly'); num(TextArea, 'rows:rows:2 cols:cols:20 maxLength:maxlength:-1 minLength:minlength:-1'); textProp(TextArea, 'defaultValue');
get(TextArea.prototype, 'type', () => 'textarea');
get(TextArea.prototype, 'value', function () { return n.val(this[I]); }, function (v) { n.sval(this[I], v === null || v === undefined ? '' : String(v)); });
get(TextArea.prototype, 'textLength', function () { return this.value.length; });
for (const K of [Input, TextArea]) {
  K.prototype.select = function () { this.focus(); n.ssel(this[I], 0, 1e9); };
  K.prototype.setSelectionRange = function (a, b) { n.ssel(this[I], a ?? 0, b ?? 0); };
  K.prototype.setRangeText = function (s, a = this.selectionStart, b = this.selectionEnd) { const v = this.value; this.value = v.slice(0, a) + s + v.slice(b); };
  K.prototype.showPicker = noop;
  get(K.prototype, 'selectionStart', function () { return n.gsel(this[I])[0]; }, function (v) { n.ssel(this[I], v, Math.max(v, this.selectionEnd)); });
  get(K.prototype, 'selectionEnd', function () { return n.gsel(this[I])[1]; }, function (v) { n.ssel(this[I], Math.min(v, this.selectionStart), v); });
  get(K.prototype, 'selectionDirection', () => 'none');
}
const Opt = elem('HTMLOptionElement', 'option'); bool(Opt, 'disabled defaultSelected:selected');
get(Opt.prototype, 'label', function () { return n.ga(this[I], 'label') ?? this.text; }, function (v) { this.setAttribute('label', v); });
get(Opt.prototype, 'value', function () { return n.ga(this[I], 'value') ?? this.text; }, function (v) { this.setAttribute('value', v); });
get(Opt.prototype, 'text', function () { return this.textContent.replace(/\s+/g, ' ').trim(); }, function (v) { this.textContent = v; });
get(Opt.prototype, 'index', function () { const s = this.closest('select'); return s ? n.qa(s[I], 'option').indexOf(this[I]) : 0; });
get(Opt.prototype, 'selected', function () { const s = this.closest('select'); return s && !s.multiple ? s.selectedIndex === this.index : this.hasAttribute('selected'); }, function (v) { const s = this.closest('select'); if (s && !s.multiple) { if (v) s.selectedIndex = this.index; else if (this.selected) s.selectedIndex = 0; } else this.toggleAttribute('selected', !!v); });
get(Opt.prototype, 'form', function () { return this.closest('form'); });
function Option(t, v, d, s) { const o = doc.createElement('option'); if (t !== undefined) o.text = t; if (v !== undefined) o.value = v; if (d || s) o.setAttribute('selected', ''); return o; }
Option.prototype = Opt.prototype;
const OptGroup = elem('HTMLOptGroupElement', 'optgroup'); str(OptGroup, 'label'); bool(OptGroup, 'disabled'); elem('HTMLDataListElement', 'datalist');
const Select = elem('HTMLSelectElement', 'select');
Field(Select); bool(Select, 'multiple'); num(Select, 'size'); str(Select, 'autocomplete');
get(Select.prototype, 'type', function () { return this.multiple ? 'select-multiple' : 'select-one'; });
get(Select.prototype, 'options', function () { return cached(this, 'opts', () => live(HTMLCollection, () => n.qa(this[I], 'option'))); });
get(Select.prototype, 'length', function () { return this.options.length; }, function (v) { while (this.options.length > v) this.options[this.options.length - 1].remove(); });
get(Select.prototype, 'selectedOptions', function () { const i = this.selectedIndex; return new HTMLCollection(this.multiple ? n.qa(this[I], 'option[selected]') : i >= 0 ? [this.options[i]] : []); });
get(Select.prototype, 'selectedIndex', function () { return n.gidx(this[I]); }, function (v) { n.sidx(this[I], +v); ver++; });
get(Select.prototype, 'value', function () { const o = this.options[this.selectedIndex]; return o ? o.value : ''; }, function (v) { v = String(v); this.selectedIndex = [...this.options].findIndex(o => o.value === v); });
Select.prototype.add = function (o, b) { insert(this, o, typeof b === 'number' ? this.options[b] : b ?? null); };
Select.prototype.item = function (i) { return this.options[i] ?? null; };
Select.prototype.remove = function (i) { if (i === undefined) childMethods.remove.call(this); else if (this.options[i]) this.options[i].remove(); };
const Btn = elem('HTMLButtonElement', 'button'); Field(Btn); str(Btn, 'value formAction:formaction formMethod:formmethod');
get(Btn.prototype, 'type', function () { const t = lower(n.ga(this[I], 'type') ?? ''); return t === 'button' || t === 'reset' ? t : 'submit'; }, function (v) { this.setAttribute('type', v); });
const Label = elem('HTMLLabelElement', 'label'); str(Label, 'htmlFor:for');
get(Label.prototype, 'control', function () { const f = this.htmlFor; return f ? doc.getElementById(f) : this.querySelector('input,select,textarea,button'); });
get(Label.prototype, 'form', function () { const c = this.control; return c ? c.form : null; });
const FieldSet = elem('HTMLFieldSetElement', 'fieldset'); Field(FieldSet); elem('HTMLLegendElement', 'legend');
get(FieldSet.prototype, 'elements', function () { return new HTMLCollection(n.qa(this[I], 'input,select,textarea,button')); });
const Output = elem('HTMLOutputElement', 'output'); str(Output, 'name htmlFor:for'); textProp(Output, 'value');
const Prog = elem('HTMLProgressElement', 'progress'), Meter = elem('HTMLMeterElement', 'meter');
for (const K of [Prog, Meter]) for (const [k, d] of [['value', 0], ['max', 1], ['min', 0]]) get(K.prototype, k, function () { const v = parseFloat(this.getAttribute(k)); return isNaN(v) ? d : v; }, function (v) { this.setAttribute(k, v); });
get(Prog.prototype, 'position', function () { return this.hasAttribute('value') ? this.value / this.max : -1; });
const Form = elem('HTMLFormElement', 'form');
str(Form, 'name enctype target acceptCharset:accept-charset autocomplete'); bool(Form, 'noValidate');
get(Form.prototype, 'method', function () { return lower(this.getAttribute('method') ?? 'get') === 'post' ? 'post' : 'get'; }, function (v) { this.setAttribute('method', v); });
get(Form.prototype, 'action', function () { const u = n.url(this.getAttribute('action') || doc.URL, doc.baseURI); return u ? u[0] : ''; }, function (v) { this.setAttribute('action', v); });
get(Form.prototype, 'elements', function () { return cached(this, 'els', () => live(HTMLCollection, () => { const id = this.id, l = n.qa(this[I], 'input:not([type=image]),select,textarea,button,output,fieldset,object'); return id ? [...new Set([...l, ...n.qa(doc[I], `[form="${cssEsc(id)}"]`) ?? []])] : l; })); });
get(Form.prototype, 'length', function () { return this.elements.length; });
Object.assign(Form.prototype, {
  submit() { n.submit(this[I], -1); },
  requestSubmit(b) { if (!this.noValidate && !this.reportValidity()) return; if (send(this, 'submit', { bubbles: true, cancelable: true, submitter: b ?? null }, 'SubmitEvent')) n.submit(this[I], b ? b[I] : -1); },
  checkValidity() { let ok = true; for (const e of this.elements) if (e.checkValidity && !e.checkValidity()) ok = false; return ok; },
  reportValidity() { for (const e of this.elements) if (e.checkValidity && !e.checkValidity()) { e.reportValidity(); return false; } return true; },
  reset() {
    if (!send(this, 'reset', { bubbles: true, cancelable: true })) return;
    for (const e of this.elements) {
      if (e instanceof Input) { if (/^(checkbox|radio)$/.test(e.type)) e.checked = e.defaultChecked; else if (!attrValue.test(e.type)) e.value = e.defaultValue; }
      else if (e instanceof TextArea) e.value = e.defaultValue;
      else if (e instanceof Select) e.selectedIndex = Math.max(0, [...e.options].findIndex(o => o.defaultSelected));
    }
  },
});
// form.fieldname
Object.setPrototypeOf(Form.prototype, new Proxy(HTMLElement.prototype, { get(t, k, r) { if (typeof k === 'string' && !(k in t) && r && r[I] !== undefined) { const l = [...r.elements].filter(e => e.name === k || e.id === k); return l.length > 1 ? new RadioNodeList(l) : l[0]; } return Reflect.get(t, k, r); } }));

// ---- canvas: scripts can use it, but nothing is drawn yet
class CanvasGradient { addColorStop() { } }
class CanvasRenderingContext2D {
  constructor(el) { this.canvas = el; Object.assign(this, { fillStyle: '#000000', strokeStyle: '#000000', lineWidth: 1, font: '10px sans-serif', textAlign: 'start', textBaseline: 'alphabetic', globalAlpha: 1, globalCompositeOperation: 'source-over', lineCap: 'butt', lineJoin: 'miter', miterLimit: 10, shadowBlur: 0, shadowColor: 'transparent', shadowOffsetX: 0, shadowOffsetY: 0, imageSmoothingEnabled: true, direction: 'ltr', filter: 'none', lineDashOffset: 0 }); }
  measureText(s) { const px = parseFloat((/([\d.]+)px/.exec(this.font) || [])[1] ?? 10), w = String(s).length * px * 0.5; return { width: w, actualBoundingBoxLeft: 0, actualBoundingBoxRight: w, actualBoundingBoxAscent: px * .75, actualBoundingBoxDescent: px * .2, fontBoundingBoxAscent: px * .9, fontBoundingBoxDescent: px * .2 }; }
  createLinearGradient() { return new CanvasGradient(); }
  createRadialGradient() { return new CanvasGradient(); }
  createConicGradient() { return new CanvasGradient(); }
  createPattern() { return null; }
  getImageData(x, y, w, h) { return new ImageData(w, h); }
  createImageData(w, h) { return typeof w === 'object' ? new ImageData(w.width, w.height) : new ImageData(w, h); }
  getLineDash() { return []; }
  getTransform() { return new DOMMatrix(); }
  isPointInPath() { return false; }
  isPointInStroke() { return false; }
  getContextAttributes() { return {}; }
  isContextLost() { return false; }
}
for (const k of 'save restore scale rotate translate transform setTransform resetTransform beginPath closePath moveTo lineTo bezierCurveTo quadraticCurveTo arc arcTo ellipse rect roundRect fill stroke clip fillRect strokeRect clearRect fillText strokeText drawImage putImageData setLineDash drawFocusIfNeeded reset'.split(' ')) def(CanvasRenderingContext2D.prototype, k, noop);
class ImageData { constructor(a, b, c) { if (typeof a === 'object') { this.data = a; this.width = b; this.height = c ?? a.length / 4 / b; } else { this.width = a | 0; this.height = b | 0; this.data = new Uint8ClampedArray(this.width * this.height * 4); } this.colorSpace = 'srgb'; } }
class DOMMatrix { constructor() { Object.assign(this, { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0, m41: 0, m42: 0, is2D: true, isIdentity: true }); } multiply() { return this; } translate() { return this; } scale() { return this; } rotate() { return this; } inverse() { return this; } transformPoint(p) { return p; } }
const Canvas = elem('HTMLCanvasElement', 'canvas'); num(Canvas, 'width:width:300 height:height:150');
Canvas.prototype.getContext = function (t) { return t === '2d' ? cached(this, 'ctx', () => new CanvasRenderingContext2D(this)) : null; };
Canvas.prototype.toDataURL = () => 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
Canvas.prototype.toBlob = f => { setTimeout(() => f(null)); };

// ---- style sheets, as far as scripts usually need them
class CSSStyleSheet {
  get disabled() { return this.ownerNode ? n.isoff(this.ownerNode[I]) : false; }
  set disabled(v) { if (this.ownerNode) n.off(this.ownerNode[I], !!v); }
  constructor() { this.css = ''; this.cssRules = []; this.rules = this.cssRules; this.media = { mediaText: '', length: 0 }; }
  insertRule(r, i = 0) { this.cssRules.splice(i, 0, rule(r)); if (this.ownerNode) this.ownerNode.appendChild(doc.createTextNode(r)); return i; }
  addRule(s, b, i) { this.insertRule(`${s}{${b}}`, i); return -1; }
  deleteRule(i) { this.cssRules.splice(i, 1); if (this.ownerNode && n.tag(this.ownerNode[I]) === 'style') this.ownerNode.textContent = this.cssRules.map(r => r.cssText).join('\n'); }
  removeRule(i) { this.deleteRule(i); }
  replaceSync(t) { this.css = String(t); if (this.adopted) this.adopted.textContent = this.css; }
  replace(t) { this.replaceSync(t); return Promise.resolve(this); }
}
const rule = r => ({ cssText: String(r), selectorText: String(r).split('{')[0].trim(), type: 1, style: { cssText: (/\{([^]*)\}/.exec(r) || [])[1] ?? '' } });
const sheetOf = el => cached(el, 'sheet', () => { const s = new CSSStyleSheet(); s.ownerNode = el; s.href = el.href ?? null; if (n.tag(el[I]) === 'style') { const t = el.textContent; if (t.length < 20000) s.cssRules = s.rules = (t.match(/[^{}]+\{[^{}]*\}/g) || []).map(rule); } return s; });
let adopted = [];
