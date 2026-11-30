//! 本地功能：装备工坊「筛选」页需要的直接锁定导出（单把 / 批量）。
//! 原仓库 lib.rs 只保留 `lib_mox_filter::...` 接入点。
use super::*;
use std::collections::HashSet;

/// 装备工坊「筛选」页用：直接把某把生成武器锁上 / 解锁（不是切换）。
/// 返回 2 = 状态变了、1 = 本来就是这样、0 = 没做成（dark_core 按 2 计「改了几把」）。
/// 第一个参数（背包格）不用：锁定 / 弃置名单第一列是角色存档格，这里自己取
#[unsafe(no_mangle)]
pub extern "C" fn dr_lock_set(_slot: i32, cat: u32, base: u32, mark: u32) -> u32 {
    if cat != 0 || base == 0 { return 0; }
    std::panic::catch_unwind(|| lock_set_many(&[base], mark != 0).first().copied().unwrap_or(0) as u32).unwrap_or(0)
}

/// 批量版（审查 2026-11-30：逐把调 dr_lock_set 时每把都整份重写锁定名单、再读写一遍弃置名单，锁 300 把就是几百次写文件）。
/// bases[0..n] 是武器 base，out[0..n] 写每把的结果（同 dr_lock_set 的 2 / 1 / 0）；返回处理了几把（出错是 0）。
/// 名单只写一次、弃置名单只读写一次
#[unsafe(no_mangle)]
pub extern "C" fn dr_lock_set_many(cat: u32, bases: *const u32, n: u32, mark: u32, out: *mut u8) -> u32 {
    if cat != 0 || bases.is_null() || out.is_null() || n == 0 || n > 4096 { return 0; }
    let ids = unsafe { std::slice::from_raw_parts(bases, n as usize) }.to_vec();
    let Ok(res) = std::panic::catch_unwind(|| lock_set_many(&ids, mark != 0)) else { return 0 };
    let out = unsafe { std::slice::from_raw_parts_mut(out, n as usize) };
    for (o, r) in out.iter_mut().zip(res.iter().chain(std::iter::repeat(&0))) {
        *o = *r;
    }
    n
}

/// 一批 base 锁上 / 解锁：每把 2 = 状态变了、1 = 本来就是这样、0 = 没做成。锁上时顺带取消这些武器的弃置
fn lock_set_many(bases: &[u32], mark: bool) -> Vec<u8> {
    let Some((who, name)) = character() else { return vec![0; bases.len()] };
    let res: Vec<u8> = with_locked(|m| {
        let r = bases.iter().map(|&base| {
            if base == 0 {
                return 0;
            }
            let key = (who, 0u8, base);
            let had = m.contains_key(&key);
            if mark {
                m.insert(key, name.clone());
            } else {
                m.remove(&key);
            }
            if had != mark { 2 } else { 1 }
        }).collect::<Vec<u8>>();
        if r.contains(&2) {
            save_locked(m);
        }
        r
    });
    let cleared = if mark { drop_discard_many(who, &name, &bases.iter().copied().filter(|&b| b != 0).collect()) } else { 0 };
    let changed = res.iter().filter(|&&r| r == 2).count();
    log(&format!("工坊锁定：角色格 {who}（{name}）{} {changed} / {} 把{}", if mark { "锁上" } else { "解锁" }, bases.len(),
        if cleared > 0 { format!("，同时取消弃置 {cleared} 把") } else { String::new() }));
    res
}

/// 把这个角色的这几把武器从弃置名单删掉（锁定即取消弃置），读写一次；返回删了几条
fn drop_discard_many(slot: i32, name: &str, bases: &HashSet<u32>) -> usize {
    if bases.is_empty() {
        return 0;
    }
    let p = lock_file().with_file_name("discard_items.txt");
    let Ok(text) = fs::read_to_string(&p) else { return 0 };
    let mut out = String::from("# 格子\t类别（0 武器）\t编号（生成武器的 base = 参数行 id / 10000 * 10000）\t角色名\n");
    let mut hit = 0;
    for l in text.lines().map(|l| l.trim_end_matches('\r')) {
        if l.trim().is_empty() || l.starts_with('#') {
            continue;
        }
        if discard_line(l).is_some_and(|(s, b, n)| s == slot && n == name && bases.contains(&b)) {
            hit += 1;
            continue;
        }
        out.push_str(l);
        out.push('\n');
    }
    if hit == 0 {
        return 0;
    }
    *DISCARDED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let tmp = p.with_extension("txt.tmp");
    if fs::write(&tmp, out).and_then(|_| fs::rename(&tmp, &p)).is_err() {
        log(&format!("弃置名单写不进 {}", p.display()));
        return 0;
    }
    hit
}

