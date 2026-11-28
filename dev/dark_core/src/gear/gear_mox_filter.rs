//! 本地功能：装备工坊「筛选」页用到的弃置 / 锁定名单读写与批量操作。
//! 原仓库 gear.rs 只保留 `gear_mox_filter::...` 接入点。
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{s, w};

use super::*;

/// 名单的一行 → (格子, base, 角色名)。兼容旧版把角色名和 base 写反的坏行。
pub(super) fn discard_fields(l: &str) -> Option<(i32, u32, &str)> {
    let f: Vec<&str> = l.trim_end_matches('\r').split('\t').collect();
    if f.len() < 4 { return None; }
    let slot = f[0].trim_start_matches('\u{feff}').parse::<i32>().ok()?;
    if let Ok(base) = f[2].parse::<u32>() {
        Some((slot, base, f[3]))
    } else if let Ok(base) = f[3].parse::<u32>() {
        Some((slot, base, f[2]))
    } else {
        None
    }
}

/// 生成一行正确格式的弃置记录：格子 <TAB> 0 <TAB> base <TAB> 角色名
pub(super) fn discard_row(who: &(i32, String), base: u32) -> String {
    format!("{}\t0\t{}\t{}", who.0, base, who.1)
}

/// 名单全文（没有这个文件就是空的）。读到旧坏行就顺手改正写回。
pub(super) fn discard_text() -> String {
    let p = data_dir().join(DISCARD_FILE);
    let raw = fs::read_to_string(&p).unwrap_or_default();
    if raw.is_empty() { return raw; }
    let mut keep: Vec<String> = Vec::new();
    let mut fixed = false;
    for l in raw.lines() {
        let l = l.trim_end_matches('\r');
        if l.trim().is_empty() || l.starts_with('#') { continue; }
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() >= 4 && f[2].parse::<u32>().is_err() && f[3].parse::<u32>().is_ok() {
            keep.push(format!("{}\t{}\t{}\t{}", f[0], f[1], f[3], f[2]));
            fixed = true;
        } else {
            keep.push(l.to_string());
        }
    }
    if !fixed { return raw; }
    discard_save(&keep);
    let mut out = String::from("# 格子\t类别（0 武器）\t编号（生成武器的 base = 参数行 id / 10000 * 10000）\t角色名\n");
    for l in keep {
        out.push_str(&l);
        out.push('\n');
    }
    out
}

/// 名单里这个角色的 base 编号
pub(super) fn discard_keys(text: &str, who: &(i32, String)) -> HashSet<u32> {
    text.lines()
        .filter_map(|l| {
            let (slot, base, name) = discard_fields(l)?;
            (slot == who.0 && name == who.1).then_some(base)
        })
        .collect()
}

/// 按当前名单算出改完后的行数与真正变化的 base。
/// 取消时先把已有 base 记进 have，再删行；否则 have 为空，会把“取消”误判成“本来没变”。
pub(super) fn discard_apply_lines(text: &str, who: &(i32, String), bases: &[u32], mark: bool) -> (Vec<String>, Vec<u32>) {
    let (mut keep, mut have) = (Vec::new(), HashSet::new());
    for l in text.lines().map(|l| l.trim_end_matches('\r').to_string()) {
        if l.trim().is_empty() || l.starts_with('#') { continue; }
        let Some((slot, b, name)) = discard_fields(&l) else { keep.push(l); continue };
        if slot == who.0 && name == who.1 {
            have.insert(b);
            if !mark && bases.contains(&b) { continue; }
        }
        keep.push(l);
    }
    let changed: Vec<u32> = if mark {
        let mut changed = Vec::new();
        for b in bases {
            if have.insert(*b) {
                keep.push(discard_row(who, *b));
                changed.push(*b);
            }
        }
        changed
    } else {
        bases.iter().copied().filter(|b| have.contains(b)).collect()
    };
    (keep, changed)
}

/// 批量弃置 / 取消弃置：一次读名单、一次写回；穿着的、锁定的、不在背包里的跳过。
pub(in crate::gear) fn discard_set_apply(d: &Defs, st: &St, pgd: &PlayerGameData, who: &(i32, String), ids: &[u32], mark: bool) -> Result<([String; 2], Vec<u32>, bool), [String; 2]> {
    let e = |zh: &str, en: &str| [zh.to_string(), en.to_string()];
    let locked = st.who.as_ref().map(|w| locked_keys(&rec_read(LOCK_FILE).unwrap_or_default(), w)).unwrap_or_default();
    let (eq, _) = equipped(pgd);
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    let mut skipped = 0usize;
    for &k in ids {
        let Some((_slot, base, pid)) = weapon_slot_base(d, st, pgd, k) else { skipped += 1; continue };
        if eq.contains(&pid) || locked.contains(&(0, base)) { skipped += 1; continue; }
        pairs.push((k, base));
    }
    if pairs.is_empty() {
        return Err(e("没有可以弃置的武器（穿着的、锁定的不算）", "No armaments can be marked (worn and locked ones don't count)"));
    }
    let mut bases: Vec<u32> = Vec::new();
    for &(_, b) in &pairs { if !bases.contains(&b) { bases.push(b); } }
    let (keep, changed_bases) = discard_apply_lines(&discard_text(), who, &bases, mark);
    if changed_bases.is_empty() {
        return Err(e("这些武器的弃置标记本来还没变", "The discard marks were already up to date"));
    }
    discard_save(&keep);
    let changed = changed_bases.len();
    log(&format!("批量弃置：{} {} {changed} 把，跳过 {} 把", who.1, if mark { "标记" } else { "取消" }, skipped));
    let changed_ids: Vec<u32> = pairs.iter().filter(|(_, b)| changed_bases.contains(b)).map(|(k, _)| *k).collect();
    let tail = if skipped > 0 { format!("（跳过 {} 把）", skipped) } else { String::new() };
    let msg = if mark {
        [format!("已弃置 {changed} 把{tail}"), format!("{changed} armaments marked as discarded{tail}")]
    } else {
        [format!("已取消弃置 {changed} 把{tail}"), format!("{changed} armaments unmarked{tail}")]
    };
    Ok((msg, changed_ids, mark))
}

static LOCK_SET_FN: AtomicUsize = AtomicUsize::new(0);

/// 调 dark_lock 的导出：它自己有内存缓存，必须让它改，不能只写文件。
fn lock_set_call(slot: i32, base: u32, mark: bool) -> u32 {
    type F = unsafe extern "C" fn(i32, u32, u32, u32) -> u32;
    let mut f = LOCK_SET_FN.load(Ordering::Relaxed);
    if f == 0 {
        let Ok(m) = (unsafe { GetModuleHandleW(w!("dark_lock.dll")) }) else { return 0 };
        let Some(p) = (unsafe { GetProcAddress(m, s!("dr_lock_set")) }) else { return 0 };
        f = p as usize;
        LOCK_SET_FN.store(f, Ordering::Relaxed);
    }
    let f: F = unsafe { std::mem::transmute::<usize, F>(f) };
    unsafe { f(slot, 0, base, mark as u32) }
}

/// 名单按 base 存，界面按配方序号更新；同 base 的多把都要回，且不能重复。
fn ids_of_bases(pairs: &[(u32, u32)], bases: &[u32]) -> Vec<u32> {
    let want: HashSet<u32> = bases.iter().copied().collect();
    let mut seen = HashSet::new();
    pairs.iter().filter(|(_, b)| want.contains(b)).filter_map(|(k, _)| seen.insert(*k).then_some(*k)).collect()
}

/// 批量锁定 / 取消锁定：每把都交给 dark_lock 的导出（它会顺带取消弃置），一次汇总结果。
/// 返回 (结果文字, 锁定状态真正变化的武器序号, 被顺带取消弃置的武器序号)。
pub(in crate::gear) fn lock_set_apply(d: &Defs, st: &St, pgd: &PlayerGameData, who: &(i32, String), ids: &[u32], mark: bool) -> Result<([String; 2], Vec<u32>, Vec<u32>), [String; 2]> {
    let e = |zh: &str, en: &str| [zh.to_string(), en.to_string()];
    let disc_before = if mark { discard_keys(&discard_text(), who) } else { HashSet::new() };
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    let mut bases: Vec<u32> = Vec::new();
    let mut skipped = 0usize;
    for &k in ids {
        let Some((_slot, base, _)) = weapon_slot_base(d, st, pgd, k) else { skipped += 1; continue };
        pairs.push((k, base));
        if !bases.contains(&base) { bases.push(base); }
    }
    if pairs.is_empty() {
        return Err(e("没有可以锁定的武器（不在背包里的不算）", "No armaments can be locked (ones outside the inventory don't count)"));
    }
    let mut changed_bases: Vec<u32> = Vec::new();
    for base in &bases {
        match lock_set_call(0, *base, mark) {
            2 => changed_bases.push(*base),
            1 => {}
            _ => skipped += 1,
        }
    }
    let cleared_bases: Vec<u32> = if mark {
        let after = discard_keys(&discard_text(), who);
        disc_before.iter().copied().filter(|b| bases.contains(b) && !after.contains(b)).collect()
    } else {
        Vec::new()
    };
    if changed_bases.is_empty() && cleared_bases.is_empty() {
        return Err(e("没有改成锁定状态（dark_lock 没加载，或者状态本来就没变）", "Nothing was locked (dark_lock isn't loaded, or the state was already up to date)"));
    }
    let changed_ids = ids_of_bases(&pairs, &changed_bases);
    let discard_ids = ids_of_bases(&pairs, &cleared_bases);
    let changed = changed_bases.len();
    log(&format!("批量锁定：{} {} {} 把，跳过 {} 把", who.1, if mark { "锁上" } else { "解锁" }, changed, skipped));
    let tail = if skipped > 0 { format!("（跳过 {} 把）", skipped) } else { String::new() };
    let msg = if mark {
        if changed == 0 {
            [format!("已取消弃置 {} 把{tail}", cleared_bases.len()), format!("{} discard marks cleared{tail}", cleared_bases.len())]
        } else {
            let extra = if cleared_bases.is_empty() { String::new() } else { format!("（同时取消弃置 {} 把）", cleared_bases.len()) };
            [format!("已锁定 {changed} 把{extra}{tail}"), format!("{changed} armaments locked{extra}{tail}")]
        }
    } else {
        [format!("已解锁 {changed} 把{tail}"), format!("{changed} armaments unlocked{tail}")]
    };
    Ok((msg, changed_ids, discard_ids))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discard_keys_need_slot_and_name() {
        let t = "# 格子\t类别\t编号\t角色名\r\n2\t0\t240010000\t褪色者\r\n2\t0\t240020000\t别人\n3\t0\t240030000\t褪色者\n2\t0\t240040000\n";
        let me = (2, "褪色者".to_string());
        assert_eq!(discard_keys(t, &me), HashSet::from([240010000]));
        assert_eq!(discard_keys(t, &(2, "别人".into())), HashSet::from([240020000]));
        assert_eq!(discard_fields("\u{feff}2\t0\t1\t褪色者"), Some((2, 1, "褪色者")), "文件开头带 BOM 也认");
        assert_eq!(discard_fields("2\t0\t1"), None);
    }

    #[test]
    fn discard_fields_tolerate_swapped_legacy_rows() {
        assert_eq!(discard_fields("2\t0\t240010000\t褪色者"), Some((2, 240010000, "褪色者")));
        assert_eq!(discard_fields("2\t0\t褪色者\t240010000"), Some((2, 240010000, "褪色者")), "旧坏行也按角色+base认");
        assert_eq!(discard_keys("2\t0\t褪色者\t240010000\n", &(2, "褪色者".into())), HashSet::from([240010000]));
        assert_eq!(discard_row(&(2, "褪色者".into()), 240010000), "2\t0\t240010000\t褪色者");
    }

    #[test]
    fn batch_discard_cancel_reports_changed_bases() {
        let who = (2, "褪色者".to_string());
        let text = "# 格子\t类别\t编号\t角色名\n2\t0\t240010000\t褪色者\n2\t0\t240020000\t褪色者\n3\t0\t240030000\t褪色者\n";
        let (keep, changed) = discard_apply_lines(text, &who, &[240010000, 240020000, 240030000], false);
        assert_eq!(changed, vec![240010000, 240020000]);
        assert_eq!(keep, vec!["3\t0\t240030000\t褪色者"]);

        let (keep, changed) = discard_apply_lines(text, &who, &[240010000, 240040000], true);
        assert_eq!(changed, vec![240040000]);
        assert!(keep.iter().any(|l| l == "2\t0\t240040000\t褪色者"));
    }
}
