# -*- coding: utf-8 -*-
"""首现事件流重放（R5, 2026-12-20）

研究线最高频 pattern 的产品化：逐日全量重算滚动窗口 + 结构身份键差集
捕获「首现」事件。为什么不看最终结构清单——

1. **幸存者偏差**：全量加载的最终 bsp/结构清单是「结构确认即结果选择」
   （fork chan.py 研究实测：幸存组 ret20 +13~18pp vs 首帧全体 +1.4%）；
2. **增量回撤**：czsc 增量 update 会回撤已完成笔（笔数 46→45 可逆），
   结构自修正使「完成笔数水位法」不可用；
3. **N4 伪影**：差集时必须过滤结构锚点早于当日 T 的差分项（结构自修正
   把旧点回溯成「新事件」），前向滞后只认确认日。

正确姿势（多周期共振回测实证）：每日全量重算 ~400 根滚动窗口
（~3ms/天），预建全史 bars 列表切片喂 CZSC 与逐日重建逐位一致。

用法::

    from czsc.replay import iter_first_seen, df_to_raw_bars

    bars = df_to_raw_bars(df, "日线")
    for t, events in iter_first_seen(bars, extract=my_extractor):
        ...  # t=确认日, events=当日首现事件（默认=新确认笔身份键三元组）

自定义 ``extract(c) -> list``：入参为当日窗口的 CZSC 对象，返回可哈希
事件列表。``drop_stale=True`` 时，元组事件按第 2 个元素（结构终点日期）
过滤——早于 T 的「新事件」视为回溯伪影丢弃（N4）。
"""

from __future__ import annotations

from collections.abc import Callable, Iterator
from datetime import date, datetime

__all__ = ["df_to_raw_bars", "iter_first_seen", "bi_keys", "drop_stale_events"]


def df_to_raw_bars(df, freq: str, symbol: str = "symbol") -> list:
    """标准 K 线 DataFrame（dt/open/close/high/low/vol 升序）→ RawBar 列表。

    金额缺失时以 close×vol 兜底（RawBar 构造必需字段）。freq 接受
    ``czsc.Freq`` 成员名（'D'/'F30'...）与常用别名（'日线'/'周线'/'d'/'w'/
    '30m' 等）。
    """
    from czsc import Freq, RawBar

    aliases = {
        "日线": "D", "d": "D", "day": "D", "1d": "D",
        "周线": "W", "w": "W", "week": "W",
        "月线": "M", "m": "M", "month": "M",
        "30m": "F30", "60m": "F60", "5m": "F5", "15m": "F15",
        "120m": "F120", "240m": "F240",
    }
    name = aliases.get(freq, freq)
    f = getattr(Freq, name, None)
    if f is None:
        raise ValueError(f"未知 freq: {freq!r}（可用别名见 czsc.replay 文档）")
    # 日期列: dt/date/trade_date/bar_time 列, 或 DatetimeIndex
    dcol = next(
        (cn for cn in ("dt", "date", "trade_date", "bar_time") if cn in df.columns),
        None,
    )
    out = []
    for i, row in enumerate(df.itertuples(index=False)):
        if dcol is not None:
            raw_dt = getattr(row, dcol)
        else:
            raw_dt = df.index[i]
        d = raw_dt if isinstance(raw_dt, datetime) else datetime.combine(raw_dt, datetime.min.time())
        vol = float(getattr(row, "vol", 0.0) or 0.0)
        amount = getattr(row, "amount", None)
        amount = float(amount) if amount is not None else abs(float(row.close) * vol)
        out.append(
            RawBar(
                symbol=symbol,
                id=i,
                freq=f,
                dt=d,
                open=float(row.open),
                close=float(row.close),
                high=float(row.high),
                low=float(row.low),
                vol=vol,
                amount=amount,
            )
        )
    return out


def bi_keys(c) -> list[tuple]:
    """默认事件提取器：已完成笔身份键 ``(a_dt, b_dt, direction)``。

    身份键口径与多周期共振回测实证一致（笔身份键差集天然无未来函数）。
    """
    return [
        (str(b.fx_a.dt), str(b.fx_b.dt), str(b.direction))
        for b in c.finished_bis
    ]


def drop_stale_events(events, t: date) -> list:
    """N4 过滤：元组事件的第 2 个元素（结构终点日期）早于确认日 T → 丢弃。

    结构自修正会把早已形成、曾被回撤的结构在当日「重新冒出来」——其结构
    锚点远早于 T，按前向口径（只认确认日）应视作回溯伪影剔除。
    """
    out = []
    for e in events:
        if isinstance(e, tuple) and len(e) >= 2:
            a = e[1]
            if isinstance(a, datetime):
                d = a.date()
            elif isinstance(a, date):
                d = a
            else:
                d = None
            if d is not None and d < t:
                continue
        out.append(e)
    return out


def iter_first_seen(
    bars: list,
    extract: Callable | None = None,
    build: Callable | None = None,
    window: int = 400,
    drop_stale: bool = True,
) -> Iterator[tuple[date, list]]:
    """逐日全量重放滚动窗口，产出 ``(确认日 T, 当日首现事件列表)`` 流。

    参数
    ----
    bars:
        升序 RawBar 列表（``df_to_raw_bars`` 产出）。**必须升序**——CZSC
        构造器 fail-loud（fork #3）会在倒序时直接报错。
    extract:
        ``c -> list[可哈希]`` 事件提取器；默认 :func:`bi_keys`（新确认笔）。
    build:
        ``bars_slice -> 结构对象`` 构造器；默认 czsc.CZSC。测试可注入桩。
    window:
        滚动窗口根数（实证甜点 ~400 根：足够 Recent 结构计算且 ~3ms/天）。
    drop_stale:
        True 时对元组事件应用 N4 过滤（结构终点早于 T 的差分项丢弃）。

    产出保证：每个 T 恰一次（按 bars 日期去重、升序）；同一事件全流程
    至多出现一次（seen-ever 语义，结构回撤不会导致重复上报）。
    """
    if build is None:
        from czsc import CZSC as _CZSC

        build = _CZSC
    if extract is None:
        extract = bi_keys
    if not bars:
        return
    if window < 30:
        raise ValueError(f"window={window} 过小, 结构计算至少需 30 根")

    # 逐日末根索引（bars 升序, 同日多根取当日最后一根）
    day_last: dict[date, int] = {}
    for i, b in enumerate(bars):
        dt = getattr(b, "dt")
        d = dt.date() if isinstance(dt, datetime) else dt
        day_last[d] = i
    days = sorted(day_last)

    seen: set = set()
    for t in days:
        end = day_last[t]
        start = max(0, end + 1 - window)
        c = build(bars[start : end + 1])
        keys = set(extract(c))
        new = keys - seen
        seen |= keys
        if drop_stale:
            new = drop_stale_events(new, t)
        if new:
            yield t, sorted(new, key=repr)
