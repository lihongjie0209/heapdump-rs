#!/usr/bin/env python3
"""Render measured results; no invented missing measurements."""
import json
from pathlib import Path
from bench import ROOT


def load(name):
    return json.loads((ROOT/'results'/name).read_text())


def main():
    env=load('environment.json')
    sizes=sorted(int(p.name.split('-')[0]) for p in (ROOT/'results').glob('*-duckdb-import.json')
                 if int(p.name.split('-')[0])>=10000)
    lines=['# 存储引擎实测结果','',
        f"环境：{env['platform']}；Python {env['python'].split()[0]}；DuckDB {env['versions']['duckdb']}；LadybugDB {env['versions']['real_ladybug']}。",
        '每引擎 4 线程，DuckDB memory_limit=1GB，LadybugDB buffer pool=1GiB；这不是总 RSS 硬限。测试机共享 WSL，OS 页缓存未清空。详细方法和语义边界见 [MODEL.md](../MODEL.md)。','',
        '## 导入和存储','',
        '导入包含建表、批量导入、索引、checkpoint，不包含生成 CSV 和引擎首次打开。磁盘只统计持久数据库；不含输入 CSV、原始 HPROF 和临时导出。MiB=2²⁰ 字节。','',
        '| 对象数 | 引用数 | 引擎 | 导入 s | 数据库 MiB | 导入峰值 RSS MiB | 查询阶段峰值 RSS MiB |',
        '| ---: | ---: | --- | ---: | ---: | ---: | ---: |']
    for n in sizes:
        for engine in ['duckdb','ladybug']:
            a=load(f'{n}-{engine}-import.json')
            q=load(f'{n}-{engine}-query.json')
            lines.append(f"| {n:,} | {a['edges']:,} | {engine} | {a['import_s']:.3f} | {a['db_bytes']/2**20:.2f} | {a['peak_rss_bytes']/2**20:.2f} | {q['_process']['peak_rss_bytes']/2**20:.2f} |")
    metrics={
        'histogram':'类直方图', 'histogram_class_join':'直方图 + 类信息关联',
        'object_lookup_9':'9 次对象查询（合计）','class_page':'按类前 100 个对象',
        'outgoing_9':'9 次完整出边查询（合计）','incoming_9':'9 次完整入边查询（合计）',
        'incoming_hub_page100':'hub 入边前 100 条','array_page100':'数组元素前 100 条',
        'reach4_batched_bfs':'4 跳可达性：批量 BFS', 'reach4_native':'4 跳可达性：原生查询',
        'gc_root_chain_bfs':'128 跳强引用路径：应用 BFS',
        'gc_root_chain_native':'128 跳强引用路径：原生查询',
        'gc_root_unreachable_bfs':'不可达循环：应用 BFS',
        'all_strong_reachable_native':'全部强引用可达对象：原生查询',
        'graph_export':'所有引用批量导出 CSV',
    }
    for n in sizes:
        lines += ['',f'## {n:,} 对象查询','',
            '常规项为后续轮次中位数，括号为首轮，单位 ms。仅一次的操作显示单次耗时。耗时含 Python 驱动、结果取回及指定排序；完整入边会取回高入度 hub 的大量记录。','',
            '| 操作 | DuckDB ms | LadybugDB ms |','| --- | ---: | ---: |']
        qs={engine:load(f'{n}-{engine}-query.json') for engine in ['duckdb','ladybug']}
        for key,label in metrics.items():
            cells=[]
            for engine in qs:
                r=qs[engine].get(key)
                if r is None:
                    cells.append('未测')
                elif r['status']!='pass':
                    cells.append(r['status']+': '+r.get('error','').replace('|','/'))
                elif len(r['samples_ms'])==1:
                    cells.append(f"{r['first_ms']:.2f}（单次）")
                else:
                    cells.append(f"{r['warm_median_ms']:.2f}（{r['first_ms']:.2f}）")
            lines.append('| '+label+' | '+' | '.join(cells)+' |')
    counts={}
    for engine in ['duckdb','ladybug']:
        status={}
        for n in sizes:
            for key,r in load(f'{n}-{engine}-query.json').items():
                if key!='_process':
                    status[r['status']]=status.get(r['status'],0)+1
        counts[engine]=status
    lines += ['', '## 校验状态','',f'大图操作状态汇总：`{json.dumps(counts,ensure_ascii=False)}`。',
        '每个 pass 都有独立输入期望值或导出校验；timeout 没有被计入 pass。这里的计数是操作组数量，不是对象数量。',
        '小图语义校验见 [semantic-validation.json](semantic-validation.json)：两引擎均校验多 root、共享子图、循环、强弱边、多重边、UINT64 地址、文本、回滚、只读重开，以及计算结果写入后读取。',
        '', '## 如何解读','',
        '这轮验证现成数据库能承载模型和所列查询，不需要先自研持久化引擎。不能从单一合成图推导真实 dump 上的绝对性能，也不能从“支持 Cypher”推导图数据库必然更快。',
        '原生遍历与逐层发数据库查询是不同的执行方案。后者在不可达大循环上超时，说明这种应用查询方式需要替换；不能把它直接解释为数据库不支持循环。',
        'LadybugDB 的全图结果使用本图已知足够的 128 跳上限，连接中将 var_length_extend_max_depth 从默认值调为 256；尚未证明任意深度图的完备性。',
        '百万对象或更大规模的 dominator/retained-size 算法未测。小图只证明语义和派生结果存储通路。Rust 绑定、真实 HPROF、并发、断电恢复、超内存规模均未验证。',
        '', '## 原始证据','',
        '各规模 `*-import.json` 包含导入和磁盘/RSS；`*-query.json` 包含每轮 samples_ms、首轮、后续中位数和校验状态；`*-query-plans.json` 保存部分 EXPLAIN。对应 .log 是执行日志。',
        '导入和查询分进程；“首轮”指新连接第一次执行该操作，不是操作系统冷缓存。小于数毫秒的差异容易受驱动和共享机器调度影响。','']
    (ROOT/'results'/'SUMMARY.md').write_text('\n'.join(lines))
    print(json.dumps(counts,ensure_ascii=False))


if __name__=='__main__':
    main()
