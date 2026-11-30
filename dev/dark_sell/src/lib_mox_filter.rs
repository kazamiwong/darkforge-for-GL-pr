//! 本地功能：装备工坊「筛选」页需要的弃置名单兼容。
//! 原仓库 lib.rs 只保留 `lib_mox_filter::...` 接入点。
use super::*;

/// 名单全文里这个角色（格子 + 角色名）的 base；正常行和旧坏行都认。
pub(super) fn discard_parse(text: &str, slot: i32, name: &str) -> HashSet<u32> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.trim_end_matches('\r').split('\t').collect();
            if f.len() < 4 || f[0].trim_start_matches('\u{feff}').parse::<i32>().ok() != Some(slot) {
                return None;
            }
            // 正常行：格子 <TAB> 0 <TAB> base <TAB> 角色名；
            // 旧坏行：格子 <TAB> 0 <TAB> 角色名 <TAB> base（批量弃置曾写反过）
            if f[3] == name {
                f[2].parse::<u32>().ok()
            } else if f[2] == name {
                f[3].parse::<u32>().ok()
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discard_parse_accepts_legacy_swapped_rows() {
        let t = "0\t0\t1230000\t褪色者\n0\t0\t1240000\t别人\n1\t0\t1250000\t褪色者\n";
        assert_eq!(discard_parse(t, 0, "褪色者"), HashSet::from([1230000]));
        assert_eq!(discard_parse(t, 0, "别人"), HashSet::from([1240000]));
        assert_eq!(discard_parse("0\t0\t褪色者\t1230000\n", 0, "褪色者"), HashSet::from([1230000]), "旧坏行也认");
        assert!(discard_parse("", 0, "褪色者").is_empty());
    }
}
