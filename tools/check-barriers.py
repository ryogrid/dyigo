#!/usr/bin/env python3
"""Do functions marked //go:nowritebarrier(rec) reach a write barrier? The collector relies on it that they do not:
a barrier while the buffer of the barriers is flushed is a crash, seen in 1 of 140 runs of a program. The
oracle's compiler checks the same in ssagen/nowb.go.

usage: target/debug/dyigo emit-llvm [-O0] prog.go | tools/check-barriers.py
Paths through functions that end the program are left out, since barriers are discarded then."""
import re,glob,sys,os
os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)),'..'))
marks={}; yes=set()
files=glob.glob('reference/go/src/runtime/*.go')+glob.glob('overlay/runtime/*.go')
for f in files:
    if f.endswith('_test.go'): continue
    pr=[]
    for l in open(f):
        if l.startswith('//go:'): pr.append(l.split()[0][5:])
        elif l.startswith('func '):
            m=re.match(r'func (?:\((?:\w+ )?(\*?)(\w+)(?:\[[^\]]*\])?\) )?(\w+)',l)
            n=('runtime.'+(f'(*{m[2]}).' if m[1] else f'{m[2]}.')+m[3]) if m[2] else 'runtime.'+m[3]
            if 'nowritebarrierrec' in pr: marks[n]=2
            elif 'nowritebarrier' in pr: marks[n]=1
            if 'yeswritebarrierrec' in pr: yes.add(n)
            pr=[]
        elif not l.startswith('//'): pr=[]
stop=('runtime.throw','runtime.fatal','runtime.gopanic','runtime.printpanics','runtime.fatalthrow','runtime.fatalpanic','runtime.panic','runtime.goPanic','runtime.dopanic','runtime.printanycustomtype','runtime.gcDumpObject','runtime.(*mspan).reportZombies','runtime.printPreFatal','runtime.traceback','runtime.print')
calls={}; wb={}; cur=None
for l in sys.stdin:
    if l.startswith('define '):
        m=re.search(r'@("[^"]+"|[^\s(]+)\(',l); cur=m[1].strip('"'); calls[cur]=set(); wb[cur]=0
    elif l.startswith('}'): cur=None
    elif cur:
        if re.search(r'@rt_gcwb[12]\(|@"?runtime\.wb(Move|Zero)"?\(',l) and 'call' in l: wb[cur]+=1
        else:
            for m in re.finditer(r'@("runtime[^"]*"|runtime[\w.$]+)',l): calls[cur].add(m[1].strip('"'))
bad={}
for root,k in marks.items():
    if root not in calls: continue
    seen={root:None}; q=[root]
    while q:
        f=q.pop(0)
        if wb.get(f) and not(f in yes): bad.setdefault(f,[]).append(root) 
        if k==1: continue
        for c in calls.get(f,()):
            if c in calls and not c.startswith(stop) and c not in seen and c not in yes and not c.startswith('runtime.gcAssist'): seen[c]=f; q.append(c)
    for f in seen:
        if wb.get(f) and len(bad.get(f,[]))==1 and bad[f][0]==root:
            p=[f]
            while seen[p[-1]]: p.append(seen[p[-1]])
            print(wb[f],'barriers:',' <- '.join(p))
print(len([r for r in marks if r in calls]),'marked functions present,',len(bad),'with barriers')
sys.exit(1 if bad or len(calls)<100 else 0)
