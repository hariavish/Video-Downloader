# API validation + security checks against a running Grabber (port 8000).  python3 tests/api_security.py <save_dir>
import json,sys,os,urllib.request
SAVE=sys.argv[1]; G="http://127.0.0.1:8000"; res=[]
def call(path,body=None,headers=None,raw=False):
    req=urllib.request.Request(G+path,data=None if body is None else json.dumps(body).encode(),headers={"Content-Type":"application/json",**(headers or {})},method="GET" if body is None else "POST")
    try:
        with urllib.request.urlopen(req,timeout=20) as r: return r.status,(r.read() if raw else json.loads(r.read() or b"null")),dict(r.headers)
    except urllib.error.HTTPError as e: return e.code,(e.read() if raw else (json.loads(e.read() or b"null") if e.headers.get("content-type","").startswith("application/json") else None)),dict(e.headers)
def check(n,ok,i=""): res.append(ok); print(("PASS " if ok else "FAIL ")+n+(("  -> "+str(i)[:140]) if i else ""),flush=True)
os.makedirs(SAVE,exist_ok=True); os.makedirs(SAVE+"-other",exist_ok=True)
open(SAVE+"/clip.mp4","wb").write(os.urandom(3_000_000)); open(SAVE+"-other/secret.mp4","wb").write(b"x"*500)
st,b,_=call("/api/jobs",{"items":"nope"}); check("jobs: items must be an array",st==400,b)
st,b,_=call("/api/jobs",{"items":[{"url":"--exec calc"}]}); check("jobs: option-like URL rejected",st==400,b)
st,b,_=call("/api/jobs",{"items":[{"url":"javascript:alert(1)"}]}); check("jobs: non-http URL rejected",st==400,b)
st,b,_=call("/api/jobs",{"items":[{"url":"https://example.com/a.mp4","engine":"hls"}]}); check("jobs: engine/URL mismatch rejected",st==400,b)
st,b,_=call("/api/metadata",{"urls":["notaurl"]}); check("metadata: junk URL gives a readable message (no TypeError)",st==200 and "TypeError" not in json.dumps(b),b[0].get("error"))
st,b,_=call("/api/settings",{"speed":"bogus"}); check("settings: invalid speed mode rejected",st>=400,b)
call("/api/settings",{"prefs":{"parallel":"99","timeout":"-5","retries":"abc","nDone":"false"}}); p=call("/api/settings")[1]["prefs"]
check("settings: values clamped / coerced",p["parallel"]==6 and p["timeout"]==5 and p["retries"]==3 and p["nDone"] is False,{k:p[k] for k in ["parallel","timeout","retries","nDone"]})
f="/api/media?file="+SAVE+"/clip.mp4"
st,b,h=call(f,raw=True); check("media: full file served",st==200 and len(b)==3_000_000)
st,b,h=call(f,headers={"Range":"bytes=0-"},raw=True); check("media: 'bytes=0-' streams in chunks (206)",st==206 and len(b)==3_000_000)
st,b,h=call(f,headers={"Range":"bytes=1000-1999"},raw=True); check("media: byte range",st==206 and len(b)==1000)
st,b,h=call(f,headers={"Range":"bytes=-500"},raw=True); check("media: suffix range (last 500 bytes)",st==206 and len(b)==500 and h.get("Content-Range","").startswith("bytes 2999500-2999999/"),h.get("Content-Range"))
st,b,h=call(f,headers={"Range":"bytes=99999999-"},raw=True); check("media: unsatisfiable range -> 416",st==416)
st,b,h=call("/api/media?file="+SAVE+"-other/secret.mp4",raw=True); check("media: sibling folder 'Grabber-other' blocked",st in (403,404),st)
st,b,h=call("/api/media?file="+SAVE+"/../../.ssh/id_rsa",raw=True); check("media: path traversal blocked",st in (403,404),st)
st,b,_=call("/api/open",{"file":"/bin/ls","mode":"file"}); check("open: arbitrary program refused",st==403,b)
st,b,_=call("/api/open",{"file":SAVE+"/clip.mp4","mode":"folder"}); check("open: media inside download folder allowed",st==200,b)
st,b,_=call("/api/library/scan?dir=/etc"); check("library scan: folder outside downloads refused",st==403,b)
st,b,_=call("/api/library/scan?dir="+SAVE); check("library scan: download folder lists real files",st==200 and any(x["name"]=="clip" for x in b),[x["name"] for x in b][:3])
st,b,_=call("/api/storage"); check("storage: free space detected",st==200 and b.get("supported") and b["freeBytes"]>0 and b["totalBytes"]>0,{k:b.get(k) for k in ["freeBytes","totalBytes","driveLabel"]})
st,b,_=call("/api/jobs",{"items":[{"url":"https://example.com/v.mp4","engine":"direct"}]}); check("jobs: valid direct item accepted",st==200,b)
st,b,h=call("/api/settings",{"dir":"/x"},headers={"Origin":"http://evil.example"}); check("CSRF: foreign Origin refused",st==403,st)
print(f"\nRESULT: {sum(res)}/{len(res)} passed"); sys.exit(0 if all(res) else 1)
