# pack.py out.bin : turns the EasyList family into one compact file that is searched where it lies
import glob,re,struct,sys,collections
M=(1<<64)-1
def h64(s):
    h=0xcbf29ce484222325
    for c in s.encode(): h=((h^c)*0x100000001b3)&M
    h^=h>>32; h=(h*0x9E3779B97F4A7C15)&M
    return h^(h>>29)
def h32(s): return h64(s)&0xffffffff
def h48(s): return h64(s)&0xffffffffffff
def h40(s): return h64(s)&0xffffffffff
skip=('popup','_abp','ABP','uBO','README','resourcereplacement','emailtrackers')
files=[f for d in ('el/easylist','el/easyprivacy','it/easylistitaly','el/easylist_cookie') for f in sorted(glob.glob(d+'/*.txt')) if not any(s in f for s in skip)]
T={'script':1,'image':2,'stylesheet':4,'xmlhttprequest':8,'xhr':8,'font':16,'subdocument':32,'frame':32,'other':64,'media':64,'ping':64,'object':64,'websocket':64,'beacon':64}
ALL=127
hosts={}; rules=[]; gen=set(); keyed=collections.defaultdict(list); sites=collections.defaultdict(lambda: collections.OrderedDict()); always=[]
st=collections.Counter()
def domains(s):
    yes,no=[],[]
    for d in s.split(','):
        d=d.strip().lower()
        if not d: continue
        (no if d[0]=='~' else yes).append(d.lstrip('~'))
    return yes,no
def norm(sel):
    if re.search(r':(has-text|matches-|upward|xpath|remove|style|min-text|watch|nth-ancestor|contains|-abp)',sel) or '\\' in sel and not re.fullmatch(r'(\\.|[^\\])*',sel): return None
    return sel.strip()
for f in files:
    for l in open(f,encoding='utf8'):
        l=l.strip()
        if not l or l[0] in '![': continue
        m=re.search(r'#(@|\?|\$|@\?|@\$|%|@%)?#',l)
        if m and not (l.startswith('/') and l.count('/')>1 and '##' not in l) and ' ' not in l[:m.start()]:
            k=m.group(1) or ''; sel=l[m.end():]
            if k not in ('','@') or sel.startswith('+js') or sel.startswith('^'): st['hide: kind left out']+=1; continue
            sel=norm(sel)
            if not sel: st['hide: selector left out']+=1; continue
            yes,no=domains(l[:m.start()])
            if k=='@':
                for d in yes: sites[d]['-'+sel]=1
                st['hide: exception']+=1; continue
            for d in no: sites[d]['-'+sel]=1
            if yes:
                for d in yes: sites[d]['+'+sel]=1
                st['hide: on one site']+=1; continue
            if re.fullmatch(r'[.#][^\s.#:\[\]>+~,\\()*"]+',sel): gen.add(sel); st['hide: everywhere']+=1; continue
            a=re.sub(r'\[[^\]]*\]|:not\([^)]*\)','',sel).strip()
            if not re.search(r'[\s>+~,]',a):
                kk=re.search(r'[#.][^\s.#:\[\]>+~,\\()*"]+',a)
                if kk: keyed[kk.group(0)].append(sel); st['hide: with a key']+=1; continue
                if re.fullmatch(r'[a-z0-9]+(-[a-z0-9]+)+',a): keyed[a].append(sel); st['hide: own tag']+=1; continue
            st['hide: too complex']+=1; continue
        ex=l.startswith('@@'); p=l[2:] if ex else l
        if p.startswith('/') and p.endswith('/') and re.search(r'[\\\[\]()^$|]',p): st['net: regex left out']+=1; continue
        o=''; i=p.rfind('$')
        if i>=0 and re.fullmatch(r'~?[a-zA-Z0-9-]+(=[^,]*)?(,~?[a-zA-Z0-9-]+(=[^,]*)?)*',p[i+1:]): o=p[i+1:]; p=p[:i]
        types=0; nott=0; fl=0; doms=[]; bad=False; special=set()
        for x in filter(None,o.split(',')):
            n=x.lstrip('~'); neg=x[0]=='~'; key=n.split('=')[0]
            if key in ('third-party','3p'): fl|=16 if neg else 8
            elif key in ('first-party','1p'): fl|=8 if neg else 16
            elif key in T:
                if neg: nott|=T[key]
                else: types|=T[key]
            elif key=='domain':
                for d in n.split('=',1)[1].split('|'):
                    doms.append((h32(d.lstrip('~').lower())&~1&0xffffffff)|(d[0]=='~'))
            elif key in ('document','doc','popup','elemhide','generichide','ehide','ghide','genericblock'): special.add((key,neg))
            elif key in ('important','match-case','all'): pass
            else: bad=True
        if bad: st['net: option left out']+=1; continue
        names={k for k,neg in special if not neg}
        if ex and names&{'generichide','ghide','elemhide','ehide','document','doc'}:
            m2=re.fullmatch(r'\|\|([a-z0-9.*-]+)\^?',p.lower())
            pl=[m2.group(1)] if m2 else []
            for d in pl: sites[d]['E' if names&{'elemhide','ehide'} else 'G' if names&{'generichide','ghide'} else 'A']=1
            st['net: whole site rule' if pl else 'net: page rule left out']+=1
            if not types: continue
        if names and not types: st['net: only for windows']+=1; continue
        t=(types or ALL)&~nott
        if not t: continue
        p=p.lower()
        m2=re.fullmatch(r'\|\|([a-z0-9._-]+)\^',p)
        if m2 and not ex and not doms and t==ALL and not fl&16:
            hosts[m2.group(1)]=min(hosts.get(m2.group(1),1),1 if fl&8 else 0); st['net: whole host']+=1; continue
        if p.startswith('||'): fl|=1; p=p[2:]
        elif p.startswith('|'): fl|=2; p=p[1:]
        if p.endswith('|'): fl|=4; p=p[:-1]
        if not fl&1 or p.startswith('*'): p2=p.lstrip('*'); fl&=~3 if p2!=p else ~0; p=p2
        if not fl&4: p=p.rstrip('*')
        if not p or len(p.encode())>255: st['net: odd length left out']+=1; continue
        if ex: fl|=64
        rules.append((p,fl,t,doms)); st['net: pattern']+=1
# some more: chat bubbles, consent windows and social buttons, which cost an old computer a lot of time
for w in open('extra.txt').read().split():
    hosts.setdefault(w,1)
# a host whose parent is blocked anyway isn't needed
for d in list(hosts):
    q=d
    while '.' in q:
        q=q.split('.',1)[1]
        if q in hosts and hosts[q]<=hosts[d]: del hosts[d]; st['net: host covered by its parent']+=1; break
# the rarest whole word of each pattern
def words(p,fl):
    out=[]
    for m in re.finditer(r'[a-z0-9%]+',p):
        a,b=m.span()
        if a==0 and not fl&3 or a>0 and p[a-1]=='*': continue
        if b==len(p) and not fl&4 or b<len(p) and p[b]=='*': continue
        out.append(m.group(0))
    return out
cnt=collections.Counter(w for p,fl,_,_ in rules for w in set(words(p,fl)))
for w in 'com net org www http https js html php images static cdn script scripts css assets img src api v1 v2 min index common content'.split(): cnt[w]+=2000
buckets=collections.defaultdict(list)
for r in rules:
    w=words(r[0],r[1]); k=min(w,key=lambda w:(cnt[w],-len(w))) if w else ''
    if not w: st['net: tried for every address']+=1
    buckets[k].append(r)
blob=bytearray(); index=[]
for k,l in buckets.items():
    index.append((h32(k) if k else 0,len(blob))); blob+=struct.pack('<H',len(l))
    for p,fl,t,doms in l:
        if doms: fl|=32
        b=p.encode(); blob+=struct.pack('<BBB',fl,t,len(b))+b
        if doms: blob+=struct.pack('<H',len(doms))+b''.join(struct.pack('<I',d) for d in sorted(doms))
assert len({i[0] for i in index})==len(index)
S0=b''.join(h.to_bytes(5,'big')+bytes([f]) for h,f in sorted((h40(d),f) for d,f in hosts.items()))
S1=b''.join(struct.pack('<II',*i) for i in sorted(index))
S3=b''.join(h.to_bytes(6,'big') for h in sorted(h48(s) for s in gen))
kb=bytearray(); ki=[]
for k,l in keyed.items():
    ki.append((h32(k),len(kb))); kb.append(len(l))
    for s in l: b=s.encode(); kb+=struct.pack('<H',len(b))+b
S4=b''.join(struct.pack('<II',*i) for i in sorted(ki))
strs={}; sb=bytearray(); si=[]; sr=bytearray()
for d,l in sites.items():
    si.append((h32(d),len(sr))); sr+=struct.pack('<H',len(l))
    for s in l:
        if s not in strs: strs[s]=len(sb); b=s.encode(); sb+=struct.pack('<H',len(b))+b
        sr+=struct.pack('<I',strs[s])
assert len({i[0] for i in si})==len(si)
S6=b''.join(struct.pack('<II',*i) for i in sorted(si))
secs=[S0,S1,bytes(blob),S3,S4,bytes(kb),S6,bytes(sr),bytes(sb)]
head=b'MEHADS1\0'+struct.pack('<9I',*[len(s) for s in secs])
open(sys.argv[1],'wb').write(head+b''.join(secs))
for k,v in sorted(st.items()): print(f'{v:7} {k}')
print('sizes',[len(s) for s in secs],'hosts',len(hosts),'buckets',len(index),'biggest',sorted(((len(l),k) for k,l in buckets.items()),reverse=True)[:6],'sites',len(si))
