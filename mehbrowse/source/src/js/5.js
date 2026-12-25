// ------------------------------------------------------------------ window
const crypto = {
  getRandomValues(a) { bytesOf(a).set(n.rnd(a.byteLength)); return a; },
  randomUUID() { const b = n.rnd(16); b[6] = b[6] & 15 | 64; b[8] = b[8] & 63 | 128; const h = Array.from(b, x => x.toString(16).padStart(2, '0')).join(''); return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`; },
  subtle: { digest: async (a, b) => { const r = n.sha(String(a.name ?? a).toUpperCase(), bytesOf(b)); if (!r) throw new DOMException('Unrecognized name.', 'NotSupportedError'); return r.slice().buffer; } },
};
const marks = [];
const performance = Object.assign(new EventTarget(), {
  now: () => n.now(), timeOrigin: Date.now() - n.now(),
  mark(k, o) { const e = { name: k, entryType: 'mark', startTime: o && o.startTime || n.now(), duration: 0, detail: o && o.detail || null }; marks.push(e); if (marks.length > 500) marks.shift(); return e; },
  measure(k, a, b) { const f = x => typeof x === 'number' ? x : (marks.findLast(m => m.name === x) || { startTime: 0 }).startTime; if (typeof a === 'object' && a) { b = a.end; a = a.start; } const s = a === undefined ? 0 : f(a), e = b === undefined ? n.now() : f(b), r = { name: k, entryType: 'measure', startTime: s, duration: e - s, detail: null }; marks.push(r); return r; },
  getEntries: () => marks.slice(), getEntriesByName: k => marks.filter(m => m.name === k), getEntriesByType: t => marks.filter(m => m.entryType === t),
  clearMarks: k => { for (let i = marks.length; i--;) if (marks[i].entryType === 'mark' && (k === undefined || marks[i].name === k)) marks.splice(i, 1); },
  clearMeasures: noop, clearResourceTimings: noop, setResourceTimingBufferSize: noop, toJSON: () => ({}), navigation: { type: 0, redirectCount: 0 },
  timing: Object.fromEntries('navigationStart fetchStart requestStart responseStart responseEnd domLoading domInteractive domContentLoadedEventStart domContentLoadedEventEnd domComplete loadEventStart loadEventEnd'.split(' ').map(k => [k, Date.now()])),
});
const mqls = [];
class MediaQueryList extends EventTarget {
  constructor(q) { super(); this.media = String(q); def(this, X, n.media(this.media)); mqls.push(this); if (mqls.length > 200) mqls.shift(); }
  get matches() { return n.media(this.media); }
  addListener(f) { this.addEventListener('change', f); }
  removeListener(f) { this.removeEventListener('change', f); }
}
handlers(MediaQueryList.prototype, 'change');
class Navigator { }
const no = (m, k) => Promise.reject(new DOMException(m, k));
const navigator = Object.assign(Object.create(Navigator.prototype), {
  userAgent: n.agent, appVersion: n.agent.slice(8), appName: 'Netscape', appCodeName: 'Mozilla', product: 'Gecko', productSub: '20100101', vendor: '', platform: 'Linux i686', oscpu: 'Linux i686', language: n.lang, languages: Object.freeze([n.lang, 'en']), onLine: true, cookieEnabled: true, doNotTrack: '1', globalPrivacyControl: true, hardwareConcurrency: 1, deviceMemory: 1, maxTouchPoints: 0, webdriver: false, pdfViewerEnabled: false, plugins: new List([]), mimeTypes: new List([]),
  javaEnabled: () => false, sendBeacon: () => true, vibrate: () => false, registerProtocolHandler: noop,
  clipboard: { writeText: t => n.copy(String(t)) ? Promise.resolve() : no('Write permission denied.', 'NotAllowedError'), readText: () => no('Read permission denied.', 'NotAllowedError') },
  permissions: { query: () => Promise.resolve(Object.assign(new EventTarget(), { state: 'denied', onchange: null })) },
  storage: { estimate: () => Promise.resolve({ quota: 3e6, usage: 0 }), persist: () => Promise.resolve(false), persisted: () => Promise.resolve(false) },
  mediaDevices: { enumerateDevices: () => Promise.resolve([]), getUserMedia: () => no('No camera or microphone.', 'NotAllowedError') },
});
const waiting = new Map();
class CustomElementRegistry {
  define(name, K) {
    name = String(name);
    if (ces.has(name)) throw new DOMException(`"${name}" has already been defined`, 'NotSupportedError');
    if (!/^[a-z][^A-Z\s]*-[^A-Z\s]*$/.test(name)) throw new DOMException(`"${name}" is not a valid custom element name`, 'SyntaxError');
    ces.set(name, K);
    for (const id of n.qa(doc[I], cssEsc(name)) ?? []) { const w = wrap(id); upgrade(w); if (w.connectedCallback) try { w.connectedCallback(); } catch (e) { report(e); } }
    const l = waiting.get(name);
    if (l) { waiting.delete(name); l.forEach(f => f(K)); }
  }
  get(k) { return ces.get(k); }
  getName(K) { for (const [k, v] of ces) if (v === K) return k; return null; }
  whenDefined(k) { return ces.has(k) ? Promise.resolve(ces.get(k)) : new Promise(r => { if (!waiting.has(k)) waiting.set(k, []); waiting.get(k).push(r); }); }
  upgrade(r) { for (const id of n.ces(r[I])) upgrade(wrap(id)); }
}
const show = a => a.map(x => { if (typeof x === 'string') return x; if (x instanceof Error) return text(x); try { return typeof x === 'object' && x !== null && x[I] === undefined ? JSON.stringify(x) : String(x); } catch { return Object.prototype.toString.call(x); } }).join(' ');
const counts = {}, clocks = {}, con = k => (...a) => n.log(k, show(a)), lap = (k = 'default') => n.log(0, `${k}: ${(n.now() - clocks[k]).toFixed(1)} ms`);
const console = { log: con(0), info: con(0), debug: con(0), trace: con(0), dir: con(0), table: con(0), group: con(0), groupCollapsed: con(0), warn: con(1), error: con(2), groupEnd: noop, clear: noop, assert: (c, ...a) => { if (!c) n.log(2, 'Assertion failed: ' + show(a)); }, count: (k = 'default') => n.log(0, `${k}: ${counts[k] = (counts[k] || 0) + 1}`), countReset: k => { delete counts[k]; }, time: (k = 'default') => { clocks[k] = n.now(); }, timeEnd: lap, timeLog: lap, timeStamp: noop, profile: noop, profileEnd: noop };

class Window extends EventTarget { constructor() { super(); throw new TypeError('Illegal constructor'); } }
const WEV = 'beforeunload unload pagehide pageshow popstate hashchange message messageerror online offline storage unhandledrejection rejectionhandled languagechange afterprint beforeprint';
handlers(Window.prototype, EV + ' ' + WEV);
// <body onload> belongs to the window
for (const t of ('load error focus blur resize scroll ' + WEV).split(' ')) get(tags.body.prototype, 'on' + t, () => G['on' + t], (f) => { G['on' + t] = f; });
let winName = '', event;
const screen = { width: n.screen[0], height: n.screen[1], availWidth: n.screen[0], availHeight: n.screen[1], colorDepth: 24, pixelDepth: 24, availLeft: 0, availTop: 0, orientation: Object.assign(new EventTarget(), { type: 'landscape-primary', angle: 0, lock: () => no('', 'NotSupportedError'), unlock: noop }) };
const scrollTo = (x, y) => { if (typeof x === 'object' && x) { y = x.top ?? n.sy()[1]; x = x.left ?? n.sy()[0]; } n.ssc(+x || 0, +y || 0); };
const all = {
  EventTarget, Event, Node, CharacterData, Text, Comment, Element, HTMLElement, SVGElement, SVGSVGElement, Document, HTMLDocument, DocumentFragment, DocumentType, ShadowRoot, Attr, NamedNodeMap, NodeList, HTMLCollection, RadioNodeList, DOMTokenList, CSSStyleDeclaration, CSSStyleSheet, DOMRect, DOMRectReadOnly: DOMRect, DOMMatrix, DOMException, DOMParser, XMLSerializer, TreeWalker, NodeFilter, Range, Animation,
  Image, Audio, Option, MutationObserver, WebKitMutationObserver: MutationObserver, IntersectionObserver, ResizeObserver, PerformanceObserver, MessagePort, MessageChannel, BroadcastChannel, CanvasRenderingContext2D, CanvasGradient, ImageData,
  URL, webkitURL: URL, URLSearchParams, Location, History, TextEncoder, TextDecoder, Blob, File, FileReader, FormData, Headers, Request, Response, AbortController, AbortSignal, ReadableStream, WritableStream, TransformStream, TextDecoderStream, TextEncoderStream, XMLHttpRequest, XMLHttpRequestUpload, XMLHttpRequestEventTarget, WebSocket, EventSource, Storage, MediaQueryList, Navigator, CustomElementRegistry, Window,
  setTimeout, setInterval, clearTimeout, clearInterval: clearTimeout, requestAnimationFrame, cancelAnimationFrame, requestIdleCallback, cancelIdleCallback: clearTimeout, structuredClone, fetch, atob, btoa, history, navigator, clientInformation: navigator, crypto, performance, console, screen,
  customElements: Object.create(CustomElementRegistry.prototype), queueMicrotask: f => { Promise.resolve().then(f).catch(report); },
  getComputedStyle: e => computed(idOf(e)), matchMedia: q => new MediaQueryList(q), getSelection: () => selection,
  postMessage: d => { const c = structuredClone(d); later.push(() => send(G, 'message', { data: c, origin: location.origin, source: G }, 'MessageEvent')); },
  scrollTo, scroll: scrollTo, scrollBy: (x, y) => { if (typeof x === 'object' && x) { y = x.top ?? 0; x = x.left ?? 0; } const s = n.sy(); n.ssc(s[0] + (+x || 0), s[1] + (+y || 0)); },
  alert: s => { n.ask(String(s ?? ''), 0, ''); }, confirm: s => n.ask(String(s ?? ''), 1, '') !== null, prompt: (s, d) => n.ask(String(s ?? ''), 2, String(d ?? '')),
  print: noop, focus: noop, blur: noop, stop: noop, close: () => n.close(), moveTo: noop, resizeTo: noop, moveBy: noop, resizeBy: noop, captureEvents: noop, releaseEvents: noop,
  open: (u = '', t) => { const p = u && n.url(String(u), doc.baseURI); if (!p) return null; if (/^_(self|top|parent)$/.test(t)) { go(p[0]); return G; } n.open(p[0]); return null; },
  reportError: report, isSecureContext: n.here().startsWith('https:'), crossOriginIsolated: false, devicePixelRatio: 1, closed: false, opener: null, frameElement: null, length: 0, screenX: 0, screenY: 0, screenLeft: 0, screenTop: 0, status: '', external: {}, origin: loc(10),
  CSS: { supports: (a, b) => b === undefined ? n.supc(String(a)) : n.sup(String(a), String(b)), escape: cssEsc, registerProperty: noop },
};
for (const k in all) def(G, k, all[k]);
for (const k of ['window', 'self', 'frames', 'parent', 'top']) get(G, k, () => G, k === 'window' || k === 'top' ? undefined : v => { def(G, k, v); });
get(G, 'location', () => location, v => { location.href = v; });
get(G, 'name', () => winName, v => { winName = String(v); });
get(G, 'innerWidth', () => n.view()[0]); get(G, 'innerHeight', () => n.view()[1]); get(G, 'outerWidth', () => n.view()[0]); get(G, 'outerHeight', () => n.view()[1] + 60);
for (const [k, i] of [['scrollX', 0], ['pageXOffset', 0], ['scrollY', 1], ['pageYOffset', 1]]) get(G, k, () => n.sy()[i], v => { def(G, k, v); });
for (const k of ['local', 'session']) { let s; get(G, k + 'Storage', () => s ??= storage(k)); }
get(G, 'event', () => event, v => { def(G, 'event', v); });
Object.setPrototypeOf(G, Window.prototype);
// elements can be used by their id, and forms by their name, without looking them up
const byName = (k, forms) => { if (typeof k !== 'string' || !doc) return undefined; const i = forms ? -1 : n.byid(k); return wrap(i >= 0 ? i : n.qs(n.root(), `form[name="${cssEsc(k)}"],img[name="${cssEsc(k)}"],embed[name="${cssEsc(k)}"]`) ?? -1) ?? undefined; };
const named = (K, base, forms) => Object.setPrototypeOf(K.prototype, new Proxy(base, { get: (t, k, r) => k in t ? Reflect.get(t, k, r) : byName(k, forms) }));
named(Window, EventTarget.prototype, false);
named(HTMLDocument, Document.prototype, true);
def(G, 'constructor', Window);
get(G, 'document', () => doc);

// import(...) in scripts becomes __import(where, what), so that files can be fetched without freezing the window
def(G, '__import', (from, what) => new Promise((ok, no) => {
  const id = ++askId;
  asked.set(id, (_s, url, _h, _b, err) => { if (err) no(new TypeError(`Failed to import ${what} (${err})`)); else import(url).then(ok, no); });
  n.imp(id, String(from), String(what));
}));

// ---- languages: enough of Intl for dates and numbers
if (typeof G.Intl === 'undefined') {
  const D = 'Sunday Monday Tuesday Wednesday Thursday Friday Saturday'.split(' '), Mo = 'January February March April May June July August September October November December'.split(' ');
  const two = x => String(x).padStart(2, '0');
  class NumberFormat {
    constructor(l, o = {}) { this.o = o ?? {}; def(this, 'format', v => this.fmt(v)); }
    fmt(v) {
      const o = this.o;
      v = Number(v);
      if (isNaN(v)) return 'NaN';
      if (!isFinite(v)) return v < 0 ? '-∞' : '∞';
      let suf = '', most = o.maximumFractionDigits;
      if (o.style === 'percent') { v *= 100; suf = '%'; }
      if (o.notation === 'compact') for (const [k, s] of [[1e12, 'T'], [1e9, 'B'], [1e6, 'M'], [1e3, 'K']]) if (Math.abs(v) >= k) { v /= k; suf = s; most ??= Math.abs(v) < 100 ? 1 : 0; break; }
      const cur = o.style === 'currency', min = o.minimumFractionDigits ?? (cur ? 2 : 0), max = Math.max(min, most ?? (cur ? 2 : o.style === 'percent' ? 0 : 3));
      const s = o.maximumSignificantDigits ? String(+Math.abs(v).toPrecision(o.maximumSignificantDigits)) : Math.abs(v).toFixed(Math.min(20, max));
      let [a, b = ''] = s.split('.');
      while (b.length > min && b.endsWith('0')) b = b.slice(0, -1);
      a = a.padStart(o.minimumIntegerDigits ?? 1, '0');
      if (o.useGrouping !== false) a = a.replace(/\B(?=(\d{3})+(?!\d))/g, ',');
      let r = a + (b ? '.' + b : '');
      if (cur) r = ({ USD: '$', EUR: '€', GBP: '£', JPY: '¥' }[o.currency] ?? o.currency + ' ') + r;
      if (o.style === 'unit') suf = ' ' + ({ kilometer: 'km', kilobyte: 'kB', megabyte: 'MB', celsius: '°C' }[o.unit] ?? o.unit);
      return (v < 0 && /[1-9]/.test(r) ? '-' : o.signDisplay === 'always' ? '+' : '') + r + suf;
    }
    formatToParts(v) { return [{ type: 'literal', value: this.fmt(v) }]; }
    resolvedOptions() { return { locale: 'en-US', numberingSystem: 'latn', style: 'decimal', ...this.o }; }
  }
  const dateStyles = { full: { weekday: 'long', year: 'numeric', month: 'long', day: 'numeric' }, long: { year: 'numeric', month: 'long', day: 'numeric' }, medium: { year: 'numeric', month: 'short', day: 'numeric' }, short: { year: '2-digit', month: 'numeric', day: 'numeric' } };
  class DateTimeFormat {
    constructor(l, o = {}) { this.o = o ?? {}; def(this, 'format', d => this.formatToParts(d).map(p => p.value).join('')); }
    formatToParts(d) {
      d = d === undefined ? new Date() : new Date(d);
      if (isNaN(d)) throw new RangeError('Invalid time value');
      const o = { ...this.o }, utc = /^(UTC|GMT|Etc\/UTC)$/i.test(o.timeZone ?? ''), g = k => utc ? d['getUTC' + k]() : d['get' + k]();
      if (o.dateStyle) Object.assign(o, dateStyles[o.dateStyle]);
      if (o.timeStyle) Object.assign(o, { hour: 'numeric', minute: '2-digit' }, o.timeStyle === 'short' ? {} : { second: '2-digit' });
      if (!['weekday', 'year', 'month', 'day', 'hour', 'minute', 'second', 'dayPeriod', 'fractionalSecondDigits'].some(k => o[k])) Object.assign(o, { year: 'numeric', month: 'numeric', day: 'numeric' });
      const p = [], lit = value => { if (p.length) p.push({ type: 'literal', value }); }, add = (type, v) => p.push({ type, value: String(v) }), words = /short|long|narrow/.test(o.month ?? '');
      if (o.weekday) add('weekday', o.weekday === 'long' ? D[g('Day')] : D[g('Day')].slice(0, 3));
      if (o.month) { lit(', '); const m = g('Month'); add('month', o.month === 'long' ? Mo[m] : words ? Mo[m].slice(0, 3) : o.month === '2-digit' ? two(m + 1) : m + 1); }
      if (o.day) { lit(o.month ? words ? ' ' : '/' : ' '); add('day', o.day === '2-digit' ? two(g('Date')) : g('Date')); }
      if (o.year) { lit(words ? o.day ? ', ' : ' ' : '/'); add('year', o.year === '2-digit' ? two(g('FullYear') % 100) : g('FullYear')); }
      if (o.hour) {
        lit(', ');
        const h24 = o.hour12 === false || o.hourCycle === 'h23', h = g('Hours'), v = h24 ? h : h % 12 || 12;
        add('hour', o.hour === '2-digit' || h24 ? two(v) : v);
        if (o.minute) { lit(':'); add('minute', two(g('Minutes'))); }
        if (o.second) { lit(':'); add('second', two(g('Seconds'))); }
        if (!h24) { lit(' '); add('dayPeriod', h < 12 ? 'AM' : 'PM'); }
      } else { if (o.minute) { lit(' '); add('minute', two(g('Minutes'))); } if (o.second) { lit(':'); add('second', two(g('Seconds'))); } }
      if (o.timeZoneName) { lit(' '); const z = -d.getTimezoneOffset() / 60; add('timeZoneName', utc ? 'UTC' : `GMT${z < 0 ? '-' : '+'}${Math.abs(z)}`); }
      return p;
    }
    formatRange(a, b) { return `${this.format(a)} – ${this.format(b)}`; }
    resolvedOptions() { return { locale: 'en-US', calendar: 'gregory', numberingSystem: 'latn', timeZone: this.o.timeZone ?? n.tz, ...this.o }; }
  }
  const plainCompare = (a, b) => { const p = a.toLowerCase(), q = b.toLowerCase(); return p < q ? -1 : p > q ? 1 : a < b ? 1 : a > b ? -1 : 0; };
  class Collator {
    constructor(l, o = {}) {
      const nums = o && o.numeric, loose = o && (o.sensitivity === 'base' || o.sensitivity === 'accent');
      def(this, 'compare', (a, b) => {
        a = String(a); b = String(b);
        if (loose) { a = a.toLowerCase(); b = b.toLowerCase(); }
        if (!nums) return plainCompare(a, b);
        const x = a.match(/\d+|\D+/g) || [], y = b.match(/\d+|\D+/g) || [];
        for (let i = 0; i < Math.min(x.length, y.length); i++) { const p = +x[i], q = +y[i], r = isNaN(p) || isNaN(q) ? plainCompare(x[i], y[i]) : p - q; if (r) return r; }
        return x.length - y.length;
      });
    }
    resolvedOptions() { return { locale: 'en-US' }; }
  }
  class PluralRules { constructor(l, o = {}) { this.o = o; } select(v) { if (this.o.type === 'ordinal') { const a = v % 10, b = v % 100; return a === 1 && b !== 11 ? 'one' : a === 2 && b !== 12 ? 'two' : a === 3 && b !== 13 ? 'few' : 'other'; } return v === 1 ? 'one' : 'other'; } resolvedOptions() { return { locale: 'en-US', pluralCategories: ['one', 'other'] }; } }
  class RelativeTimeFormat {
    constructor(l, o = {}) { this.o = o; }
    format(v, u) {
      u = String(u).replace(/s$/, '');
      if (this.o.numeric === 'auto' && Math.abs(v) <= 1) { if (u === 'day') return ['yesterday', 'today', 'tomorrow'][v + 1]; if (/year|month|week/.test(u)) return ['last ', 'this ', 'next '][v + 1] + u; }
      const a = Math.abs(v), s = `${new NumberFormat().fmt(a)} ${u}${a === 1 ? '' : 's'}`;
      return v < 0 || Object.is(v, -0) ? s + ' ago' : 'in ' + s;
    }
    formatToParts(v, u) { return [{ type: 'literal', value: this.format(v, u) }]; }
    resolvedOptions() { return { locale: 'en-US' }; }
  }
  class ListFormat { constructor(l, o = {}) { this.w = o.type === 'disjunction' ? 'or' : 'and'; } format(l) { l = [...l]; return l.length < 2 ? l.join('') : l.length === 2 ? l.join(` ${this.w} `) : `${l.slice(0, -1).join(', ')}, ${this.w} ${l.at(-1)}`; } }
  class Segmenter { constructor(l, o = {}) { this.g = o.granularity ?? 'grapheme'; } segment(s) { const l = this.g === 'word' ? s.match(/[\p{L}\p{N}_']+|[^\p{L}\p{N}_']/gu) || [] : [...s]; let i = 0; return l.map(x => { const r = { segment: x, index: i, input: s, isWordLike: /[\p{L}\p{N}]/u.test(x) }; i += x.length; return r; }); } }
  class DisplayNames { constructor() { } of(k) { return k; } }
  class Locale { constructor(t) { this.baseName = String(t); [this.language, this.region] = this.baseName.split('-'); } toString() { return this.baseName; } maximize() { return this; } }
  const Intl = { getCanonicalLocales: l => [].concat(l ?? []), supportedValuesOf: () => [], Locale };
  for (const [k, K] of Object.entries({ NumberFormat, DateTimeFormat, Collator, PluralRules, RelativeTimeFormat, ListFormat, Segmenter, DisplayNames })) {
    K.supportedLocalesOf = l => [].concat(l ?? []);
    Intl[k] = new Proxy(K, { apply: (t, _, a) => new K(...a) });   // also without "new"
  }
  def(G, 'Intl', Intl);
  def(Number.prototype, 'toLocaleString', function (l, o) { return new NumberFormat(l, o).fmt(this); });
  const time = { hour: 'numeric', minute: '2-digit', second: '2-digit' }, date = { year: 'numeric', month: 'numeric', day: 'numeric' };
  def(Date.prototype, 'toLocaleDateString', function (l, o) { return isNaN(this) ? 'Invalid Date' : new DateTimeFormat(l, o).format(this); });
  def(Date.prototype, 'toLocaleTimeString', function (l, o) { return isNaN(this) ? 'Invalid Date' : new DateTimeFormat(l, o && (o.hour || o.minute || o.second || o.timeStyle) ? o : { ...time, ...o }).format(this); });
  def(Date.prototype, 'toLocaleString', function (l, o) { return isNaN(this) ? 'Invalid Date' : new DateTimeFormat(l, o && Object.keys(o).some(k => k !== 'timeZone' && k !== 'hour12') ? o : { ...date, ...time, ...o }).format(this); });
  def(String.prototype, 'localeCompare', function (b, l, o) { return new Collator(l, o).compare(this, b); });
}

// ------------------------------------------------------------------ calls from the browser
return {
  // everything above runs before it's known which page this will be
  begin() {
    doc = wrap(n.root());
    performance.timeOrigin = Date.now() - n.now();
    for (const k in performance.timing) performance.timing[k] = Date.now();
  },
  // an event from the user or the page: 1 = default prevented, 2 = propagation stopped
  event(type, id, K, o) {
    const t = id === -2 ? G : wrap(id);
    if (!t) return 0;
    for (const k of ['relatedTarget', 'submitter']) if (o[k] !== undefined) o[k] = wrap(o[k]);
    o.view = G;
    if (K === 'ClipboardEvent') { const d = o.text ?? ''; o.clipboardData = { getData: () => d, setData: (_, t) => { n.copy(t); }, types: ['text/plain'], items: [], files: [] }; }
    const ev = new kinds[K](type, o);
    ev[X].trusted = true;
    event = ev;
    fire(t, ev);
    event = undefined;
    return (ev[X].prevented ? 1 : 0) | (ev[X].stop ? 2 : 0);
  },
  tick, look, answer, report,
  frames: () => frames.length,
  watching: () => sights.size + sizes.size,
  script(id) { current = wrap(id); },
  state(s) {
    state = s;
    send(doc, 'readystatechange');
    if (s === 'interactive') send(doc, 'DOMContentLoaded', { bubbles: true });
    if (s === 'complete') {
      const b = doc.body, h = b && n.ga(b[I], 'onload');
      if (h && !G.onload) try { G.onload = new Function('event', h); } catch (e) { report(e); }
      send(G, 'load');
      send(G, 'pageshow', {}, 'PageTransitionEvent');
    }
  },
  pop(j, old, now) { hState = j == null ? null : JSON.parse(j); send(G, 'popstate', { state: hState }, 'PopStateEvent'); if (old.split('#')[0] === now.split('#')[0] && old !== now) send(G, 'hashchange', { oldURL: old, newURL: now }, 'HashChangeEvent'); },
  hash(old, now) { hState = null; send(G, 'popstate', { state: null }, 'PopStateEvent'); send(G, 'hashchange', { oldURL: old, newURL: now }, 'HashChangeEvent'); },
  resize() { send(G, 'resize', {}, 'UIEvent'); for (const m of mqls) { const v = m.matches; if (v !== m[X]) { m[X] = v; const e = new Event('change'); def(e, 'matches', v); def(e, 'media', m.media); fire(m, e); } } },
  // the user goes elsewhere; with back = true the page may be shown again as it is
  leave(back) {
    send(G, 'pagehide', { persisted: back }, 'PageTransitionEvent');
    aside = true;
    send(doc, 'visibilitychange', { bubbles: true });
    for (const f of flushes) f();
  },
  wake() { aside = false; send(doc, 'visibilitychange', { bubbles: true }); send(G, 'pageshow', { persisted: true }, 'PageTransitionEvent'); },
  reject(p, r) { if (send(G, 'unhandledrejection', { promise: p, reason: r, cancelable: true }, 'PromiseRejectionEvent')) n.log(3, 'Unhandled promise rejection: ' + text(r)); },
  link(s) { try { n.run(s, 'link'); } catch (e) { report(e); } },
};
})
