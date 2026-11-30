//! 本地功能：装备工坊「筛选」页需要的弃置名单兼容和直接锁定导出。
//! 原仓库 lib.rs 只保留 `lib_mox_filter::...` 接入点。
use super::*;

/// 名单的一行 → (格子, base, 角色名)；正常行和旧坏行都认。
pub(super) fn discard_line(l: &str) -> Option<(i32, u32, &str)> {
    if l.trim().is_empty() || l.starts_with('#') {
        return None;
    }
    let f: Vec<&str> = l.split('\t').collect();
    if f.len() < 4 { return None; }
    let slot = f[0].trim_start_matches('\u{feff}').parse().ok()?;
    // 正常行：格子 <TAB> 0 <TAB> base <TAB> 角色名；
    // 旧坏行：格子 <TAB> 0 <TAB> 角色名 <TAB> base（批量弃置曾写反过）
    if let Ok(base) = f[2].parse() {
        Some((slot, base, f[3]))
    } else {
        Some((slot, f[3].parse().ok()?, f[2]))
    }
}

/// 装备工坊「筛选」页用：直接把某把生成武器锁上 / 解锁（不是切换）。
/// 返回 2 = 状态变了、1 = 本来就是这样、0 = 没做成（dark_core 按 2 计「改了几把」）。
#[unsafe(no_mangle)]
pub extern "C" fn dr_lock_set(_slot: i32, cat: u32, base: u32, mark: u32) -> u32 {
    if cat != 0 || base == 0 { return 0; }
    // 锁定 / 弃置名单第一列是角色存档格，不是背包格；调用方传的背包格不用
    let Some((who, name)) = character() else { return 0 };
    let key = (who, 0u8, base);
    let changed = with_locked(|m| {
        let had = m.contains_key(&key);
        if mark != 0 {
            m.insert(key, name.clone());
        } else {
            m.remove(&key);
        }
        save_locked(m);
        had != (mark != 0)
    });
    if mark != 0 && drop_discard(who, &name, base) {
        log(&format!("锁定：角色格 {who} 编号 {base} 同时取消了弃置"));
    }
    log(&format!("工坊锁定：角色格 {who} 编号 {base}（{name}）{}", if mark != 0 { "锁上" } else { "解锁" }));
    if changed { 2 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discard_lines_accept_legacy_swapped_rows() {
        assert_eq!(discard_line("2\t0\t240010000\t褪色者"), Some((2, 240010000, "褪色者")));
        assert_eq!(discard_line("\u{feff}2\t0\t240010000\t褪色者"), Some((2, 240010000, "褪色者")), "文件开头的 BOM");
        assert_eq!(discard_line("2\t0\t褪色者\t240010000"), Some((2, 240010000, "褪色者")), "旧坏行也认");
        assert_eq!(discard_line("2\t0\t240010000"), None, "缺角色名的不认");
        assert_eq!(discard_line("# 格子\t类别\t编号\t角色名"), None);
        assert_eq!(discard_line("  "), None);
    }
}
