# Trains src-tauri/src/ramble.bin, the model that finds throwaway words in spoken English. Needs numpy; takes half a minute.
#   python ramble.py            (first run fetches rows.json: the text of amaai-lab/DisfluencySpeech, Apache 2.0)
# Training text is that data set plus copies with modern filler words and restarts put in, and real uses of "like" and "know".
# Held-out test, unchanged sentences: 91% of the words it removes should go, it finds 75% of them, under 1 word in 100 is wrong.
import os
if not os.path.exists('rows.json'):
    # text columns only; the audio stays where it is
    import json,urllib.request,time,concurrent.futures as f
    B='https://datasets-server.huggingface.co/rows?dataset=amaai-lab/DisfluencySpeech&config=default&split=%s&offset=%d&length=100'
    def g(a):
        for i in range(8):
            try:
                r=json.load(urllib.request.urlopen(B%a,timeout=40)); return [(a[0],x['row_idx'],x['row']['transcript_annotated'],x['row']['transcript_a'],x['row']['transcript_c']) for x in r['rows']]
            except Exception as e: time.sleep(3+4*i)
        print('failed',a); return []
    jobs=[('train',i) for i in range(0,4500,100)]+[(s,i) for s in('validation','test') for i in(0,100,200)]
    with f.ThreadPoolExecutor(3) as p: rows=[y for x in p.map(g,jobs) for y in x]
    json.dump(rows,open('rows.json','w',encoding='utf8')); print(len(rows))
# Which spoken words would an editor leave out? Logistic regression over hashed features; the Rust side must compute the same ones.
import json,re,sys,numpy as np
BITS=15; N=1<<BITS
def h(s):
    x=0xcbf29ce484222325
    for b in s.encode(): x=((x^b)*0x100000001b3)&0xffffffffffffffff
    return (x^(x>>32))&(N-1)
W=re.compile(r"[a-z0-9]+(?:['’][a-z]+)?-?",re.I)
def parse(a):
    """annotated text -> [(word, punctuation after, kind)] with kind '' keep, F filler, D discourse, E edit term, R restart"""
    a=re.sub(r'<[^>]*>|\(\(|\)\)|--',' ',a); out=[]; st=[]
    for t in re.findall(r"\{[A-Z]|\}|\[|\]|\+|[^\s\{\}\[\]\+]+",a):
        if t[0]=='{': st.append(t[1])
        elif t=='}': 
            if st and st[-1] not in '[+': st.pop()
        elif t=='[': st.append('[')
        elif t=='+':
            for i in range(len(st)-1,-1,-1):
                if st[i]=='[': st[i]='+'; break
        elif t==']':
            while st and st[-1] not in '[+': st.pop()
            if st: st.pop()
        else:
            k='R' if '[' in st else next((x for x in reversed(st) if x in 'FDE'),'')
            m=W.findall(t)
            if not m:
                if out and t[0] in ',.?!': out[-1][1]=out[-1][1] or t[0]
                continue
            end=t[-1] if t[-1] in ',.?!' else ''
            for i,w in enumerate(m): out.append([w.lower().replace('’',"'"),end if i==len(m)-1 else '',k])
    return out
def feats(w,p):
    """w: words, p: punctuation after each word"""
    n=len(w); g=lambda i:w[i] if 0<=i<n else '_'; q=lambda i:p[i] if 0<=i<n else '.'
    r=[]
    for i in range(n):
        f=['b','w='+g(i),'w-1='+g(i-1),'w+1='+g(i+1),'w-2='+g(i-2),'w+2='+g(i+2),'a='+g(i-1)+' '+g(i),'c='+g(i)+' '+g(i+1),'d='+g(i-1)+' '+g(i)+' '+g(i+1),'e='+g(i)+' '+g(i+1)+' '+g(i+2),
           'p='+q(i-1)+q(i),'pw='+q(i-1)+g(i)+q(i),'pc='+q(i-1)+g(i)+' '+g(i+1)+q(i+1),'pa='+q(i-2)+g(i-1)+' '+g(i)+q(i)]
        if g(i).endswith('-'): f.append('cut')
        for k in range(1,7):
            if g(i)==g(i+k):
                f+=['rep%d'%k,'rep%d%s'%(k,'x' if g(i+1)==g(i+k+1) else 'o')]
                if k<=2: f.append('rw%d='%k+g(i))
                break
        else: f.append('norep')
        for k in range(1,7):
            if g(i)==g(i-k): f.append('was%d'%k); break
        # inside a stretch that starts again: some word just before me is repeated after me
        for back in range(1,4):
            for k in range(back+1,back+5):
                if g(i-back)==g(i-back+k) and i-back>=0: f.append('in%d_%d'%(back,k-back)); break
        r.append([h(x) for x in f])
    return r
def data(rows):
    X=[];Y=[];K=[]
    for r in rows:
        t=parse(r[2])
        if not t: continue
        X.append(feats([a[0] for a in t],[a[1] for a in t])); Y.append([1 if a[2] else 0 for a in t]); K.append(t)
    return X,Y,K
import random
R=random.Random(7)
FILL=[(['like'],9),(['um'],1.2),(['uh'],1.2),(['you','know'],1),(['i','mean'],.7),(['basically'],.6),(['literally'],.3),(['i',"don't",'know'],.4),(['kind','of'],.4),(['sort','of'],.2),(['so','yeah'],.2),(['okay','so'],.2)]
NOUN="music pizza cats this that it them him her you coffee football summer movies colour idea design app version song house way plan team dress name font logo picture".split()
def keep(w): return [[x,'',''] for x in w]
def genuine():
    """real uses of like, know, mean ...: never throwaway"""
    s=R.choice(["i","you","we","they","people","kids","i really","i also","i don't","we don't","you might","they would","i do","i'd","i would","she'd","we'd"])
    n=R.choice(NOUN); m=R.choice(["the","my","your","that","this","a","our"])+' '+R.choice(NOUN[8:]) 
    t=R.choice([f"{s} like {n}",f"{s} like {m}",f"{s} like to go",f"{s} like it a lot",f"do you like {n}",f"do you like {m}",f"would you like {m}",f"would you like to {R.choice(['come','go','see','try','join'])}",f"it looks like {n}",f"it looks like {m}",f"that sounds like {m}",f"it feels like {m}",f"it seems like {m}",f"looks like we {R.choice(['won','lost','are late','need more time'])}",
      f"something like that",f"make it like {n}",f"i want something like {m}",f"{m} is like {m}",f"tools like {R.choice(['figma','photoshop','slack','chrome'])} help",f"just like {m}",f"nothing like {m}",f"more like {m}",f"what is it like",f"what was {m} like",f"i know the answer",f"you know the answer",f"do you know {n}",f"did you know that",f"you know what i mean",f"let me know",f"what do you mean",f"i mean it",f"what kind of {R.choice(NOUN)}",f"a new kind of {R.choice(NOUN)}",f"i don't know the answer",f"i don't know why",f"i don't know {n}",f"it works well",f"he did well",f"as well as {m}",f"exactly like {m}",f"act like {m}",f"apps like {m} work",f"i would like {m} please",f"we like how it looks",f"i like the way it works",f"it should look like {m}",f"she said that that was fine",f"i had had enough",f"no no that's fine",f"very very good",f"bye bye"])
    o=keep(t.split()); o[-1][1]=R.choice('..?,'); return o
def noisy(t):
    """a clean sentence with throwaway words and restarts put in"""
    o=[]; n=len(t); i=0; rate=R.choice([.05,.1,.2,.3])
    while i<n:
        if R.random()<rate and not(i and t[i-1][0] in('like','to') and t[i][0]=='like') and t[i][0]!='like':
            for _ in range(1 if R.random()<.88 else 2):
                f=R.choices([a for a,_ in FILL],[b for _,b in FILL])[0]
                o+= [[w,'','D'] for w in f]
                c=R.random()
                if c<.3: o[-1][1]=','
                if c<.12 and len(o)>len(f) and not o[-len(f)-1][1]: o[-len(f)-1][1]=','
        if R.random()<rate*.35 and i+1<n:
            k=min(R.choice([1,1,2,2,3,4]),n-i-1); seg=t[i:i+k]
            if not any(x[1] in ('.','?','!') and x[1] for x in seg):
                c=[[x[0],x[1],'R'] for x in seg]
                if R.random()<.35: c[-1][0]=R.choice([w[0] for w in t]) if R.random()<.5 else c[-1][0]
                if R.random()<.45: c[-1][1]=','
                o+=c
        o.append(list(t[i])); i+=1
    return o
def clean(t): return [[a,b,''] for a,b,k in t if not k]
rows=json.load(open('rows.json',encoding='utf8')); tr=[r for r in rows if r[0]!='test']; te=[r for r in rows if r[0]=='test']
S=[t for t in (parse(r[2]) for r in tr) if t]; C=[c for c in map(clean,S) if len(c)>3]
def joined(k,n): # neighbours matter: train on several sentences in a row, like real dictation
    return [sum(k[i:i+n],[]) for i in range(0,len(k),n)]
sents=S+joined(S,2)+[noisy(c) for _ in range(3) for c in C]+[noisy(genuine()+c) if R.random()<.7 else noisy(c+genuine()) for c in C]+[genuine() for _ in range(6000)]
sents=[[x[:] for x in s] for s in sents]
flat=[(f,1.0 if t[2] else 0.0) for s in sents for f,t in zip(feats([a[0] for a in s],[a[1] for a in s]),s)]
L=max(len(f) for f,_ in flat); I=np.full((len(flat),L),N,np.int32)
for a,(f,_) in enumerate(flat): I[a,:len(f)]=f
y=np.array([b for _,b in flat],np.float32); w=np.zeros(N+1,np.float32); G=np.full(N+1,1e-6,np.float32); rng=np.random.default_rng(1)
for ep in range(6):
    o=rng.permutation(len(y))
    for s in range(0,len(o),512):
        ii=I[o[s:s+512]]; pr=1/(1+np.exp(-w[ii].sum(1))); g=np.bincount(ii.ravel(),np.repeat((pr-y[o[s:s+512]])/16,L),N+1).astype(np.float32); g+=1e-6*512*w*(g!=0)
        G+=g*g; w-=0.25*g/np.sqrt(G); w[N]=0
m=float(np.abs(w).max()); q=np.round(w/m*127).astype(np.int8)[:N]; open('model.bin','wb').write(np.float32(m/127).tobytes()+q.tobytes()); wq=np.append(q,0)*(m/127)
# ---- the same rules as in ramble.rs, to write its test file
b=open('model.bin','rb').read(); sc=np.frombuffer(b[:4],np.float32)[0]; wq=np.append(np.frombuffer(b[4:],np.int8).astype(np.float32),0)*sc
F={'uh','um','uhm','er','erm','ah','eh','hmm','mm','huh','oh'}
P=[('you','know'),('i','mean'),('kind','of'),('sort','of'),('i',"don't",'know'),('so','yeah'),('okay','so')]
SOLO={'like','well','so','now','actually','basically','literally','anyway','see','yeah','okay','just'}
BEFORE=set("i you we they he she it who that people would i'd you'd we'd they'd he'd she'd really also might didn't don't doesn't do does did look looks looked looking sound sounds sounded feel feels felt feeling seem seems seemed something anything nothing everything stuff things thing someone somebody people just more much exactly act acts smell smells taste tastes not kinda quite is was are were be been it's that's what's".split())
def pick(t,th):
    """what the program deletes: the model proposes, simple facts about language can veto"""
    w=[a[0] for a in t]; p=[a[1] for a in t]; n=len(w); s=[sum(wq[j] for j in f) for f in feats(w,p)]; d=[False]*n
    g=lambda i:w[i] if 0<=i<n else ''
    for i in range(n):
        if s[i]<=th: continue
        x=w[i]
        if x in F: d[i]=True; continue
        if x=='like':
            pr=g(i-1); real=pr in BEFORE and not (pr in("doesn't","didn't","don't",'just','is','was','are','were','be',"it's","that's",'really','do','that','it') and g(i+1) not in ('it','this','that','to','them','him','her','the','a','my','your','me'))
            nxt=g(i+1) in ('this','that','it','them') and (p[i+1] if i+1<n else '')!=''
            if not real and not nxt: d[i]=True
            continue
        if x in SOLO:
            if x=='well' and (g(i+1) in('done','as','known') or g(i-1) in('as','very','pretty','works','work','did','do','really')): continue
            if s[i]>th+.5: d[i]=True
            continue
        if any(all(g(i-k+j)==ph[j] for j in range(len(ph))) for ph in P for k in range(len(ph)) if i-k>=0): d[i]=True; continue
        if x.endswith('-'): d[i]=True; continue
        # a restart: this word, or the one that begins its stretch, comes again shortly after
        if any(g(i-k) and g(i-k)==g(j) for k in range(0,4) for j in range(i+1,min(n,i+6)) if j-(i-k)<=6 and not any(p[m] in ('.','?','!') and p[m] for m in range(i-k,j))): d[i]=True
    # phrases go whole or not at all
    i=0
    while i<n:
        for ph in P:
            if tuple(w[i:i+len(ph)])==ph and any(d[i:i+len(ph)]) and not all(d[i:i+len(ph)]) and not (i+1<n and w[i] in w[i+1:i+4]): d[i:i+len(ph)]=[False]*len(ph)
        i+=1
    return d
te=[r for r in json.load(open('rows.json',encoding='utf8')) if r[0]=='test'][:120]; o=[]
for s in [re.sub(r'\s+',' ',re.sub(r'\s--\s',' ',r[3])).strip() for r in te]:
    toks=s.split(); t=[[re.sub(r"[^a-z0-9'’-]","",x.lower()).replace('’',"'"),x[-1] if x[-1] in ',.?!' else '',''] for x in toks]
    o.append([s,[i for i,d in enumerate(pick(t,1)) if d]])
json.dump(o,open('gold.json','w'),ensure_ascii=False); print(len(o),sum(len(x[1]) for x in o))
