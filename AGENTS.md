<!-- bmad:context -->
<!-- Verified 2026-12-20 against 83f27c9. Managed by bmad-project-context; edits inside this block are replaced on refresh. Keep anything you want preserved outside the markers. -->

## czsc

CZSC（缠中说禅技术分析工具）：Rust + Python 混合量化库。缠论核心、信号、交易器与 TA 算子由 Rust workspace（`crates/`，9 个 crate；`crates/czsc-python` 是唯一启用 PyO3 `extension-module` 的绑定 crate）实现，经 `czsc._native` 暴露；`czsc/` 是 Python 门面、连接器与工具。文档、发布清单与示例在 `docs/`。

## Policy

- Rust crate 与 Python wheel 行为必须一致：Python 端只允许 re-export `czsc._native` 符号或不可避免的 PyO3 边界胶水（DataFrame↔Arrow、`Path`↔`str`）；参数归一化、默认值补齐、字段重命名、错误码翻译、`isinstance` 多态分支等适配逻辑一律下沉 Rust。新增 Python wrapper 需在 PR 说明为何不能用 Rust 实现并取得 reviewer 批准。ratchet 见 `tests/unit/test_strategy_save_load_parity.py`。
- 公共 API 经 `czsc` 顶层命名空间暴露，不把 `czsc._native` 当作用户接口。
- 唯一版本源是 `Cargo.toml` 的 `[workspace.package].version`；`pyproject.toml` 必须保持 `dynamic = ["version"]`（否则 `crates/czsc-python/build.rs` 编译期 panic）。bump 时同步 `[workspace.dependencies]` 中每个 `czsc-*` 的 `=X.Y.Z`。
- 不手改 `czsc/_native/__init__.pyi`：它由 `stub_gen` 生成，ruff 已排除该文件。
- 信号键迁移不提供旧键别名或双协议；改信号模板或键前先读 `docs/signal_contracts.md`。
- `czsc.__all__` 是公共 API 契约；增删符号需在 release notes 与 `MIGRATION_NOTES` 中说明。

## Where things are

- Public API：`czsc/__init__.py`
- 信号：Rust 实现在 `crates/czsc-signals/src/`；查询参考 `.claude/skills/signal-functions/SKILL.md`，编写/重构流程 `.claude/skills/czsc-write-signal-function/SKILL.md`
- 策略与研究：`czsc/strategies.py`、`czsc/research.py`、`czsc/traders/__init__.py`
- 发布：`docs/release_checklist.md`（权威 9 节清单）与 `.claude/skills/czsc-release/SKILL.md`；CI 在 `.github/workflows/`
- 运行时环境变量与缓存：`czsc/envs.py`（`CZSC_VERBOSE` / `CZSC_MIN_BI_LEN` / `CZSC_MAX_BI_NUM`；大小写均可、大写优先、构造器参数优先）、`czsc/utils/data/cache.py`
- 示例：`docs/examples/`（产物写入已忽略的 `docs/examples/_output/`）

## Running and verifying

- 日常测试 `uv run --no-sync pytest`；`--no-sync` 跳过每次 4–5s 的 lockfile/venv 校验，只有 `pyproject.toml`/`uv.lock` 变更后才跑 `uv sync --extra dev`（或 `--extra all`）。
- 全套含慢测试 `uv run --no-sync pytest --run-slow`；`@pytest.mark.slow` 默认跳过（`tests/conftest.py`），CI 不跑 `--run-slow`。
- 改动 Rust 后先 `uv run --no-sync maturin develop --release` 重建 `czsc._native`；Python 侧没有回退实现。
- 改动 PyO3 暴露签名或 `#[gen_stub_*]` 后重生成并提交 stub（CI `stub-drift` 要求零 diff）：`PYO3_PYTHON=$(uv run --no-sync python -c 'import sys; print(sys.executable)') LD_LIBRARY_PATH=$(uv run --no-sync python -c 'import sysconfig; print(sysconfig.get_config_var("LIBDIR"))') cargo run --bin stub_gen -p czsc-python --no-default-features --features stub-gen`（`LD_LIBRARY_PATH` 前置不可省：uv 托管 CPython 的 libpython 不在 ldconfig，缺则动态加载失败；系统 Python 命中已在 ldconfig 的路径，重复设置无害）
- CI 的 Rust 单测按 crate 跑 `cargo test -p <crate> --no-fail-fast`，覆盖 `czsc-derive` `czsc-core` `czsc-utils` `czsc-ta` `czsc-signal-macros`；`czsc-signals` / `czsc-trader` / `czsc-python` 通过 maturin + pytest 验证。
- 要求 Python ≥ 3.10（`pyproject.toml`，`crates/czsc-python/build.rs` 校验）与 Rust stable（`rust-toolchain.toml`）。

## Conventions that differ from defaults

- 测试数据统一用 `czsc.mock`（如 `generate_symbol_kines`），不要硬编码模拟行情。
- 不要重排 `czsc/__init__.py` 的 import 顺序——它是为循环依赖手工设计的（文件已 `# isort: skip_file`）。
- 新信号只在 Rust 侧实现并用 `#[signal]` 宏注册到 `SIGNAL_REGISTRY`；原 `czsc/signals/` Python 层已删除。
- 可视化只剩 lightweight-charts HTML（`czsc.utils.plotting.lightweight.plot_czsc{,_trader,_signals}`）与 `wbt.generate_backtest_report`；`czsc.utils.plotting.{kline,weight}` 已不存在。

## Known pitfalls

- 旧信号键（k3 缺版本后缀或版本号与注册版本不一致）严格门禁**默认开启**（HULV-110）：事件编译遇旧键直接报错；迁移前用 `czsc._native.validate_signal_keys(keys)` 诊断，临时兼容可显式设 `CZSC_STRICT_SIGNAL_KEYS=0`。

<!-- /bmad:context -->

## 缠论语义边界（2026-12-20 知识驱动审查 R6, 防误用）

以下偏离/简化是**有意为之或已定价不补**，消费方写代码前先读这节（依据: 45 题盲测 + 全宇宙实证 + 原文对账, 详见 lquant skill chanlun-analysis 与 HULV-85/86/87/88 报告）：

- **中枢级别递归未建模**：zs_list 是单级别重叠笔合并；原文「扩展产生高一级别中枢」（第 17 课递归）不存在——扩展只表现为成员变多。中枢生长三形态（延伸/扩展/新生）只隐含延伸。
- **`get_zs_seq` 吞离开笔**：合并条件「与 [zd, zg] 有交集」会把终点创新高/新低的离开笔并进成员（实测 77% 中枢无"中枢后一笔"）。需要离开段语义用 `zs_strict_list`（R1, 成员止于最后一个创出运行极值的成员之前）；cxt 信号依赖种子生长, `get_zs_seq` 原始语义不动。
- **zg/zd = 前三笔口径**（`take(3)`, 延伸不改区间, 与原文一致）；gg/dd = 全成员极值。
- **XD（线段）= 特征序列近似**：无缺口二次确认、无破起点快速路径（接受早期确认, 确认段最少 7 笔）；与 chan.py SegListChan 段端点重合仅 32%（HULV-88 门2 预检）。段级源向 chan.py 语义收敛 = 组合级裁决不立项（VoI 弱正/风险全面更差, 翻案条件=池×门×段级源组合级证据或笔级生产衰减）。
- **bsp 类信号 = 形状近似**：czsc BUY/SELL 系信号非原文三类点定义。A 股实证梯度 1B > 2B > 3B（3B 追涨确认型被均值回复惩罚, ret20 +1.45%/+0.68%/+0.36%）；「练熟二三类」类教程主张已被实测反证。
- **背驰口径**：原始 ¥ 幅度门（`cxt_amp_bc_V261220`, HULV-86 终裁最优）> MACD 面积系 > 全部归一化变体（rsi/slope 等为毒药）。第 24 课隔段柱峰口径见 `zdy_macd24_bc_V261220`（显示/研究用, 与幅度门盲区互补）。两者均不构成生产买卖点判定（生产 = lquant 笔级 E1 幅度门）。
- **`max_bi_num` 默认截断**：只留最近 ~50 笔——长窗口结构分析必须显式传参, 否则早期结构静默丢失。
- **增量 update 会回撤已完成笔**：跨帧不可假设结构单调生长; 事件研究一律用 `czsc.replay.iter_first_seen`（R5, 首现流 + N4 回溯伪影过滤）, 勿用最终清单。

## Fork-only 说明（托管块外，bmad 刷新不覆盖）

- `README.md` 版式与上游**永久分叉**（HULV-114，2026-12-20 华滤定案「方案 C」）：胜可知推广横幅、内测邀请码行、飞书群横幅已从首屏移入「交流与延伸阅读」节首，首屏直达安装与快速开始。上游同步遇 README 冲突时**保留 fork 版式**、仅回植上游的内容性更新；不要用上游版式回滚此移动。
