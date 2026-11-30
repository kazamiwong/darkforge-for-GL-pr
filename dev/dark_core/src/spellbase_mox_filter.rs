//! 本地功能：筛选页「法术强度」面板。
//! 原仓库 spellbase.rs 只保留 `spellbase_mox_filter::...` 接入点。
use eldenring::cs::{AttackElementCorrectParam, CalcCorrectGraph, EquipParamWeapon, ReinforceParamWeapon, SoloParamRepository};

use crate::spellbase::panel;

/// 筛选页「法术强度」：法杖 / 圣印记按原法器算法。corr_over = 预览用的补正值（满超限，已乘法器 / 全能倍率），
/// None 用参数行现在的补正。（以前对 base == 2530000 的卡利亚魔法剑特判：base 是生成行的编号，永远不成立，2026-11-30 去掉）
pub(super) fn filter_spell_power(repo: &SoloParamRepository, base: u32, level: u32, stats: [u32; 5], corr_over: Option<[f32; 5]>) -> Option<f32> {
    spell_panel(repo, (base + level) as i32, stats, corr_over)
}

/// 原法器面板也走这里，corr_over = None。
pub(super) fn spell_panel(repo: &SoloParamRepository, pid: i32, stats: [u32; 5], corr_over: Option<[f32; 5]>) -> Option<f32> {
    if pid <= 0 {
        return None;
    }
    let level = (pid % 100) as u32;
    let w = repo.get::<EquipParamWeapon>(pid as u32 - level)?;
    let (sorc, inc) = (w.enable_magic(), w.enable_miracle());
    if !sorc && !inc {
        return None;
    }
    let corr = corr_over.unwrap_or([w.correct_strength(), w.correct_agility(), w.correct_magic(), w.correct_faith(), w.correct_luck()]);
    let rate = repo.get::<ReinforceParamWeapon>((w.reinforce_type_id() as i32 + level as i32) as u32).map_or([1.0; 5], |r| {
        [r.correct_strength_rate(), r.correct_agility_rate(), r.correct_magic_rate(), r.correct_faith_rate(), r.correct_luck_rate()]
    });
    let ae = repo.get::<AttackElementCorrectParam>(w.attack_element_correct_id() as u32);
    let of = |gid: u8, by: [bool; 5]| -> Option<f32> {
        let g = repo.get::<CalcCorrectGraph>(gid as u32)?;
        Some(panel(corr, rate, by, stats, |x| crate::gear::graph(g, x)))
    };
    let magic = ae.map_or([false; 5], |a| {
        [a.is_strength_correct_by_magic(), a.is_dexterity_correct_by_magic(), a.is_magic_correct_by_magic(), a.is_faith_correct_by_magic(), a.is_luck_correct_by_magic()]
    });
    let dark = ae.map_or([false; 5], |a| {
        [a.is_strength_correct_by_dark(), a.is_dexterity_correct_by_dark(), a.is_magic_correct_by_dark(), a.is_faith_correct_by_dark(), a.is_luck_correct_by_dark()]
    });
    let a = if sorc { of(w.correct_type_magic(), magic) } else { None };
    let b = if inc { of(w.correct_type_dark(), dark) } else { None };
    a.into_iter().chain(b).reduce(f32::max)
}
