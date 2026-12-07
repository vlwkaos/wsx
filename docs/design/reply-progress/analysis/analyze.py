import json,glob,os,re,sys,collections
H=os.path.expanduser('~')
def says_nothing(t): return t.strip() in ('','-')
def load_turns(projdir):
    turns=[]
    for p in glob.glob(f'{H}/.claude/projects/{projdir}/*.jsonl'):
        cur=None
        for l in open(p):
            try: r=json.loads(l)
            except: continue
            t=r.get('type'); m=r.get('message') or {}
            c=m.get('content')
            if r.get('isSidechain'): continue
            if t=='user':
                txt = c if isinstance(c,str) else ''.join(b.get('text','') for b in c if b.get('type')=='text') if isinstance(c,list) else ''
                if txt.strip() and not (isinstance(c,list) and any(b.get('type')=='tool_result' for b in c)):
                    cur={'start':r.get('timestamp'),'user':txt,'blocks':[],'file':p}; turns.append(cur)
            elif t=='assistant' and cur is not None and isinstance(c,list):
                if r.get('isApiErrorMessage'): continue
                for b in c:
                    if b.get('type')=='text' and b.get('text','').strip(): cur['blocks'].append(('text',b['text'],r['timestamp']))
                    elif b.get('type')=='tool_use': cur['blocks'].append(('tool',b.get('name',''),r['timestamp']))
    return turns
import datetime
def ms(ts): return int(datetime.datetime.fromisoformat(ts.replace('Z','+00:00')).timestamp()*1000)
MARK=re.compile(r'^> message \d+\s*$',re.M)
def short_line(t,n=200): t=t.strip(); return '\n' not in t and len(t)<=n
def rule_A(blocks):
    # blocks: list of ('text',s) / ('tool',) ; text followed later by a tool, no marker -> progress
    out=[];prog=[]
    for i,(k,s) in enumerate(blocks):
        if k!='text': continue
        later_tool=any(b[0]=='tool' for b in blocks[i+1:])
        if later_tool and not MARK.search(s): prog.append(s)
        else: out.append(s)
    if not out and prog: out=[prog.pop()]
    return out,prog
def rule_C(blocks,n=200):
    out=[];prog=[]
    for i,(k,s) in enumerate(blocks):
        if k!='text': continue
        later_tool=any(b[0]=='tool' for b in blocks[i+1:])
        if later_tool and not MARK.search(s) and short_line(s,n): prog.append(s)
        else: out.append(s)
    if not out and prog: out=[prog.pop()]
    return out,prog
def run(chat,projdir,N=200):
    log=[json.loads(l) for l in open(f'{H}/.local/state/wsx/tasks/chats/{chat}/log.jsonl')]
    reps=[x for x in log if x.get('kind')=='reply' and not says_nothing(x['text'])][-N:]
    turns=load_turns(projdir)
    ends=[]
    for t in turns:
        tx=[b for b in t['blocks'] if b[0]=='text']
        if tx: ends.append((ms(tx[-1][2]),t))
    ends.sort(key=lambda e:e[0])
    res=[]
    for r in reps:
        cand=[t for e,t in ends if 0<=r['unix_ms']-e<=60000]
        t=None
        for c in cand:
            last=[b for b in c['blocks'] if b[0]=='text'][-1][1].strip()
            if last[:30] in r['text']: t=c
        res.append((r,t))
    return res
if __name__=='__main__':
    for chat,proj in [('iam-studio','-Users-vlwkaos-ws-iam-studio'),('wsx','-Users-vlwkaos-ws-wsx')]:
        res=run(chat,proj)
        matched=[(r,t) for r,t in res if t]
        print(chat,'replies',len(res),'matched',len(matched))
        multi=0;chA=0;chC=0
        for r,t in matched:
            bl=[(b[0],b[1]) for b in t['blocks']]
            texts=[b for b in bl if b[0]=='text']
            if len(texts)>1: multi+=1
            a,pa=rule_A(bl); c,pc=rule_C(bl)
            if pa: chA+=1
            if pc: chC+=1
        print(' multi-block',multi,'A changes',chA,'C changes',chC)
