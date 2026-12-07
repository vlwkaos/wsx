import sys; sys.path.insert(0,__import__('os').path.dirname(__file__))
from analyze import *
def norm(s): return re.sub(r'\s+',' ',s).strip().rstrip('…').rstrip('.').strip()
def R2(log,i):
    r=log[i]; seen=[]
    j=i-1
    while j>=0 and log[j].get('kind')!='reply':
        if log[j].get('kind')=='agent': seen.append(norm(log[j]['text']))
        j-=1
    seen=[a for a in seen if len(a)>8]            # newest first
    m=re.match(r'((?:> [^\n]*\n)+\n?)',r['text']); body=r['text'][m.end():] if m else r['text']
    paras=body.split('\n\n')
    def at(p):
        n=norm(p)
        for k,a in enumerate(seen):
            if n and (n.startswith(a) or a.startswith(n)): return k
        return None
    hit=[at(p) for p in paras]
    if all(h is None for h in hit): return []
    final=min(h for h in hit if h is not None)    # newest matching event = the final block's own line
    out=[]
    for p,h in zip(paras,hit):
        if h==final: return out          # the reply's own first line: the cut ends here
        if h is None or not short_line(p): return []   # an unmatched or answer-shaped paragraph: no cut
        out.append(p)
    return []
tot=ok=fp=miss=0; chg=0; diffs=[]
for chat,proj in [('iam-studio','-Users-vlwkaos-ws-iam-studio'),('wsx','-Users-vlwkaos-ws-wsx')]:
    log=[json.loads(l) for l in open(f'{H}/.local/state/wsx/tasks/chats/{chat}/log.jsonl')]
    idx=[i for i,x in enumerate(log) if x.get('kind')=='reply' and not says_nothing(x['text'])]
    last=idx[-200:]
    tm={r['id']:t for r,t in run(chat,proj)}
    nchg=0
    for i in last:
        d=R2(log,i); nchg+=bool(d)
        t=tm.get(log[i]['id'])
        if not t: continue
        tot+=1
        truth=[s.strip() for s in rule_C([(b[0],b[1]) for b in t['blocks']])[1]]
        got=[norm(x) for x in d]
        if [norm(x) for x in truth]==got: ok+=1
        else: diffs.append((chat,log[i]['id'],[x[:50] for x in truth],[x[:50] for x in d]))
    print(chat,'last 200: R2 changes',nchg)
print('matched',tot,'exact',ok,'diff',len(diffs))
for d in diffs: print(d)
