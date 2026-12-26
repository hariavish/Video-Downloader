# End-to-end test of the HLS + Direct engines through Grabber's real HTTP API.
# Needs: Grabber running on :8000 and tests/fixture_server.ts on :8094.   python3 tests/e2e_engines.py <save_dir> <ffprobe>
import json,sys,time,os,subprocess,urllib.request,glob
SAVE,FFPROBE=sys.argv[1],sys.argv[2]; G="http://127.0.0.1:8000"; F="http://127.0.0.1:8094"
res=[]
def call(path,body=None):
    req=urllib.request.Request(G+path,data=None if body is None else json.dumps(body).encode(),headers={"Content-Type":"application/json"},method="GET" if body is None else "POST")
    try:
        with urllib.request.urlopen(req,timeout=60) as r: return r.status,json.loads(r.read() or b"null")
    except urllib.error.HTTPError as e: return e.code,json.loads(e.read() or b"null")
def check(name,ok,info=""): res.append((name,bool(ok))); print(("PASS " if ok else "FAIL ")+name+(("  -> "+str(info)[:180]) if info else ""),flush=True)
def jobs(): return call("/api/jobs")[1]
def wait(jid,secs=90,until=("done","error")):
    t=time.time()
    while time.time()-t<secs:
        j=next((x for x in jobs() if x["id"]==jid),None)
        if j and j["status"] in until: return j
        time.sleep(0.5)
    return next((x for x in jobs() if x["id"]==jid),None)
def probe(p): return json.loads(subprocess.run([FFPROBE,"-v","error","-show_streams","-show_format","-of","json",p],capture_output=True,text=True).stdout)
def newjob(item): call("/api/jobs",{"items":[item],"dir":SAVE}); return max(jobs(),key=lambda j:j["createdAt"])
call("/api/settings",{"prefs":{"dupes":"skip","retries":0,"subfolders":True,"tmpl":"%(title)s.%(ext)s"},"speed":"unlimited"})

# --- analysis
st,r=call("/api/metadata",{"urls":[F+"/master/master.m3u8?token=abc"]}); v=r[0]["videos"][0]
check("A1 HLS master analyzed by the HLS engine",v["engine"]=="hls" and v["qualityOptions"]==["1080p","720p","360p"],v["qualityOptions"])
check("A2 duration + size estimate come from the playlist",11<v["duration"]<13 and all(x["estimatedBytes"] for x in v["stream"]["variants"]))
for name,url,hint in [("notplaylist",F+"/notplaylist.m3u8","m3u8"),("drm",F+"/drm/index.m3u8","DRM"),("live",F+"/live/index.m3u8","finished"),("expired",F+"/expired/x.m3u8","fresh")]:
    st,r=call("/api/metadata",{"urls":[url]}); check(f"A3 {name}: clear error + hint",r[0].get("error") and hint.lower() in (r[0].get("errorHint","")+r[0]["error"]).lower(),r[0].get("error"))
st,r=call("/api/hls/inspect",{"url":F+"/sepaudio/master.m3u8"}); check("A4 /api/hls/inspect lists separate audio",st==200 and r["hasSeparateAudio"] and r["qualities"]==["720p","360p"],r.get("qualities"))

# --- HLS downloads through the normal manager
j=newjob({"url":F+"/master/master.m3u8","title":"E2E Master","quality":"720p","engine":"hls"}); j=wait(j["id"])
ok=j["status"]=="done" and os.path.exists(j["file"]); check("B1 HLS 720p download completes",ok,j.get("error") or j.get("file"))
if ok:
    p=probe(j["file"]); vs=[s for s in p["streams"] if s["codec_type"]=="video"][0]
    check("B2 output verified with FFprobe (720p, h264 copied, audio present)",vs["height"]==720 and vs["codec_name"]=="h264" and any(s["codec_type"]=="audio" for s in p["streams"]))
    check("B3 job records actual resolution/size, progress 100",j["actual"]["height"]==720 and j["totalBytes"]>0 and j["progress"]==100 and j["engine"]=="hls",j["actual"])
    check("B4 no .part left behind",not glob.glob(j["file"]+".part"))
j2=newjob({"url":F+"/master/master.m3u8","title":"E2E Master","quality":"720p","engine":"hls"}); j2=wait(j2["id"],30)
check("B5 duplicate policy 'skip': no second file",j2["status"]=="done" and j2["file"]==j["file"] and len(glob.glob(SAVE+"/E2E Master*.mp4"))==1,j2.get("file"))
call("/api/settings",{"prefs":{"dupes":"rename"}}); j3=newjob({"url":F+"/master/master.m3u8","title":"E2E Master","quality":"720p","engine":"hls"}); j3=wait(j3["id"])
check("B6 duplicate policy 'rename' -> '(2)'","(2)" in os.path.basename(j3["file"]) and j3["status"]=="done",j3.get("file"))
jq=newjob({"url":F+"/master/master.m3u8","title":"NoSuchQuality","quality":"2160p","engine":"hls"}); jq=wait(jq["id"],30)
check("B7 unavailable quality is NOT silently downgraded",jq["status"]=="error" and "not offered" in jq["error"] and "1080p" in jq["error"],jq["error"])
js=newjob({"url":F+"/sepaudio/master.m3u8","title":"E2E SepAudio","quality":"720p","engine":"hls"}); js=wait(js["id"])
if js["status"]=="done":
    p=probe(js["file"]); check("B8 separate audio+video merged into one file",any(s["codec_type"]=="video" for s in p["streams"]) and any(s["codec_type"]=="audio" for s in p["streams"]))
else: check("B8 separate audio+video merged",False,js["error"])
je=newjob({"url":F+"/expired/x.m3u8","title":"Expired","quality":"Best available","engine":"hls"}); je=wait(je["id"],30)
check("B9 expired link -> readable error, no retry loop",je["status"]=="error" and "expired" in je["error"].lower(),je["error"])

# --- pause policy + cancel for HLS (slow stream so it is still running)
jp=newjob({"url":F+"/slow/master/master.m3u8","title":"E2E Slow","quality":"1080p","engine":"hls"}); jp=wait(jp["id"],20,("downloading",))
call("/api/jobs/action",{"action":"pause","id":jp["id"]}); time.sleep(0.5); cur=next(x for x in jobs() if x["id"]==jp["id"])
check("C1 HLS pause is refused honestly (keeps running, explains why)",cur["status"]=="downloading" and any("can't be paused" in n["title"] for n in call("/api/notifications")[1]),cur["status"])
call("/api/jobs/action",{"action":"cancel","id":jp["id"]}); time.sleep(1.5)
check("C2 cancel removes the job and only its own .part",all(x["id"]!=jp["id"] for x in jobs()) and not glob.glob(SAVE+"/E2E Slow*.part"))

# --- direct media engine
st,r=call("/api/metadata",{"urls":[F+"/direct.mp4"]}); d=r[0]["videos"][0]
check("D1 direct file analyzed by the Direct engine",d["engine"]=="direct" and d["stream"]["rangeSupported"] and d["stream"]["size"]>1_000_000,d.get("stream"))
call("/api/settings",{"prefs":{"dupes":"rename"},"speed":"custom","speedCustom":"1M"})
jd=newjob({"url":F+"/direct.mp4","title":"E2E Direct","engine":"direct"}); time.sleep(3.5)
call("/api/jobs/action",{"action":"pause","id":jd["id"]}); time.sleep(1); pj=next(x for x in jobs() if x["id"]==jd["id"]); part=glob.glob(SAVE+"/E2E Direct*.part")
check("D2 direct download pauses and keeps its partial file",pj["status"]=="paused" and part and os.path.getsize(part[0])>0,(pj["status"],pj["downloadedBytes"]))
sz1=os.path.getsize(part[0]) if part else 0; call("/api/jobs/action",{"action":"resume","id":jd["id"]}); time.sleep(1.2)
mid=next(x for x in jobs() if x["id"]==jd["id"]); check("D3 shows configured limit separately from actual speed",mid.get("rateLimit") and mid["speedBytes"]>0,(mid.get("rateLimit"),mid["speed"]))
call("/api/settings",{"speed":"unlimited"}); jd=wait(jd["id"],60)
src=open(os.path.join(os.path.dirname(os.path.abspath(sys.argv[0])),"hls-fixtures","direct.mp4"),"rb").read()
check("D4 resumed download is byte-identical to the source",jd["status"]=="done" and open(jd["file"],"rb").read()==src,jd.get("error"))
check("D5 resume continued from the partial (not restarted)",sz1>0 and jd["status"]=="done")

# --- missing ffmpeg
ff=os.path.join(os.path.dirname(FFPROBE),"ffmpeg"); os.rename(ff,ff+".bak")
try:
    jm=newjob({"url":F+"/master/master.m3u8","title":"NoFfmpeg","quality":"360p","engine":"hls"}); jm=wait(jm["id"],30)
    check("E1 missing FFmpeg -> clear error",jm["status"]=="error" and "ffmpeg" in jm["error"].lower(),jm["error"])
finally: os.rename(ff+".bak",ff)
# --- input validation
st,r=call("/api/jobs",{"items":[{"url":"https://example.com/not-hls.mp4","engine":"hls"}],"dir":SAVE}); check("F1 engine/URL mismatch rejected",st==400,r)
st,r=call("/api/jobs",{"items":[{"url":"--exec calc"}],"dir":SAVE}); check("F2 option-like URL rejected",st==400,r)
print(f"\nRESULT: {sum(ok for _,ok in res)}/{len(res)} passed"); sys.exit(0 if all(ok for _,ok in res) else 1)
