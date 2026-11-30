//! 本地功能：筛选页复用的武器详情绘制（位置 / 宽度可变，显示法术强度）。
//! 原仓库 reforge.rs 只保留 `reforge_mox_filter::...` 接入点。
use super::reforge::{wtype_name, ELEM, STAT};
use super::*;

/// 可指定位置和宽度的武器详情（筛选页用）。
pub(super) fn draw_wdetail_at(w: &mut Workshop, d: &mut Draw, wp: &Wpn, x: f32, width: f32, preview: bool, cap: Option<[f32; 5]>) {
    let y = 150.0;
    d.sprite("MENU_FL_MenuBase", x - 16.0, y - 8.0, width + 32.0, 830.0, 0.9);
    let l = w.lang();
    let stats = w.snap.as_ref().map_or([0; 5], |s| s.stats);
    let banner = ["MENU_FL_Rar_d0", "MENU_FL_Rar_d1", "MENU_FL_Rar_d1", "MENU_FL_Rar_d2"][wp.rar.min(3)];
    d.sprite(banner, x - 10.0, y, width + 20.0, 76.0, 0.9);
    d.text_clip(x + 20.0, y + 10.0, width - 40.0, 26.0, RAR[wp.rar.min(3)], 1.0, &wp.name);
    let mut sub = vec![wtype_name(wp.wtype, l).to_string(), format!("+{}", wp.level), RAR_NAME[l][wp.rar.min(3)].to_string()];
    if !wp.skill.is_empty() {
        sub.push(format!("{}{}", w.t("战技：", "Skill: "), wp.skill));
    }
    sub.push(format!("{}{:.1}", w.t("重量 ", "Weight "), wp.weight));
    d.text_clip(x + 20.0, y + 44.0, width - 40.0, 19.0, DIM, 1.0, &sub.join("  ·  "));
    // 两栏：左 攻击力 + 防御时减伤，右 能力加成 + 必需能力值；列宽随面板宽度自适应
    let cw = (width - 48.0) / 2.0;
    let (ax, bx) = (x + 16.0, x + 32.0 + cw);
    let row = |d: &mut Draw, x: f32, y: f32, label: &str, val: &str, col: [u8; 3]| {
        d.text(x + 12.0, y, 21.0, TEXT, 0.9, label);
        let vw = d.width(val, 21.0);
        d.text(x + cw - 12.0 - vw, y, 21.0, col, 1.0, val);
    };
    let mut ay = y + 96.0;
    let atk_title = w.t("攻击力", "Attack Power");
    w.section(d, ax, ay, cw, atk_title);
    if preview {
        let tx = ax + 4.0 + d.width(atk_title, 22.0) + 5.0;
        d.text(tx, ay, 16.0, GOLD, 1.0, w.t("预览：+5 满超限", "Preview: +5, max overlimit"));
    }
    ay += 40.0;
    for e in 0..5 {
        let (b, bonus) = wp.atk[e];
        let (val, col) = match (b, bonus) {
            (0, _) => ("-".to_string(), DIM),
            (b, 0) => (b.to_string(), TEXT),
            (b, x) if x > 0 => (format!("{b} + {x}"), TEXT),
            (b, x) => (format!("{b} - {}", -x), ERRC),
        };
        row(d, ax, ay, ELEM[l][e], &val, col);
        ay += 30.0;
    }
    row(d, ax, ay, w.t("致命一击", "Critical"), &wp.crit.to_string(), TEXT);
    ay += 30.0;
    if wp.spell > 0.0 {
        row(d, ax, ay, w.t("法术强度", "Spell power"), &format!("{:.1}", wp.spell), TEXT);
        ay += 30.0;
    }
    ay += 16.0;
    w.section(d, ax, ay, cw, w.t("防御时减伤", "Guarded Damage Negation"));
    ay += 40.0;
    for e in 0..5 {
        row(d, ax, ay, ELEM[l][e], &format!("{:.1}", wp.guard[e]), TEXT);
        ay += 30.0;
    }
    row(d, ax, ay, w.t("防御强度", "Guard Boost"), &wp.boost.to_string(), TEXT);
    let mut by = y + 96.0;
    w.section(d, bx, by, cw, w.t("能力加成", "Attribute Scaling"));
    by += 40.0;
    // 每把武器的超限上限不同，单独占一行显示相对原上限的百分比（不带 %）
    let pct = crate::data_mox_filter::overlimit_pct(wp);
    let pv = if pct.abs() >= 0.5 { format!("{:.0}", pct.round()) } else { "-".to_string() };
    row(d, bx, by, w.t("超限", "Overlimit"), &pv, if pct > 0.0 { [240, 200, 80] } else { DIM });
    by += 30.0;
    // 没有预览数值（数值批还没算到这把）时显示当前补正，金色 = 当前已超过原上限（同重铸页）
    let caps = cap.unwrap_or_else(|| wp.cor.map(|c| c.max(0) as f32));
    for s in 0..5 {
        let c = caps[s];
        let v = match (cap, c > 0.0) {
            (_, false) => "-".to_string(),
            (Some(_), true) => format!("{c:.1}"),
            (None, true) => format!("{c:.0}"),
        };
        let over = wp.ocap[s].is_some_and(|o| if cap.is_some() { o[3] > o[2] + 1e-3 } else { o[0] > o[2] + 1e-3 });
        row(d, bx, by, STAT[l][s], &v, if over { [240, 200, 80] } else if c > 0.0 { TEXT } else { DIM });
        by += 30.0;
    }
    by += 16.0;
    w.section(d, bx, by, cw, w.t("必需能力值", "Attributes Required"));
    by += 40.0;
    for s in 0..5 {
        let r = wp.req[s];
        let (v, col) = if r <= 0 { ("-".to_string(), DIM) } else if stats[s] < r { (r.to_string(), ERRC) } else { (r.to_string(), TEXT) };
        row(d, bx, by, STAT[l][s], &v, col);
        by += 30.0;
    }
    let mut fy = ay.max(by) + 46.0;
    w.section(d, ax, fy, width - 32.0, w.t("附加效果", "Passive Effects"));
    fy += 40.0;
    if wp.fx.is_empty() {
        d.text(ax + 12.0, fy, 20.0, DIM, 1.0, "-");
    }
    for t in &wp.fx {
        if fy > y + 790.0 {
            break;
        }
        fy += d.wrapped(ax + 12.0, fy, width - 56.0, 20.0, TEXT, 0.92, t) + 4.0;
    }
}
