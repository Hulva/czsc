# -*- coding: utf-8 -*-
"""R5 —— 首现事件流重放 (czsc.replay) 单元测试。

用注入桩 build 的方式做到不依赖 _native（Rust 扩展），纯逻辑测试：
1. 逐日产出保证（每 T 恰一次、升序、窗口切片正确）；
2. seen-ever 语义（同一事件不重复上报，结构「消失再出现」不重报）；
3. drop_stale = N4 过滤（结构终点早于 T 的差分项丢弃）；
4. extract 可插拔（自定义事件提取器）；
5. 默认 bi_keys 提取器对鸭子类型结构对象的键形状。

端到端真数据对账（Q33 万科窗 / fx_top_study 109 万事件量级）在 wheel
合并 lquant 后的验证步执行（见 fork 合并 SOP）。
"""

from datetime import date, datetime

import pytest

from czsc.replay import (
    bi_keys,
    drop_stale_events,
    iter_first_seen,
)


class _Bar:
    """最小 bars 桩：只需 .dt 属性（day 分组用）。"""

    def __init__(self, dt):
        self.dt = dt


class _FakeCZSC:
    """桩结构对象：按 bars 数量返回固定键集（可注入）。"""

    def __init__(self, keys_fn):
        self._keys_fn = keys_fn

    @property
    def finished_bis(self):
        return []


def _mk_bars(n_days, per_day=2):
    base = datetime(2024, 1, 1)
    bars = []
    for d in range(n_days):
        for k in range(per_day):
            dt = datetime(2024, 1, 1) if False else base.replace(day=1)  # placeholder
    return bars


def _bars_by_days(day_dates):
    return [_Bar(datetime.combine(d, datetime.min.time())) for d in day_dates]


def test_one_yield_per_day_monotone():
    days = [date(2024, 1, d) for d in range(1, 11)]
    bars = _bars_by_days(days)
    counter = {"n": 0}

    def fake_build(slice_bars):
        counter["n"] += 1
        return object()

    def extract(c):
        return []

    out = list(iter_first_seen(bars, extract=extract, build=fake_build, window=100))
    assert counter["n"] == len(days), "每日恰一次全量重算"
    assert [t for t, _ in out] == []  # 无事件则无产出——但重算必须发生


def test_seen_ever_no_duplicate_and_new_events_reported():
    days = [date(2024, 1, d) for d in range(1, 6)]
    bars = _bars_by_days(days)
    # 逐日键集: 前两天引入 k1/k2, 第三天 k1 消失(回撤), 第四天 k1 重现+drop_stale 场景
    keys_by_day = {
        0: [("a", date(2024, 1, 1), "up")],
        1: [("a", date(2024, 1, 1), "up"), ("b", date(2024, 1, 2), "down")],
        2: [("b", date(2024, 1, 2), "down")],  # a 被回撤
        3: [("a", date(2024, 1, 1), "up"), ("b", date(2024, 1, 2), "down")],  # a 重现
        4: [("c", date(2024, 1, 5), "up")],  # 终点=T 否则会被 N4 过滤
    }

    def fake_build(slice_bars):
        # 用窗口末根日期定位「当日」键集
        t = slice_bars[-1].dt.date()
        idx = days.index(t)
        return keys_by_day[idx]

    out = dict(iter_first_seen(bars, extract=lambda c: sorted(c), build=fake_build, window=100))
    # day1: k1 首现
    assert out[date(2024, 1, 1)] == [("a", date(2024, 1, 1), "up")]
    # day2: k2 首现
    assert out[date(2024, 1, 2)] == [("b", date(2024, 1, 2), "down")]
    # day3: k1 消失 → 无新事件（不产出该日条目）
    assert date(2024, 1, 3) not in out
    # day4: k1 重现——seen-ever 语义不重报
    assert date(2024, 1, 4) not in out
    # day5: k3 首现
    assert out[date(2024, 1, 5)] == [("c", date(2024, 1, 5), "up")]


def test_drop_stale_filters_backdated_artifacts():
    # N4: 差分项结构终点早于 T → 丢弃; 终点=T 保留
    t = date(2024, 3, 1)
    events = [
        ("x", date(2024, 1, 10), "up"),   # 终点远早于 T → 回溯伪影, 丢
        ("y", date(2024, 2, 20), "down"),  # 早于 T → 丢
        ("z", date(2024, 3, 1), "up"),     # 终点=T → 保留
        "non_tuple_event",                 # 非元组 → 不适用过滤, 保留
    ]
    kept = drop_stale_events(events, t)
    assert kept == [("z", date(2024, 3, 1), "up"), "non_tuple_event"]


def test_drop_stale_toggle():
    days = [date(2024, 1, 1), date(2024, 1, 5)]
    bars = _bars_by_days(days)
    keys_by_day = {
        0: [],
        1: [("a", date(2024, 1, 1), "up")],  # 终点早于 T=01-05 → stale
    }

    def fake_build(slice_bars):
        idx = days.index(slice_bars[-1].dt.date())
        return keys_by_day[idx]

    out_off = dict(
        iter_first_seen(
            bars, extract=lambda c: sorted(c), build=fake_build, window=100, drop_stale=False
        )
    )
    assert out_off[date(2024, 1, 5)] == [("a", date(2024, 1, 1), "up")]

    out_on = dict(
        iter_first_seen(
            bars, extract=lambda c: sorted(c), build=fake_build, window=100, drop_stale=True
        )
    )
    assert date(2024, 1, 5) not in out_on, "N4 过滤应丢弃回溯伪影"


def test_window_slice_and_small_window_guard():
    days = [date(2024, 1, d) for d in range(1, 8)]
    bars = _bars_by_days(days)
    seen_lens = []

    def fake_build(slice_bars):
        seen_lens.append(len(slice_bars))
        return []

    list(iter_first_seen(bars, extract=lambda c: [], build=fake_build, window=30))
    assert seen_lens == [1, 2, 3, 4, 5, 6, 7], "窗口=30 时 7 日全量在窗内, 切片逐日增长"

    with pytest.raises(ValueError):
        list(iter_first_seen(bars, extract=lambda c: [], build=fake_build, window=10))


def test_default_bi_keys_shape():
    class _Fx:
        def __init__(self, dt):
            self.dt = dt

    class _Bi:
        def __init__(self, a, b, d):
            self.fx_a = _Fx(a)
            self.fx_b = _Fx(b)
            self.direction = d

    class _C:
        finished_bis = [
            _Bi(datetime(2024, 1, 1), datetime(2024, 1, 5), "向上"),
            _Bi(datetime(2024, 1, 5), datetime(2024, 1, 9), "向下"),
        ]

    keys = bi_keys(_C())
    assert keys[0] == ("2024-01-01 00:00:00", "2024-01-05 00:00:00", "向上")
    assert keys[1][2] == "向下"
