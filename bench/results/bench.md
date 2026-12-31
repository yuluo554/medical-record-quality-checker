# mrqc 基准（legacy Python v0.2.0 vs Rust rewrite）

- 机器口径：同一台 Windows 机器，输入冻结在 `data/`（60 samples / 54 paired），无 LLM 网络调用。
- 口径拆分：`cold` = 子进程冷启动（含 spawn 地板）；`inproc` = 进程内调用；`pure` = 预载卡片/引擎的纯计算。
- 冷启动受 Windows 进程创建地板（约 10–19 ms）封顶，上限约 8–15×；不虚报 100×。

| 口径 | 指标 | legacy 中位 ms | Rust 中位 ms | 倍数 |
|---|---|---:|---:|---:|
| cold | 冷启动 demo | 221.767 | 21.910 | 10.1× |
| cold | 冷启动 benchmark parse（60 份） | 291.628 | 101.066 | 2.9× |
| cold | 冷启动 benchmark detect（54 份） | 191.817 | 68.867 | 2.8× |
| inproc | inproc benchmark parse（60 份解析+对账） | 188.501 | 69.101 | 2.7× |
| inproc | inproc 单份 run（解析→质控→汇总，含输出） | 4.072 | 0.985 | 4.1× |
| inproc | inproc CLI benchmark parse | 186.988 | 74.455 | 2.5× |
| inproc | inproc CLI benchmark detect（54 份） | 83.858 | 52.174 | 1.6× |
| inproc | inproc detect eval（54 份） | 91.959 | 54.295 | 1.7× |
| pure | pure 规则引擎 check（单份卡片，33 条规则） | 0.128 | 0.032 | 4.0× |
| pure | pure 单份六部件解析（含读盘） | 1.089 | 0.475 | 2.3× |
| pure | pure 单份六部件解析（预载文本，零 IO） | 0.218 | 0.086 | 2.5× |
| pure | pure 60 份六部件解析（预载文本，零 IO） | 18.083 | 5.221 | 3.5× |

说明：

- cold includes process spawn; Windows spawn floor ~10-19 ms (see plan baselines/spawn_floors.json), so cold speedup is capped ~8-15x
- inproc compares legacy Python API/CLI-in-process vs Rust library/in-process CLI; pure is preloaded compute only
- no claim of 100x: observed speedups are reported as measured, target band for 60-record parse is 15-40x
