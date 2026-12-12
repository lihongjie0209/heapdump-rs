"""Authorized lightweight synthetic lease80 test; no native process or data hashing."""
import json,os,signal,subprocess,sys,time
from pathlib import Path
sys.path.insert(0,'/root/heapdump-rs-validation/20261212/tools/remote-validation')
from lease_receiver import ROOT,valid_lease
window='budget-lease-check-20261212-04'
receiver='/root/heapdump-rs-validation/20261212/tools/remote-validation/lease_receiver.py'
threshold=80*1024**3
results=[]
for mode in ['expire','stop']:
 name=window+'-'+mode
 if (ROOT/name).exists():raise RuntimeError('fresh window required')
 payload=dict(window=name,status='ok',drive='D',free_bytes=threshold+1,threshold=threshold,observed_utc=time.strftime('%Y-%m-%dT%H:%M:%SZ',time.gmtime()))
 subprocess.run(['/usr/bin/python3',receiver,'--window',name],input=json.dumps(payload),text=True,check=True,capture_output=True)
 path=ROOT/name/'state.json';state=json.loads(path.read_text())
 assert not valid_lease(state,name),'default160 unexpectedly accepted80'
 assert valid_lease(state,name,expected_threshold=threshold),'explicit80 rejected'
 child=subprocess.Popen(['/usr/bin/sleep','120'],start_new_session=True);started=time.monotonic()
 try:
  if mode=='stop':
   payload['status']='stop'
   subprocess.run(['/usr/bin/python3',receiver,'--window',name],input=json.dumps(payload),text=True,check=True,capture_output=True)
  while valid_lease(json.loads(path.read_text()),name,expected_threshold=threshold):
   if time.monotonic()-started>35:raise RuntimeError('lease did not expire')
   time.sleep(0.5)
 finally:
  os.killpg(child.pid,signal.SIGTERM)
  try:child.wait(timeout=5)
  except subprocess.TimeoutExpired:os.killpg(child.pid,signal.SIGKILL);child.wait()
 result=dict(mode=mode,window=name,simulated_disk_bytes=True,default160_rejected=True,explicit80_accepted=True,pid=child.pid,pgid=child.pid,exit_code=child.returncode,elapsed_seconds=time.monotonic()-started,final_state=json.loads(path.read_text()))
 assert child.returncode==-15
 (ROOT/name/'test-result.json').write_text(json.dumps(result,indent=2)+'\n');results.append(result)
print(json.dumps(results,indent=2))
