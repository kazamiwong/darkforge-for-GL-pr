//! 本地功能：筛选页快照增量（wd / wl）解析。
//! 原仓库 data.rs 只保留 `data_mox_filter::...` 接入点。
use super::*;
use crate::data::Wpn;

/// 合一条增量行；返回 true 表示已处理，merge() 不再走原来的 match。
pub(super) fn merge_line(d: &mut Snap, f: &[&str]) -> bool {
    let n = |i: usize| f.get(i).and_then(|x| x.parse::<i64>().ok()).unwrap_or(-1);
    match f.first().copied() {
        Some("wd") if f.len() >= 3 => {
            if let Some(i) = d.wpos.get(&(n(1) as u32)).copied() {
                d.weapons[i].discard = n(2) != 0;
            }
            true
        }
        Some("wl") if f.len() >= 3 => {
            if let Some(i) = d.wpos.get(&(n(1) as u32)).copied() {
                d.weapons[i].locked = n(2) != 0;
            }
            true
        }
        _ => false,
    }
}

/// 每把武器自己的超限倍率：第一条 `wocap` 的超限上限相对原上限的百分比（不带 %）。
/// 武器详情里的「超限」行和筛选页的「超限」条件共用这里，保证显示与筛选一致。
pub(super) fn overlimit_pct(w: &Wpn) -> f32 {
    w.ocap.iter().flatten().next().map_or(0.0, |c| {
        if c[2] > 0.0 { (c[3] / c[2] - 1.0) * 100.0 } else { 0.0 }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_increment_updates_only_target() {
        let mut s = Snap::parse("w\t7\t3\t0\t0\t0\t1\t5\t-\t0\t12\nw\t8\t3\t0\t0\t0\t1\t5\t-\t0\t13\n");
        s.merge("wl\t7\t1\nwd\t7\t0\n");
        assert!(s.weapons[0].locked, "wl 应该只改目标武器的锁定标记");
        assert!(!s.weapons[0].discard, "wd 0 应该清掉目标武器的弃置标记");
        assert!(!s.weapons[1].locked && !s.weapons[1].discard, "其它武器不能被动到");
    }

    #[test]
    fn overlimit_pct_uses_first_cap_row() {
        let mut w = Wpn::default();
        assert_eq!(overlimit_pct(&w), 0.0, "没有超限数据时为 0");
        w.ocap[0] = Some([100.0, 105.0, 100.0, 114.0, 1.0]);
        assert_eq!(overlimit_pct(&w).round(), 14.0, "114 / 100 = +14%");
    }

    #[test]
    fn weapon_slot_and_metrics_are_parsed() {
        let s = Snap::parse("w\t7\t3\t0\t0\t1\t0\t5\t-\t1\t12\nm\t7\t12\t5\t100,10,0,0,0\t20,0,0,0,0\t110\t1,2,3,4,5\t6\t40.5\t0,0,0,0,0\t150,20,0,0,0\t30,0,0,0,0\t120\t1,2,3,4,5\t7\t42.0\t0,0,0,0,0\t1\t4\tstaff,seal\nms\t7\t350.0\t420.0\nmdone\n");
        assert_eq!(s.weapons[0].slot, 12);
        let m = &s.metrics[&7];
        assert_eq!(m.level, 5);
        assert_eq!(m.base[0], 100.0);
        assert_eq!(m.p_base[0], 150.0);
        assert_eq!(m.cap[0], 0.0);
        assert_eq!(m.status, 4);
        assert_eq!(m.res, vec!["staff", "seal"]);
        assert_eq!(m.spell, 350.0);
        assert_eq!(m.p_spell, 420.0);
        assert!(s.metrics_done);
    }
}
