//! 本地功能：装备工坊「筛选」页的数值批处理与增量 patch。
//! 原仓库 workshop.rs 只保留 `workshop_mox_filter::...` 接入点。
use super::*;
use eldenring::cs::SpEffectParam;

// API 版本号在原仓库 workshop.rs 的 API 常量里，这里不再单独写数值。
/// 筛选页数值一帧最多算几把（当前 + 预览两套 weapon_info，另受每帧 1 毫秒预算限制）
pub(super) const METRIC_PER_TICK: usize = 8;
pub(super) const METRIC_BUDGET: Duration = Duration::from_millis(1);

/// 面板「附加效果」里异常名称后面的数值，按槽位顺序取第一个能映射出类别的异常。
/// 没有参数表（离线 / 老版本）时数值全 0，但首个异常序号仍能从定义文件算出来。
fn status_nums(lib: &Lib, ss: &[i32; 3], repo: Option<&SoloParamRepository>) -> ([f32; 7], usize) {
    let mut vals = [0.0; 7];
    let mut first = 0usize;
    for &sp in ss.iter().filter(|&&x| x > 0) {
        let Some(k) = (0..STATUS_N).find(|&k| lib.wstat_sp[k].values().any(|&x| x == sp)) else { continue };
        if first == 0 { first = k + 1; }
        if let Some(r) = repo.and_then(|r| r.get::<SpEffectParam>(sp as u32)) {
            vals[k] = match k {
                0 => r.blood_attack_power() as f32,
                1 => r.poizon_attack_power() as f32,
                2 => r.disease_attack_power() as f32,
                3 => r.freeze_attack_power() as f32,
                4 => r.sleep_attack_power() as f32,
                5 => r.curse_attack_power() as f32,
                _ => r.madness_attack_power() as f32,
            };
        }
    }
    (vals, first)
}

/// 筛选页数值：当前一套 + 预览（+rmax 满超限）一套，一批最多 METRIC_PER_TICK 把 / 1 毫秒。
/// 行格式见 workshop.rs 文件头 m；算完输出 mdone。
pub(super) fn metric_lines(d: &Defs, st: &St, pgd: &PlayerGameData, weapons: &[WRow], pos: usize, t0: Instant) -> (String, Option<usize>) {
    let stats = [pgd.strength, pgd.dexterity, pgd.intelligence, pgd.faith, pgd.arcane];
    let lang = ui_lang();
    let target = d.lib.rmax.max(5);
    let end = (pos + METRIC_PER_TICK).min(weapons.len());
    // 算到一半参数表没了（回标题 / 读图）：就此收尾，不然每帧空转、界面一直「计算中」（审查 2026-11-30）
    let Ok(repo) = (unsafe { SoloParamRepository::instance() }) else {
        log("筛选：参数表读不到了，数值没算完就停下");
        return ("mdone\n".to_string(), None);
    };
    let mut out = String::new();
    let mut done = pos;
    let nums = |v: &[f32]| v.iter().map(|x| format!("{x:.1}")).collect::<Vec<_>>().join(",");
    for r in &weapons[pos..end] {
        let Some(rec) = st.recs.get(&(0, r.k)) else { done += 1; continue };
        let base = rec_id(&d.items, rec);
        let level = r.pid - base;
        // 法器倍率 × 全能倍率：参数行的补正值就是配方 × 这个数，超限上限同样要乘（以前预览攻击力漏乘，全能和法杖的预览偏高）
        let cm = cast_base(&d.lib, rec).map_or(1.0, |b| b / 100.0) * omni_mult(&d.lib, match &rec.recipe { Recipe::W { cor, .. } => cor, _ => &[0.0; 5] });
        let Some(now) = weapon_info(repo, base, level, stats) else { done += 1; continue };
        // 预览那套算不出（目标等级没有强化行）就用当前那套，不让整把武器没数值
        let pre = weapon_info_capped(d, repo, rec, base, target, stats, cm as f32).unwrap_or_else(|| now.clone());
        let cap_rec = d.items.overlimit.as_ref().and_then(|o| overlimit::cap_rec(&d.lib, rec, o));
        let cap_now = cap_rec.map_or([0.0; 5], |x| {
            std::array::from_fn(|i| if matches!(&rec.recipe, Recipe::W { cor, .. } if cor[i] > 0.0) { x.2 * now.cor_rate[i] * cm as f32 } else { 0.0 })
        });
        // 和「超限」页的说明文字同一个数：这把武器自己的超限上限相对原上限的百分比。
        let ovl_pct = cap_rec.map_or(0.0, |(_, hi, cap, _)| overlimit_pct(hi, cap));
        let cap_pre = if d.items.overlimit.is_some() { std::array::from_fn(|i| if now.cor[i] > 0.0 { pre.cor[i] } else { 0.0 }) } else { [0.0; 5] };
        let (mut mask, mut assault) = (0u8, 0u8);
        let (mut status_vals, mut status_first) = ([0.0; 7], 0usize);
        if let Recipe::W { st: ss, atk, .. } = &rec.recipe {
            mask = status_mask(&d.lib, ss);
            assault = (*atk > 0) as u8;
            (status_vals, status_first) = status_nums(&d.lib, ss, Some(repo));
        }
        let res_names = match &rec.recipe {
            Recipe::W { res, .. } => res.iter().filter(|&&s| s > 0).filter_map(|s| {
                d.lib.res.iter().flat_map(|(_, x)| x.pool.iter()).find(|p| p.0 == *s).map(|p| p.2[lang].clone())
            }).collect::<Vec<_>>().join(","),
            _ => String::new(),
        };
        let spell_now = crate::spellbase_mox_filter::filter_spell_power(repo, base, level, stats, None).unwrap_or(0.0);
        // 预览：+rmax、补正按满超限（同 cap_pre，已乘法器 / 全能倍率）；没有超限数据时照参数行的补正
        let corr_pre = cap_rec.map(|(_, _, cap, _)| match &rec.recipe {
            Recipe::W { cor, .. } => std::array::from_fn(|i| if cor[i] > 0.0 { cap * cm as f32 } else { 0.0 }),
            _ => [0.0; 5],
        });
        let spell_pre = crate::spellbase_mox_filter::filter_spell_power(repo, base, target, stats, corr_pre).unwrap_or(0.0);
        out.push_str(&format!(
            "m\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.1}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            r.k, r.slot, level,
            nums(&now.base), nums(&now.bonus), now.crit as i32, nums(&now.guard), now.boost as i32, now.weight, nums(&cap_now),
            nums(&pre.base), nums(&pre.bonus), pre.crit as i32, nums(&pre.guard), pre.boost as i32, pre.weight, nums(&cap_pre),
            assault, mask, esc(&res_names)
        ));
        out.push_str(&format!("wop\t{}\t{:.1}\n", r.k, ovl_pct));
        out.push_str(&format!("mst\t{}\t{}\t{}\n", r.k, nums(&status_vals), status_first));
        out.push_str(&format!("ms\t{}\t{:.1}\t{:.1}\n", r.k, spell_now, spell_pre));
        done += 1;
        if t0.elapsed() >= METRIC_BUDGET { break; }
    }
    if done >= weapons.len() {
        out.push_str("mdone\n");
        (out, None)
    } else {
        (out, Some(done))
    }
}

/// 「超限」页说明用的百分比：这把武器的超限上限相对原上限，不带 %。
fn overlimit_pct(hi: f32, cap: f32) -> f32 {
    if hi > 0.0 { (cap / hi - 1.0) * 100.0 } else { 0.0 }
}

/// 批量弃置结果的增量行：wd <武器序号> <0|1>
pub(super) fn patch_discard(ids: &[u32], now: bool) -> String {
    let mut p = String::new();
    for k in ids { p.push_str(&format!("wd\t{k}\t{}\n", now as u8)); }
    p
}

/// 批量锁定结果的增量行：wl <武器序号> <0|1>，顺带清掉的弃置也用 wd 行回。
pub(super) fn patch_lock(ids: &[u32], discard_ids: &[u32], mark: bool) -> String {
    let mut p = String::new();
    for k in ids { p.push_str(&format!("wl\t{k}\t{}\n", mark as u8)); }
    for k in discard_ids { p.push_str(&format!("wd\t{k}\t0\n")); }
    p
}

/// 发给界面的 wd / wl 增量同样改进这边缓存的武器索引：之后的 wpn 明细行带的锁定列取自这里，
/// 不改的话没加载明细的武器滚到时又显示成没锁（审查 2026-11-30）
pub(super) fn mark_rows(weapons: &mut [WRow], patch: &str) {
    let mut marks: HashMap<u32, (Option<bool>, Option<bool>)> = HashMap::new();
    for line in patch.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let (Some(&kind), Some(k), Some(v)) = (f.first(), f.get(1).and_then(|k| k.parse::<u32>().ok()), f.get(2)) else { continue };
        let e = marks.entry(k).or_default();
        match kind {
            "wd" => e.0 = Some(*v == "1"),
            "wl" => e.1 = Some(*v == "1"),
            _ => {}
        }
    }
    if marks.is_empty() {
        return;
    }
    for r in weapons.iter_mut() {
        if let Some(&(disc, lock)) = marks.get(&r.k) {
            if let Some(x) = disc { r.discard = x; }
            if let Some(x) = lock { r.locked = x; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_rows_follows_patches() {
        let row = |k| WRow { k, pid: 0, slot: 0, rar: 0, worn: false, locked: false, discard: false, wtype: 0, ovl: false, sort: 0, spec: String::new() };
        let mut ws = vec![row(1), row(2), row(3)];
        mark_rows(&mut ws, &patch_lock(&[1, 2], &[2], true));
        assert_eq!(ws.iter().map(|r| (r.locked, r.discard)).collect::<Vec<_>>(), vec![(true, false), (true, false), (false, false)]);
        mark_rows(&mut ws, &patch_discard(&[3], true));
        assert!(ws[2].discard && !ws[2].locked, "弃置只改弃置列");
        mark_rows(&mut ws, "wl\t1\t0\nwd\tx\t1\nnonsense\n");
        assert!(!ws[0].locked, "解锁；坏行跳过");
    }

    #[test]
    fn overlimit_pct_matches_overlimit_page() {
        assert_eq!(overlimit_pct(100.0, 114.0).round(), 14.0, "114 / 100 = +14%");
        assert_eq!(overlimit_pct(100.0, 100.0), 0.0, "到原上限就是 0%");
        assert_eq!(overlimit_pct(0.0, 114.0), 0.0, "没有原上限时不算");
    }

    #[test]
    fn status_nums_takes_first_mappable_slot() {
        let mut lib = Lib::default();
        lib.wstat_sp = vec![std::collections::HashMap::new(); STATUS_N];
        lib.wstat_sp[2].insert(1, 123);
        lib.wstat_sp[0].insert(1, 456);
        let (vals, first) = status_nums(&lib, &[-1, 123, 456], None);
        assert_eq!(first, 3, "第一个可映射的槽是腐败");
        assert_eq!(vals, [0.0; 7], "没有参数表时数值为 0");

        let (_, first) = status_nums(&lib, &[-1, -1, -1], None);
        assert_eq!(first, 0, "没有异常时为 0");
    }
}
