# 查询兼容扩展与共享 IR 调度

更新时间：2026-12-12。当前优先级是百万对象性能归因 Top 3 与逐项优化。本文安排可实现能力，不将尚未实现误写为必须依赖 JVM。

## 当前已集成、待组合回归

- SQL IN/NOT IN 值列表、BETWEEN/NOT BETWEEN：降级到现有 scalar IR，保留 SQL NULL/UNKNOWN；平衡 OR 树和4096展开节点预算。
- OQL 十进制 L/l signed i64 字面量，含负最小值；不能把 F/D 后缀删除后当成精确十进制。
- 普通字段链：别名消解后1..16段，中间段必须对象引用，0引用传播NULL；悬空/缺失/primitive中间节点显式错误；末字段保留类型；隐藏字段优先派生类 ordinal。
- MAT元数据别名 `@clazz.name` 归一化到已有 `@class.name`。仅源对象上的已知元属性；普通链尾端元对象访问需下一批协议。
- OQL LIKE 存储 lowering 改用显式 regexp_full_match；独立旧版本的失败证据仍保留。

前端 Agent 负责语法与IR降级，Store Agent 负责执行语义。单模块测试通过不等同跨模块/与MAT差分通过；正式测量仍属于冻结基线 `e2f079e` / binary `ba8aef13…189c8fe7`，不得把后续能力追记为基线已支持。

## 下一批共享契约（设计排队，未冻结代码）

| 批次 | 需要的逻辑能力 | IR/类型协议要点 | 存储工作与验收 |
| --- | --- | --- | --- |
| Q2 | 数组定点索引、数组长度 | 增加以表达式为基底的 Index/Access；保留对象引用与primitive值类型；明确非负索引、NULL和越界语义 | 从既有array payload chunks读取，源dump移除仍能查；全部primitive、null槽、跨chunk和超大索引 |
| Q3 | classof/类对象与链尾元属性 | ClassRef不同于class_name文本；明确对象/类/数组引用的结果类型，不能用字符串伪装IClass | 已存classes/static_fields足以实现纯元数据操作；类身份含loader，结果可继续字段/元属性访问 |
| Q4 | 非相关子查询、集合IN | 增加子查询源/集合表达式；限定作用域、行/对象结果形状、标量子查询基数及NULL语义；相关子查询另外验收 | 查询上下文注入snapshot/策略，杜绝越界；与MAT或SQL参考对照空集合/NULL/多行/预算 |
| Q5 | Float/Double类型语义 | typed IEEE literal/field，保留f32/f64区别及Java数值提升；F/D、指数、舍入、NaN/Infinity/-0不能复用exact-decimal猜测 | 浮点字段原值与比较路径显式类型化，验证边界舍入和混合long/float/double；SQL十进制语义不受影响 |

先由协调者发布 typed IR RFC，前后端各给执行/解析审查，再冻结类型、同步工作区和并行实现。当前 `ir.rs` 不因待办说明而自行改变。每批独立提交、组合执行测试和明确的支持矩阵；不能只让解析器接受、再用近似执行充数。

## JVM 依赖的准确边界

字段、引用、数组、类型层级、静态字段、字符串/集合已知布局和MAT模型上的很多查询辅助方法，原则上可由dump数据和Rust实现，不需要Java运行时；目前是开发优先级/支持范围问题。

原应用的任意方法执行、未保存在dump中的活线程状态/外部资源/类字节码，以及依赖原JVM实时状态的行为不能从单份HPROF凭空恢复。MAT模型方法也不能一概归入此类：能按快照数据定义其语义的方法应评估Rust重实现，不默认判为不可能。
