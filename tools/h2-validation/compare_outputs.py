#!/usr/bin/env python3
"""Exact integer normalization of independently emitted MAT/native pilot outputs."""
import argparse,hashlib,json,re
from pathlib import Path

def canonical(rows):return sorted(tuple(int(v)for v in row)for row in rows)
def mat_rows(text,columns):
    rows=[]
    for line in text.splitlines():
        parts=[x.strip().replace(',','').replace(' ','')for x in line.split('|')]
        if len(parts)==columns and all(re.fullmatch(r'-?\d+',p)for p in parts):rows.append(parts)
    totals=re.findall(r'Total:\s*([\d,]+)\s+entr(?:y|ies)',text)
    if not totals or int(totals[-1].replace(',',''))!=len(rows):raise RuntimeError('MAT row count/truncation mismatch')
    return canonical(rows)
def digest(rows):return hashlib.sha256(json.dumps(rows,separators=(',',':')).encode()).hexdigest()
def main():
    p=argparse.ArgumentParser();p.add_argument('directory',type=Path);a=p.parse_args();out=a.directory;data=json.loads((out/'query-results.json').read_text());checks={}
    for name,value in data.items():
        cols=['address'] if name=='java-null' else ['address','value'];native=canonical([[row[c]for c in cols]for row in value['native']['items']]);mat=mat_rows(value['mat_text'],len(cols));valid=native==mat
        checks[name]={'pass':valid,'rows':len(native),'native_sha256':digest(native),'mat_sha256':digest(mat),'first_rows':native[:4]}
        if not valid:raise RuntimeError(f'{name}: exact projection mismatch')
        if name=='created4' and sorted({row[1]for row in native})!=list(range(1700000025000,1700000025004)):raise RuntimeError('created range lacks intended values')
        if name=='extrema' and {row[1]for row in native}!={-9223372036854775808,9223372036854775807}:raise RuntimeError('long extrema coverage missing')
        if name=='java-null' and not native:raise RuntimeError('no positive nullable Java reference coverage')
    h=json.loads((out/'histograms.json').read_text());summary=json.loads((out/'summary.json').read_text());summary['status']='basic-functional-pass';summary['exact_queries']=checks;summary['ordinary_h2_classes']=len(h['native']);summary['selected_h2_instance_counts']={k:h['native'].get(k)for k in ['org.h2.value.ValueBigint','org.h2.value.ValueVarchar','org.h2.value.ValueNull','org.h2.result.DefaultRow']};summary['limits']=['single functional pilot; command times are diagnostics, not performance ratios','complete payload digest/API graph checks pending; byte-size/root-policy equivalence not claimed'];(out/'summary.json').write_text(json.dumps(summary,indent=2)+'\n');print(json.dumps(summary['exact_queries'],indent=2));print('H2 ordinary classes:',len(h['native']));print(summary['selected_h2_instance_counts'])
if __name__=='__main__':main()
