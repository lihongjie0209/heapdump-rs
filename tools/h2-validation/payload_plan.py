#!/usr/bin/env python3
"""Prepare/normalize a complete H2 payload proof; never launches external commands."""
import argparse,hashlib,json,re
MASK=(1<<64)-1
ALPHABET='ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_'
SEED=0x5eed20261212

def expected_payload(row):
    def mix(z):
        z=((z^(z>>30))*0xbf58476d1ce4e5b9)&MASK
        z=((z^(z>>27))*0x94d049bb133111eb)&MASK
        return z^(z>>31)
    chars=list('p'+f'{row:016x}');state=SEED^row
    while len(chars)<4096:
        state=(state+0x9e3779b97f4a7c15)&MASK;word=mix(state)
        for _ in range(10):
            if len(chars)==4096:break
            chars.append(ALPHABET[word&63]);word>>=6
    return ''.join(chars).encode('ascii')

def array_query(address,count=4096):
    if not 0<address<=MASK:raise ValueError('expected original nonzero u64 HPROF address')
    query='SELECT '+', '.join(f'a[{i}] AS b{i}'for i in range(count))+f' FROM OBJECTS 0x{address:x} a'
    if len(('-command=oql "'+query+'"').encode())>=120000:raise ValueError('single MAT argv exceeds conservative 120k byte guard')
    return query

def mat_bytes(text,count=4096):
    rows=[];header=False
    for line in text.splitlines():
        parts=[x.strip()for x in line.split('|')]
        if parts==[f'b{i}'for i in range(count)]:header=True
        if len(parts)==count and all(re.fullmatch(r'-?\d+',p)for p in parts):rows.append([int(p)for p in parts])
    total=re.findall(r'Total:\s*([\d,]+)\s+entr(?:y|ies)',text)
    if not header or len(rows)!=1 or not total or int(total[-1].replace(',',''))!=1:raise ValueError('expected complete ordered columns and exactly one MAT data row')
    if any(not -128<=v<=127 for v in rows[0]):raise ValueError('MAT primitive byte outside signed i8')
    return bytes(v&255 for v in rows[0])

def native_bytes(pages,count=4096):
    values=[]
    for page in pages:
        if int(page['total'])!=count:raise ValueError('native array length mismatch')
        for item in page['items']:
            if int(item['index'])!=len(values) or item['type_name']!='byte':raise ValueError('missing/duplicate/out-of-order native byte')
            value=int(item['value'])
            if not -128<=value<=127:raise ValueError('native byte outside signed i8')
            values.append(value&255)
    if len(values)!=count:raise ValueError('incomplete native array')
    return bytes(values)

def plan(address,row=42):
    payload=expected_payload(row);query=array_query(address)
    return {'status':'prepared-not-executed','sample_business_row':row,'payload_bytes':4096,
        'python_expected_sha256':hashlib.sha256(payload).hexdigest(),
        'locator_oql':"SELECT v.@objectAddress AS varchar_address, v.value.@objectAddress AS string_address, v.value.value.@objectAddress AS array_address, v.value.coder AS coder FROM org.h2.value.ValueVarchar v WHERE toString(v.value) LIKE 'p"+f'{row:016x}'+".*'",
        'mat_array_oql':query,'mat_single_argument_bytes':len(('-command=oql "'+query+'"').encode()),
        'native_array_page_options':[['--id',str(address),'--start',str(start),'--limit',str(min(1000,4096-start))]for start in range(0,4096,1000)],
        'required_assertions':['Java H2PayloadOracle actual frozen generator method agrees with Python SHA','locator coder=0; exact primitive byte array length4096','native String.value references same raw array address','MAT and native complete4096 byte SHA both agree with Java oracle','native original source pathname remains absent during every read','neither API reports truncation/unsupported/budget as success']}

def self_test():
    payload=expected_payload(42);assert len(payload)==4096 and payload.startswith(b'p000000000000002a') and all(32<=v<127 for v in payload)
    assert payload!=expected_payload(43) and payload==expected_payload(42)
    assert mat_bytes('b0 | b1\n---\n-1 | 127\nTotal: 1 entry |\n',2)==b'\xff\x7f'
    sample=plan(MASK);assert len(sample['native_array_page_options'])==5
    print(json.dumps({k:sample[k]for k in ['status','sample_business_row','payload_bytes','python_expected_sha256','mat_single_argument_bytes']},indent=2))
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--self-test',action='store_true');p.add_argument('--array-address',type=lambda v:int(v,0));p.add_argument('--row',type=int,default=42);a=p.parse_args()
    if a.self_test:self_test()
    elif a.array_address is not None:print(json.dumps(plan(a.array_address,a.row),indent=2))
    else:p.error('provide --self-test or --array-address; this tool never executes the plan')
