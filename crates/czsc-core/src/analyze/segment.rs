//! 线段划分：特征序列法最小实现（优化 #6）。
//!
//! 口径与简化（文档化决策）：
//! 1. 输入为**已完成笔序列**（`get_finished_bis`），一次性离线划分，不做
//!    update_bar 增量状态机；
//! 2. 特征序列 = 段内**反向笔**（向上段的向下笔），元素区间 = [笔低点, 笔高点]；
//! 3. 特征序列包含处理按段方向合并（向上段取高高·低低，向下段取低高·低低），
//!    锚定被合并首笔；
//! 4. 反向分型出现即段结束（**未实现**缠论原文的特征序列缺口二次确认，
//!    也未实现"反向笔破段起点"快速路径——最小实现接受早期确认偏差）；
//! 5. 段结束于分型中间元素锚定反向笔**之前的同向笔**；相邻段共享转折点
//!    （前段末笔终点 = 后段首笔起点），不共享笔；
//! 6. 尾部未获分型确认的候选段**不输出**（与 finished 哲学一致）；确认段
//!    至少 7 笔（特征分型需 3 个反向元素）。

use crate::objects::bi::BI;
use crate::objects::direction::Direction;
use crate::objects::xd::{XD, XDBuilder};

/// 由完成笔序列划分线段。
pub fn build_xd_list(bis: &[BI]) -> Vec<XD> {
    let mut xds = Vec::new();
    if bis.len() < 7 {
        return xds;
    }
    let mut i = 0usize;
    while i + 6 < bis.len() {
        let dir = bis[i].direction;
        let end = match find_xd_end(bis, i, dir) {
            Some(e) => e,
            None => break, // 尾部无确认分型，候选段不输出
        };
        let seg = &bis[i..=end];
        let high = seg.iter().map(|b| b.get_high()).fold(f64::MIN, f64::max);
        let low = seg.iter().map(|b| b.get_low()).fold(f64::MAX, f64::min);
        let xd = XDBuilder::default()
            .symbol(bis[i].symbol.to_string())
            .bis(seg.to_vec())
            .sdt(bis[i].fx_a.dt)
            .edt(bis[end].fx_b.dt)
            .direction(dir)
            .high(high)
            .low(low)
            .build()
            .expect("段字段齐全，构造必然成功");
        xds.push(xd);
        // 相邻段共享转折点：新段从结束笔的下一笔（反向笔）开始
        i = end + 1;
    }
    xds
}

/// 在 bis[i..] 中寻找段（方向 dir）的结束笔索引。
/// 返回 Some(end_idx)：结束笔（同向笔，含段内极值的笔）。
fn find_xd_end(bis: &[BI], i: usize, dir: Direction) -> Option<usize> {
    // 特征序列元素（包含处理后）：(high, low, anchor_bi_idx)
    let mut merged: Vec<(f64, f64, usize)> = Vec::new();
    // 反向笔索引：段首笔之后隔一根（同向/反向交替）
    let mut k = i + 1;
    while k < bis.len() {
        if bis[k].direction != dir {
            let e = (bis[k].get_high(), bis[k].get_low(), k);
            match merged.last_mut() {
                Some(last) => {
                    let (lh, ll, anchor) = *last;
                    let include = (lh >= e.0 && ll <= e.1) || (lh <= e.0 && ll >= e.1);
                    if include {
                        let (h, l) = match dir {
                            Direction::Up => (lh.max(e.0), ll.max(e.1)),
                            Direction::Down => (lh.min(e.0), ll.min(e.1)),
                        };
                        // 合并：区间按方向处理，锚定保持被合并首笔
                        *last = (h, l, anchor);
                    } else {
                        merged.push(e);
                    }
                }
                None => merged.push(e),
            }
        }
        k += 1;
    }

    // 反向分型：向上段找特征序列顶分型（中间元素高点最高），
    // 向下段找底分型（中间元素低点最低）；取最早命中。
    for w in merged.windows(3) {
        let (h1, _, _a1) = w[0];
        let (h2, l2, a2) = w[1];
        let (h3, l3, _a3) = w[2];
        let hit = match dir {
            Direction::Up => h2 > h1 && h2 > h3,
            Direction::Down => l2 < w[0].1 && l2 < l3,
        };
        if hit {
            // 结束笔 = 分型中间元素锚定反向笔之前的同向笔
            let end = a2.saturating_sub(1);
            if end >= i + 2 {
                return Some(end);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_for_short_sequence() {
        assert!(build_xd_list(&[]).is_empty());
    }
}
