#!/usr/bin/env python3
"""Sequential first-import and histogram benchmark."""
from common import *
subprocess.run(['javac','-d',WORK,ROOT/'tools/validation/ScaleFixture.java'],check=True)
for label,n in [('small',None),('medium',200000),('large',1000000)]:
    dump=WORK/f'{label}.hprof'
    if not dump.exists():
        if n: b.measured(['java','-Xmx2g','-XX:ActiveProcessorCount=2','-cp',WORK,'ScaleFixture',str(n),dump],E/f'generate-{label}',300,env)
        else: shutil.copyfile('/tmp/heap-parser-java.tCqqIO/fixture.hprof',dump)
    out=WORK/label
    if not out.exists():
        p=subprocess.run([sys.executable,ROOT/'tools/benchmark/run_baseline.py','--dump',dump,'--mat-home',MAT,'--heapdump-bin',BIN,'--output',out,'--repetitions','5','--xmx','2g','--class-prefix','ScaleFixture' if n else 'DumpFixture'],capture_output=True,text=True)
        (E/f'{label}-driver.log').write_text(p.stdout+p.stderr)
    for f in out.iterdir():
        if f.is_file() and f.suffix in ['.json','.log','.txt']: shutil.copyfile(f,E/f'{label}-{f.name}')
    print(label,'done',flush=True)
