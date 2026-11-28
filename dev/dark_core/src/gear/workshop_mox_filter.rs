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
    let repo = unsafe { SoloParamRepository::instance() }.ok();
    let mut out = String::new();
    let mut done = pos;
    let nums = |v: &[f32]| v.iter().map(|x| format!("{x:.1}")).collect::<Vec<_>>().join(",");
    for r in &weapons[pos..end] {
        let Some(repo) = repo.as_ref() else { break };
        let Some(rec) = st.recs.get(&(0, r.k)) else { done += 1; continue };
        let base = rec_id(&d.items, rec);
        let level = r.pid - base;
        let (Some(now), Some(pre)) = (
            weapon_info(repo, base, level, stats),
            weapon_info_capped(d, repo, rec, base, target, stats),
        ) else { done += 1; continue };
        let cm = cast_base(&d.lib, rec).map_or(1.0, |b| b / 100.0) * omni_mult(&d.lib, match &rec.recipe { Recipe::W { cor, .. } => cor, _ => &[0.0; 5] });
        let cap_rec = d.items.overlimit.as_ref().and_then(|o| overlimit::cap_rec(&d.lib, rec, o));
        let cap_now = cap_rec.map_or([0.0; 5], |x| {
            std::array::from_fn(|i| if matches!(&rec.recipe, Recipe::W { cor, .. } if cor[i] > 0.0) { x.2 * now.cor_rate[i] * cm as f32 } else { 0.0 })
        });
        // 和「超限」页的说明文字同一个数：这把武器自己的超限上限相对原上限的百分比。
        let ovl_pct = cap_rec.map_or(0.0, |(_, hi, cap, _)| overlimit_pct(hi, cap));
        let cap_pre = if d.items.overlimit.is_some() { std::array::from_fn(|i| if now.cor[i] > 0.0 { pre.cor[i] * cm as f32 } else { 0.0 }) } else { [0.0; 5] };
        let (mut mask, mut assault) = (0u8, 0u8);
        let (mut status_vals, mut status_first) = ([0.0; 7], 0usize);
        if let Recipe::W { st: ss, atk, .. } = &rec.recipe {
            mask = status_mask(&d.lib, ss);
            assault = (*atk > 0) as u8;
            (status_vals, status_first) = status_nums(&d.lib, ss, Some(*repo));
        }
        let res_names = match &rec.recipe {
            Recipe::W { res, .. } => res.iter().filter(|&&s| s > 0).filter_map(|s| {
                d.lib.res.iter().flat_map(|(_, x)| x.pool.iter()).find(|p| p.0 == *s).map(|p| p.2[lang].clone())
            }).collect::<Vec<_>>().join(","),
            _ => String::new(),
        };
        let spell_now = crate::spellbase_mox_filter::filter_spell_power(repo, base, level, stats).unwrap_or(0.0);
        let spell_pre = crate::spellbase_mox_filter::filter_spell_power(repo, base, target, stats).unwrap_or(0.0);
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

#[cfg(test)]
mod tests {
    use super::*;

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
