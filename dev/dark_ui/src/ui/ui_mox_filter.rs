//! 本地功能：装备工坊「筛选」页。原仓库文件只保留 `ui_mox_filter::...` 接入点。
//! 按数值 / 类别 / 词条筛武器，按选中条件排序，结果里弃置、锁定、跳转。
//! 数值来自 dark_core 的 m 批处理（当前 + 预览 +5 满超限两套），没算完之前不筛、也不收操作。
use super::reforge::wtype_name;
use super::*;
use crate::data::Metrics;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

pub(super) const F_CONDS: usize = 31;
pub(super) const F_VIS: usize = 9;
const F_ROWS: f32 = 56.0;
const RESULT_VIS: usize = LIST_VIS;

/// 排序是独立按钮，不和筛选单项共用编号：0 获取时间，9 异常累计值，其余 1..32 对应筛选单项。
const SORT_N: usize = 33;
const SORT_VIS: usize = 12;
const SORT_NAMES: [[&str; SORT_N]; 2] = [[
    "获取时间", "稀有度", "超限", "武器类别", "具体类型", "武器词条", "强攻", "流派 / 常驻", "异常类别", "异常累计值",
    "锁定", "弃置", "重量", "强化等级", "物理·基础", "魔力·基础", "火·基础", "雷·基础", "圣·基础",
    "物理·加成", "魔力·加成", "火·加成", "雷·加成", "圣·加成", "总攻击",
    "力气上限", "灵巧上限", "智力上限", "信仰上限", "感应上限", "法术强度", "防御减伤", "防御强度",
], [
    "Acquired", "Rarity", "Overlimit", "Weapon class", "Weapon type", "Special effect", "Assault", "School / passive", "Status", "Status buildup",
    "Locked", "Discarded", "Weight", "Upgrade level", "Physical·base", "Magic·base", "Fire·base", "Thunder·base", "Holy·base",
    "Physical·bonus", "Magic·bonus", "Fire·bonus", "Thunder·bonus", "Holy·bonus", "Total attack",
    "Str cap", "Dex cap", "Int cap", "Fai cap", "Arc cap", "Spell power", "Guarded negation", "Guard boost",
]];

const STATUS_NAMES: [[&str; 7]; 2] = [
    ["出血", "中毒", "腐败", "冻伤", "睡眠", "死亡", "发狂"],
    ["Bleed", "Poison", "Rot", "Frostbite", "Sleep", "Death blight", "Madness"],
];
const CAT_NAMES: [[&str; 4]; 2] = [["全部", "近战", "远程 / 法器", "盾牌"], ["All", "Melee", "Ranged / Catalysts", "Shields"]];
const STAT_NAMES: [[&str; 5]; 2] = [["力气", "灵巧", "智力", "信仰", "感应"], ["Str", "Dex", "Int", "Fai", "Arc"]];
const ELEM_NAMES: [[&str; 5]; 2] = [["物理", "魔力", "火", "雷", "圣"], ["Physical", "Magic", "Fire", "Lightning", "Holy"]];

fn any_name(l: usize) -> String {
    if l == 0 { "不限".into() } else { "Any".into() }
}

/// 实际词条文本：中文“免疫力、健壮度、理智度、抗死度＋40”，英文按逗号拆成
/// “Immunity” / “Robustness” / “Focus and Vitality +40”；按清理后的名字屏蔽。
const BLOCKED_SCHOOL: [&[&str]; 2] = [
    &["免疫力、健壮度、理智度、抗死度"],
    &["Immunity", "Robustness", "Focus and Vitality"],
];

/// 流派 / 常驻：去掉括号及括号内文字，并去掉 +/＋ 及其后的数值、百分号。
fn clean_school(raw: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '(' | '（' => depth += 1,
            ')' | '）' => { if depth > 0 { depth -= 1; } }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    if let Some(p) = out.find(['+', '＋']) {
        out.truncate(p);
    }
    out.trim().to_string()
}

fn school_values(m: &Metrics, l: usize) -> Vec<String> {
    m.res.iter().map(|x| clean_school(x))
        .filter(|x| !x.is_empty() && !BLOCKED_SCHOOL[l.min(1)].contains(&x.as_str()))
        .collect()
}

/// 一次快照共用的三份去重列表：具体类型 / 武器词条 / 流派。
/// 原来排序比较器里每比一次、逐武器匹配里每把都现算一份，878 件武器时是平方级开销（审查报告 F2）。
#[derive(Clone, Default)]
struct DedupLists {
    types: Vec<u16>,
    specs: Vec<String>,
    schools: Vec<String>,
}

impl DedupLists {
    fn build(s: &Snap, l: usize) -> Self {
        let mut types: Vec<u16> = s.weapons.iter().map(|x| x.wtype).collect();
        types.sort_unstable();
        types.dedup();
        let mut specs: Vec<String> = s.weapons.iter().filter(|x| !x.spec.is_empty()).map(|x| x.spec.clone()).collect();
        specs.sort();
        specs.dedup();
        let mut schools: Vec<String> = s.metrics.values().flat_map(|m| school_values(m, l)).collect();
        schools.sort();
        schools.dedup();
        Self { types, specs, schools }
    }
}

/// 绘制一帧筛选页要用的少量快照数据：整包克隆在 3000 件满额时每帧 2–3MB 不可接受（审查报告 F2 满额评估），
/// 绘制前只抽画得到的行
#[derive(Default)]
struct FilterFrame {
    /// 结果列表行：(列表行号, 武器)。可见窗口 ± 预加载余量
    rows: Vec<(usize, Wpn)>,
    /// 详情行的武器与数值；没选中或没有数值 = None
    detail: Option<(Wpn, Metrics)>,
    /// 已有数值的武器数（左栏「武器数量」）
    count: usize,
    /// 数值状态：None = 没有快照，Some(false) = 还没算完，Some(true) = 算完（左栏按钮文案用）
    metrics_done: Option<bool>,
    /// 选项行用的去重列表（缓存命中时带上；没赶上 = 空，那一帧显示「（无）」即可）。Arc：绘制帧只加引用计数，不克隆列表
    lists: Arc<DedupLists>,
}

fn cat_of(t: u16) -> usize {
    match t { 50..=61 => 2, 65 | 67 | 69 | 90 => 3, _ => 1 }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum Kind {
    #[default]
    Rarity,
    /// 这把武器自己的超限百分比（和详情栏「超限」行同一数值）
    Overlimit,
    Wcat,
    Wtype,
    Spec,
    Assault,
    School,
    Status,
    Locked,
    Discard,
    Weight,
    Level,
    PhysB,
    MagicB,
    FireB,
    ThunderB,
    HolyB,
    PhysA,
    MagicA,
    FireA,
    ThunderA,
    HolyA,
    TotalAtk,
    CapStr,
    CapDex,
    CapInt,
    CapFai,
    CapArc,
    SpellPower,
    Guard,
    Boost,
}

impl Kind {
    fn shield_only(self) -> bool {
        matches!(self, Kind::Guard | Kind::Boost)
    }
    fn category(self) -> bool {
        matches!(self, Kind::Spec | Kind::School | Kind::Status)
    }
    /// 用「不限 / 选项」切换的条件，不是数值阈值
    fn uses_idx(self) -> bool {
        matches!(self, Kind::Rarity | Kind::Wcat | Kind::Wtype | Kind::Assault | Kind::Locked | Kind::Discard)
    }
    fn numeric(self) -> bool {
        !self.category() && !self.uses_idx()
    }
    fn step(self) -> f32 {
        match self {
            Kind::Weight => 0.5,
            Kind::Level | Kind::Overlimit => 1.0,
            Kind::CapStr | Kind::CapDex | Kind::CapInt | Kind::CapFai | Kind::CapArc => 5.0,
            Kind::Guard | Kind::Boost => 5.0,
            Kind::SpellPower => 100.0,
            Kind::PhysA | Kind::MagicA | Kind::FireA | Kind::ThunderA | Kind::HolyA | Kind::TotalAtk => 100.0,
            _ => 10.0,
        }
    }
    fn label(self, l: usize, _codex: &Codex) -> String {
        let t = |zh: &str, en: &str| if l == 0 { zh } else { en }.to_string();
        match self {
            Kind::Rarity => t("稀有度", "Rarity"),
            Kind::Overlimit => t("超限", "Overlimit"),
            Kind::Wcat => t("武器类别", "Weapon class"),
            Kind::Wtype => t("具体类型", "Weapon type"),
            Kind::Spec => t("武器词条", "Special effect"),
            Kind::Assault => t("强攻", "Assault"),
            Kind::School => t("流派 / 常驻", "School / passive"),
            Kind::Status => t("异常类别", "Status"),
            Kind::Locked => t("锁定", "Locked"),
            Kind::Discard => t("弃置", "Discarded"),
            Kind::Weight => t("重量", "Weight"),
            Kind::Level => t("强化等级", "Upgrade level"),
            Kind::PhysB | Kind::PhysA => format!("{}{}", ELEM_NAMES[l][0], if matches!(self, Kind::PhysB) { t("·基础", "·base") } else { t("·加成", "·bonus") }),
            Kind::MagicB | Kind::MagicA => format!("{}{}", ELEM_NAMES[l][1], if matches!(self, Kind::MagicB) { t("·基础", "·base") } else { t("·加成", "·bonus") }),
            Kind::FireB | Kind::FireA => format!("{}{}", ELEM_NAMES[l][2], if matches!(self, Kind::FireB) { t("·基础", "·base") } else { t("·加成", "·bonus") }),
            Kind::ThunderB | Kind::ThunderA => format!("{}{}", ELEM_NAMES[l][3], if matches!(self, Kind::ThunderB) { t("·基础", "·base") } else { t("·加成", "·bonus") }),
            Kind::HolyB | Kind::HolyA => format!("{}{}", ELEM_NAMES[l][4], if matches!(self, Kind::HolyB) { t("·基础", "·base") } else { t("·加成", "·bonus") }),
            Kind::TotalAtk => t("总攻击", "Total attack"),
            Kind::CapStr | Kind::CapDex | Kind::CapInt | Kind::CapFai | Kind::CapArc => {
                let i = match self { Kind::CapStr => 0, Kind::CapDex => 1, Kind::CapInt => 2, Kind::CapFai => 3, _ => 4 };
                format!("{}{}", STAT_NAMES[l][i], t("上限", " cap"))
            }
            Kind::SpellPower => t("法术强度", "Spell power"),
            Kind::Guard => t("防御减伤", "Guarded negation"),
            Kind::Boost => t("防御强度", "Guard boost"),
        }
    }
}

fn all_kinds() -> Vec<Kind> {
    vec![
        Kind::Rarity, Kind::Overlimit, Kind::Wcat, Kind::Wtype, Kind::Spec, Kind::Assault, Kind::School, Kind::Status, Kind::Locked, Kind::Discard,
        Kind::Weight, Kind::Level,
        Kind::PhysB, Kind::MagicB, Kind::FireB, Kind::ThunderB, Kind::HolyB,
        Kind::PhysA, Kind::MagicA, Kind::FireA, Kind::ThunderA, Kind::HolyA,
        Kind::TotalAtk,
        Kind::CapStr, Kind::CapDex, Kind::CapInt, Kind::CapFai, Kind::CapArc,
        Kind::SpellPower, Kind::Guard, Kind::Boost,
    ]
}

/// 排序菜单编号 → 对应筛选单项；0 = 获取时间、9 = 异常累计值都不是筛选单项。
fn sort_kind(sort: usize) -> Option<Kind> {
    match sort {
        1 => Some(Kind::Rarity),
        2 => Some(Kind::Overlimit),
        3 => Some(Kind::Wcat),
        4 => Some(Kind::Wtype),
        5 => Some(Kind::Spec),
        6 => Some(Kind::Assault),
        7 => Some(Kind::School),
        8 => Some(Kind::Status),
        10 => Some(Kind::Locked),
        11 => Some(Kind::Discard),
        12 => Some(Kind::Weight),
        13 => Some(Kind::Level),
        14 => Some(Kind::PhysB),
        15 => Some(Kind::MagicB),
        16 => Some(Kind::FireB),
        17 => Some(Kind::ThunderB),
        18 => Some(Kind::HolyB),
        19 => Some(Kind::PhysA),
        20 => Some(Kind::MagicA),
        21 => Some(Kind::FireA),
        22 => Some(Kind::ThunderA),
        23 => Some(Kind::HolyA),
        24 => Some(Kind::TotalAtk),
        25 => Some(Kind::CapStr),
        26 => Some(Kind::CapDex),
        27 => Some(Kind::CapInt),
        28 => Some(Kind::CapFai),
        29 => Some(Kind::CapArc),
        30 => Some(Kind::SpellPower),
        31 => Some(Kind::Guard),
        32 => Some(Kind::Boost),
        _ => None,
    }
}

// 「保存筛选」预设：本批次版本固定为 1.0.0，换结构时由用户决定是否升版本。
const PRESET_VERSION: &str = "1.0.0";
const TIP_SECONDS: f32 = 1.5;

fn preset_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join("EldenRing").join("DarkReforged").join("角色记录").join("filter_preset.txt"))
        .unwrap_or_else(|| crate::root().join("dll").join("dark_ui").join("filter_preset.txt"))
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('\\') => out.push('\\'),
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(x) => { out.push('\\'); out.push(x); }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_bool(s: &str) -> Option<bool> {
    match s { "0" => Some(false), "1" => Some(true), _ => None }
}

fn serialize_preset(f: &FilterState) -> String {
    let mut s = format!(
        "v\t{}\nand\t{}\npreview\t{}\nsort_item\t{}\nsort_asc\t{}\n",
        PRESET_VERSION, u8::from(f.and), u8::from(f.preview), f.sort, u8::from(f.asc)
    );
    for c in &f.conds {
        s.push_str(&format!(
            "cond\t{}\t{}\t{}\t{}\t{}\t{}",
            format!("{:?}", c.kind), u8::from(c.on), u8::from(c.ge), c.num.to_bits(), c.num2.to_bits(), c.idx
        ));
        for v in &c.set {
            s.push('\t');
            s.push_str(&esc(v));
        }
        s.push('\n');
    }
    s
}

fn parse_preset(text: &str) -> Option<(bool, bool, usize, bool, Vec<Cond>)> {
    let head = format!("v\t{PRESET_VERSION}");
    let mut lines = text.lines();
    if lines.next() != Some(head.as_str()) { return None; }
    let (mut and, mut preview, mut sort, mut asc) = (false, false, 0usize, false);
    let mut cond_fields: Vec<Vec<&str>> = Vec::new();
    for line in lines {
        let mut it = line.split('\t');
        match it.next()? {
            "and" => and = parse_bool(it.next()?)?,
            "preview" => preview = parse_bool(it.next()?)?,
            "sort_item" => sort = it.next()?.parse().ok()?,
            "sort_asc" => asc = parse_bool(it.next()?)?,
            "cond" => cond_fields.push(it.collect()),
            _ => {}
        }
    }
    let mut conds: Vec<Option<Cond>> = vec![None; F_CONDS];
    for fields in cond_fields {
        if fields.len() < 6 { return None; }
        let kind = all_kinds().into_iter().find(|k| format!("{:?}", k) == fields[0])?;
        let slot = all_kinds().iter().position(|k| *k == kind)?;
        // 手改坏的预设里可能有 NaN / 无穷：NaN 不等于自己，条件比较永远「变了」，每帧都要重筛
        let fin = |s: &str| -> Option<f32> { Some(f32::from_bits(s.parse().ok()?)).filter(|x| x.is_finite()) };
        conds[slot] = Some(Cond {
            kind,
            on: parse_bool(fields[1])?,
            ge: parse_bool(fields[2])?,
            num: fin(fields[3])?,
            num2: fin(fields[4])?,
            idx: fields[5].parse().ok()?,
            set: fields[6..].iter().map(|x| unesc(x)).collect(),
        });
    }
    if conds.iter().any(Option::is_none) { return None; }
    Some((and, preview, sort.min(SORT_N - 1), asc, conds.into_iter().flatten().collect()))
}

fn set_tip(w: &mut Workshop, ok: bool, text: String) {
    w.filter_tip = Some((ok, text, TIP_SECONDS));
}

fn save_filter(w: &mut Workshop) {
    w.f.ensure();
    let path = preset_path();
    // 先写 .tmp 再换名（照弃置名单 discard_save 的写法）：写到一半失败不会留下半个文件（审查报告 F6）
    let tmp = path.with_extension("txt.tmp");
    let ok = path.parent()
        .and_then(|p| fs::create_dir_all(p).ok())
        .and_then(|_| fs::write(&tmp, serialize_preset(&w.f)).ok())
        .and_then(|_| fs::rename(&tmp, &path).ok())
        .is_some();
    // 诊断日志：预设保存结果，供导出诊断包还原玩家当时的筛选与排序设置。
    crate::dlog(&format!("filter preset save ok={} sort_item={} asc={}", ok as u8, w.f.sort, w.f.asc));
    let msg = if ok { w.t("当前筛选已保存", "Filter saved").to_string() } else { w.t("保存筛选失败", "Failed to save filter").to_string() };
    set_tip(w, ok, msg);
}

fn load_filter(w: &mut Workshop) {
    let ok = if let Some((and, preview, sort, asc, conds)) = fs::read_to_string(preset_path()).ok()
        .as_deref().and_then(parse_preset) {
        w.f.and = and;
        w.f.preview = preview;
        w.f.sort = sort;
        w.f.asc = asc;
        w.f.conds = conds;
        for c in &mut w.f.conds {
            // 具体类型 / 武器词条 / 流派按存的值认（下次筛选时按值找序号），别的条件不用 set
            if by_value(c.kind) { c.set.truncate(1); } else { c.set.clear(); }
        }
        w.f.csel = 0;
        w.f.ctop = 0;
        w.f.top = 0;
        w.f.rsel = 0;
        w.f.sort_menu = None;
        true
    } else {
        // 没有预设或读不懂：当前条件留着（以前直接恢复默认，没保存的条件就丢了）
        false
    };
    let on = w.f.conds.iter().filter(|c| c.on).count();
    // 诊断日志：预设加载结果与生效条件数，用于区分加载失败和加载后条件不符。
    crate::dlog(&format!("filter preset load ok={} sort_item={} asc={} on={}", ok as u8, w.f.sort, w.f.asc, on));
    let msg = if ok { w.t("已加载筛选", "Filter loaded").to_string() }
        else { w.t("没有找到保存的筛选", "No saved filter found").to_string() };
    set_tip(w, ok, msg);
    w.refresh_views();
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Cond {
    kind: Kind,
    on: bool,
    ge: bool,
    /// 主阈值（左）
    num: f32,
    /// 预设格式兼容保留，恒 -1，不再使用：31 项筛选每项只有一个阈值（用户 2026-11-29 复核确认，
    /// 旧版行内第二阈值判定为编写错误已删；字段留着是为了 1.0.0 预设格式不变）
    num2: f32,
    /// 具体类型 / 武器词条 / 流派选中的值（set[0]：类型编号 / 词条的键 / 流派名）。这三样的选项列表按当前背包现排，
    /// 换快照、换角色后序号会指到别的值，所以匹配认值、序号每次筛选时按值重新找（审查 2026-11-30）；别的条件不用
    set: Vec<String>,
    /// 单选项（稀有度、类别、具体类型等）
    idx: usize,
}

/// 选项会随背包变的条件：存值不存序号（Cond::set）
fn by_value(k: Kind) -> bool {
    matches!(k, Kind::Wtype | Kind::Spec | Kind::School)
}

/// 选项序号 → 值（具体类型 0 是「不限」，没有值）
fn choice_value(k: Kind, idx: usize, lists: &DedupLists) -> Option<String> {
    match k {
        Kind::Wtype => idx.checked_sub(1).and_then(|i| lists.types.get(i)).map(|t| t.to_string()),
        Kind::Spec => lists.specs.get(idx).cloned(),
        Kind::School => lists.schools.get(idx).cloned(),
        _ => None,
    }
}

/// 值 → 现在的选项序号；列表里没有了 = None
fn value_pos(k: Kind, v: &str, lists: &DedupLists) -> Option<usize> {
    match k {
        Kind::Wtype => v.parse::<u16>().ok().and_then(|t| lists.types.iter().position(|&x| x == t)).map(|p| p + 1),
        Kind::Spec => lists.specs.iter().position(|x| x == v),
        Kind::School => lists.schools.iter().position(|x| x == v),
        _ => None,
    }
}

impl Default for Cond {
    fn default() -> Self {
        Cond { kind: Kind::Rarity, on: false, ge: true, num: 0.0, num2: -1.0, set: Vec::new(), idx: 0 }
    }
}

#[derive(Clone, PartialEq, Default, Debug)]
pub(super) struct FilterKey {
    and: bool,
    preview: bool,
    conds: Vec<Cond>,
    sort: usize,
    asc: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Focus {
    /// 左栏顶部按钮：开始筛选 / 保存筛选 / 预览 / 加载筛选 / 排序 / 倒序 / 同时生效 / 全清
    Tool,
    Cond,
    Result,
    Act,
}

impl Default for Focus {
    fn default() -> Self { Focus::Cond }
}

#[derive(Default)]
pub(crate) struct FilterState {
    and: bool,

    preview: bool,
    conds: Vec<Cond>,
    /// 条件行选中（0..F_CONDS）
    pub(super) csel: usize,
    pub(super) ctop: usize,
    /// 结果列表选中
    pub(super) rsel: usize,
    pub(super) top: usize,
    sort: usize,
    asc: bool,
    sort_menu: Option<usize>,
    sort_top: usize,
    focus: Focus,
    /// 左栏顶部按钮的选中项（0..7）
    tool: usize,
    act: usize,
    pub(super) pending: Option<usize>,
    pub(super) confirm_t: f32,
    pub(super) metrics_asked: bool,
    /// 玩家是否按过「开始筛选」。每次打开装备工坊随 FilterState::default 重置；
    /// 同一工坊会话里换快照不清，避免误切到筛选页就自动算全部武器。
    pub(super) metrics_confirmed: bool,
    /// 去重列表缓存（具体类型 / 武器词条 / 流派），按快照代数存：选项绘制每帧要用，现算是每帧 878 件的重复劳动
    lists_cache: Option<(u64, Arc<DedupLists>)>,
    /// 上次算筛选结果时的 (快照代数, 条件)：只在筛选页、这两样变了才重算（审查 2026-11-30：以前任何一页打字、
    /// 每个增量包都在全部武器上重筛重排一遍）
    view_key: Option<(u64, FilterKey)>,
}

impl FilterState {
    pub(super) fn key(&self) -> FilterKey {
        FilterKey { and: self.and, preview: self.preview, conds: self.conds.clone(), sort: self.sort, asc: self.asc }
    }

    fn ensure(&mut self) {
        if self.conds.len() != F_CONDS {
            self.and = true;
            self.conds = all_kinds().into_iter().map(|kind| Cond { kind, ..Cond::default() }).collect();
        }
    }

    pub(super) fn toggle_and(&mut self) {
        self.and = !self.and;
    }
    pub(super) fn toggle_preview(&mut self) { self.preview = !self.preview; }

    /// 玩家按「开始筛选」：允许数值批发起；同一工坊会话只认一次。
    pub(super) fn confirm_metrics(&mut self) { self.metrics_confirmed = true; }

    pub(super) fn toggle_enable(&mut self, i: usize) {
        self.ensure();
        if let Some(c) = self.conds.get_mut(i) { c.on = !c.on; }
    }
    pub(super) fn toggle_cmp(&mut self, i: usize) {
        self.ensure();
        if let Some(c) = self.conds.get_mut(i) { c.ge = !c.ge; }
    }
    pub(super) fn clear_one(&mut self, i: usize) {
        self.ensure();
        if let Some(c) = self.conds.get_mut(i) {
            *c = Cond { kind: c.kind, ..Cond::default() };
        }
    }
    pub(super) fn clear_all(&mut self) {
        self.ensure();
        for c in &mut self.conds { *c = Cond { kind: c.kind, ..Cond::default() }; }
    }

    /// 选项类条件的最后一个序号（0 = 不限）
    pub(super) fn max_idx(&self, i: usize, s: Option<&Snap>, l: usize, codex: &Codex, snap_gen: u64) -> usize {
        if self.conds.get(i).is_none() { return 0; }
        self.choices(i, s, l, codex, snap_gen).len().saturating_sub(1)
    }

    pub(super) fn step_clamped(&mut self, i: usize, d: i32, max_idx: usize) {
        self.ensure();
        let Some(c) = self.conds.get_mut(i) else { return };
        if c.kind.numeric() {
            // 31 项筛选每项只有一个阈值（用户 2026-11-29 复核确认；旧版行内第二阈值已删）
            let top = if c.kind == Kind::Level { 5.0 } else { f32::MAX };
            c.num = (c.num + d as f32 * c.kind.step()).clamp(0.0, top);
        } else {
            c.idx = c.idx.saturating_add_signed(d as isize).min(max_idx);
            // 换了选项：值在下次筛选时按新序号取（sync_choices）
            if by_value(c.kind) { c.set.clear(); }
        }
    }

    /// 选项类条件的值和序号对齐：没有值的按序号取值；有值的按值找现在的序号，列表里没有了序号放到列表外
    /// （显示存的值、筛不出武器），不会悄悄换成别的值
    fn sync_choices(&mut self, lists: &DedupLists) {
        for c in self.conds.iter_mut().filter(|c| by_value(c.kind)) {
            match c.set.first() {
                None => c.set.extend(choice_value(c.kind, c.idx, lists)),
                Some(v) => c.idx = value_pos(c.kind, v, lists).unwrap_or(usize::MAX),
            }
            c.set.truncate(1);
        }
    }

    pub(super) fn toggle_sort_menu(&mut self) {
        self.sort_menu = if self.sort_menu.is_some() {
            None
        } else {
            let cur = self.sort.min(SORT_N - 1);
            self.sort_top = cur.saturating_sub(5).min(SORT_N - SORT_VIS);
            Some(cur)
        };
    }

    /// 筛选页排序菜单开着没有（ui.rs 的鼠标模态判定用）
    pub(super) fn sort_menu_open(&self) -> bool {
        self.sort_menu.is_some()
    }

    /// 关掉筛选页排序菜单（点了菜单以外的地方）
    pub(super) fn close_sort_menu(&mut self) {
        self.sort_menu = None;
    }

    fn ensure_sort_top(&mut self, cur: usize) {
        let top = self.sort_top.min(SORT_N - SORT_VIS);
        if cur < top {
            self.sort_top = cur;
        } else if cur >= top + SORT_VIS {
            self.sort_top = cur + 1 - SORT_VIS;
        }
    }
    pub(super) fn toggle_order(&mut self) {
        self.asc = !self.asc;
        self.sort_menu = None;
    }
    pub(super) fn pick_sort(&mut self, i: usize) {
        self.sort = i.min(SORT_N - 1);
        self.sort_menu = None;
    }

    /// 去重列表走缓存（按快照代数）；缓存没赶上（数值没算完的那段 apply 没跑）就现算一份，不写回
    fn dedup_lists(&self, snap_gen: u64, s: Option<&Snap>, l: usize) -> Arc<DedupLists> {
        if let Some((g, lists)) = &self.lists_cache {
            if *g == snap_gen {
                return lists.clone();
            }
        }
        Arc::new(s.map(|s| DedupLists::build(s, l)).unwrap_or_default())
    }

    fn choices(&self, i: usize, s: Option<&Snap>, l: usize, _codex: &Codex, snap_gen: u64) -> Vec<String> {
        let lists = self.dedup_lists(snap_gen, s, l);
        self.choices_from(i, &lists, l)
    }

    /// 选项行绘制用：直接用给定的去重列表构建（绘制帧里不再碰快照）
    fn choices_from(&self, i: usize, lists: &DedupLists, l: usize) -> Vec<String> {
        let Some(c) = self.conds.get(i) else { return Vec::new() };
        match c.kind {
            Kind::Rarity => std::iter::once(any_name(l)).chain(RAR_NAME[l].iter().map(|x| x.to_string())).collect(),
            Kind::Wcat => std::iter::once(any_name(l)).chain(CAT_NAMES[l][1..].iter().map(|x| x.to_string())).collect(),
            Kind::Wtype => std::iter::once(any_name(l)).chain(lists.types.iter().map(|t| wtype_name(*t, l).to_string())).collect(),
            Kind::Assault => vec![any_name(l), if l == 0 { "是".into() } else { "Yes".into() }, if l == 0 { "否".into() } else { "No".into() }],
            Kind::Spec => lists.specs.clone(),
            Kind::School => lists.schools.clone(),
            Kind::Status => STATUS_NAMES[l].iter().map(|x| x.to_string()).collect(),
            Kind::Locked | Kind::Discard => vec![
                if l == 0 { "不限".into() } else { "Any".into() },
                if l == 0 { "是".into() } else { "Yes".into() },
                if l == 0 { "否".into() } else { "No".into() },
            ],
            _ => Vec::new(),
        }
    }

    fn value_of(&self, c: &Cond, w: &Wpn, m: &Metrics, preview: bool, _l: usize) -> f32 {
        let atk = |e: usize| { let (b, a) = m.atk(e, preview); (b, a) };
        match c.kind {
            Kind::Weight => if preview { m.p_weight } else { m.weight },
            Kind::Level => m.level_at(preview, 5) as f32,
            Kind::PhysB => atk(0).0, Kind::MagicB => atk(1).0, Kind::FireB => atk(2).0, Kind::ThunderB => atk(3).0, Kind::HolyB => atk(4).0,
            Kind::PhysA => atk(0).1, Kind::MagicA => atk(1).1, Kind::FireA => atk(2).1, Kind::ThunderA => atk(3).1, Kind::HolyA => atk(4).1,
            Kind::TotalAtk => (0..5).map(|e| atk(e).0 + atk(e).1).sum(),
            Kind::CapStr => m.cap_at(0, preview), Kind::CapDex => m.cap_at(1, preview), Kind::CapInt => m.cap_at(2, preview),
            Kind::CapFai => m.cap_at(3, preview), Kind::CapArc => m.cap_at(4, preview),
            Kind::SpellPower => if preview { m.p_spell } else { m.spell },
            Kind::Guard => (0..5).map(|e| if preview { m.p_guard[e] } else { m.guard[e] }).fold(0.0, f32::max),
            Kind::Boost => (if preview { m.p_boost } else { m.boost }) as f32,
            Kind::Rarity => w.rar as f32,
            Kind::Overlimit => crate::data_mox_filter::overlimit_pct(w).round(),
            _ => 0.0,
        }
    }

    fn matches(&self, c: &Cond, _s: &Snap, w: &Wpn, m: &Metrics, preview: bool, l: usize, _codex: &Codex, lists: &DedupLists) -> bool {
        if c.kind.shield_only() && cat_of(w.wtype) != 3 { return false; }
        let cmp = |v: f32, n: f32| if c.ge { v >= n } else { v <= n };
        if c.kind.category() {
            return match c.kind {
                Kind::Spec => match c.set.first() {
                    Some(v) => w.spec == *v,
                    None => lists.specs.get(c.idx).is_some_and(|k| w.spec == *k),
                },
                Kind::School => {
                    let vals = school_values(m, l);
                    match c.set.first() {
                        Some(v) => vals.contains(v),
                        None => lists.schools.get(c.idx).is_some_and(|k| vals.contains(k)),
                    }
                }
                Kind::Status => {
                    let i = c.idx.min(STATUS_NAMES[l].len().saturating_sub(1));
                    (m.status & (1 << i)) != 0
                }
                _ => true,
            };
        }
        match c.kind {
            Kind::Rarity => c.idx == 0 || w.rar.min(3) + 1 == c.idx,
            Kind::Wcat => c.idx == 0 || cat_of(w.wtype) == c.idx,
            Kind::Wtype => {
                if c.idx == 0 { true } else {
                    match c.set.first() {
                        Some(v) => v.parse::<u16>().ok() == Some(w.wtype),
                        None => lists.types.get(c.idx - 1).is_some_and(|&t| t == w.wtype),
                    }
                }
            }
            Kind::Assault => c.idx == 0 || if m.assault { c.idx == 1 } else { c.idx == 2 },
            Kind::Locked => c.idx == 0 || if w.locked { c.idx == 1 } else { c.idx == 2 },
            Kind::Discard => c.idx == 0 || if w.discard { c.idx == 1 } else { c.idx == 2 },
            Kind::Overlimit => cmp(crate::data_mox_filter::overlimit_pct(w).round(), c.num),
            Kind::SpellPower => {
                if m.spell <= 0.0 && m.p_spell <= 0.0 { return false; }
                cmp(if preview { m.p_spell } else { m.spell }, c.num)
            }
            _ => cmp(self.value_of(c, w, m, preview, l), c.num),
        }
    }

    /// 独立排序菜单的主值；数值类沿用 value_of，id / 文本类按筛选选项的编号。去重列表由调用方给（一次排序共用一份）
    fn sort_value(&self, sort: usize, _s: &Snap, w: &Wpn, m: &Metrics, preview: bool, l: usize, _codex: &Codex, lists: &DedupLists) -> f32 {
        match sort {
            0 => w.sort as f32,
            9 => {
                let i = self.conds.get(Kind::Status as usize).map_or(0, |c| c.idx);
                if i < 7 { m.status_vals[i] } else { 0.0 }
            }
            _ => match sort_kind(sort) {
                Some(Kind::Rarity) => w.rar as f32 + 1.0,
                Some(Kind::Wcat) => (cat_of(w.wtype) + 1) as f32,
                Some(Kind::Wtype) => {
                    lists.types.iter().position(|&t| t == w.wtype).map_or(0.0, |p| (p + 1) as f32)
                }
                Some(Kind::Spec) => {
                    lists.specs.iter().position(|x| *x == w.spec).map_or(0.0, |p| (p + 1) as f32)
                }
                Some(Kind::Assault) => if m.assault { 1.0 } else { 2.0 },
                Some(Kind::Locked) => if w.locked { 1.0 } else { 2.0 },
                Some(Kind::Discard) => if w.discard { 1.0 } else { 2.0 },
                Some(Kind::School) => {
                    let vals = school_values(m, l);
                    vals.first().and_then(|x| lists.schools.iter().position(|y| y == x)).map_or(0.0, |p| (p + 1) as f32)
                }
                Some(Kind::Status) => m.status_first as f32,
                Some(kind) => {
                    let c = self.conds.get(kind as usize).cloned().unwrap_or_default();
                    self.value_of(&c, w, m, preview, l)
                }
                None => 0.0,
            },
        }
    }

    /// snap_gen 用于诊断日志去重和去重列表缓存，不参与筛选计算。
    pub(super) fn apply(&mut self, snap: Option<&Snap>, snap_gen: u64, out: &mut Vec<usize>) {
        out.clear();
        let Some(s) = snap else { return };
        let l = s.lang.min(1);
        // 快照换代就重一份去重列表（选项 / 匹配 / 排序共用）；数值没算完也先存，选项行照样有内容
        let lists = match &self.lists_cache {
            Some((g, x)) if *g == snap_gen => x.clone(),
            _ => Arc::new(DedupLists::build(s, l)),
        };
        self.lists_cache = Some((snap_gen, lists.clone()));
        self.ensure();
        self.sync_choices(&lists);
        if !s.metrics_done { return; }
        let codex = Codex::default();
        for (i, w) in s.weapons.iter().enumerate() {
            let Some(m) = s.metrics.get(&w.idx) else { continue };
            let mut hits: Vec<bool> = Vec::new();
            for c in &self.conds {
                if c.on { hits.push(self.matches(c, s, w, m, self.preview, l, &codex, &lists)); }
            }
            let ok = if hits.is_empty() { true } else if self.and { hits.iter().all(|x| *x) } else { hits.iter().any(|x| *x) };
            if ok { out.push(i); }
        }
        let k = self.key();
        // 每件武器的主值只算一次，比较器读预存值（原来每比一次现算两个 key，878 件时是平方级开销）
        let keys: Vec<f32> = out.iter().map(|&i| {
            match s.weapons.get(i).and_then(|w| s.metrics.get(&w.idx).map(|m| (w, m))) {
                Some((w, m)) => self.sort_value(k.sort, s, w, m, k.preview, l, &codex, &lists),
                None => 0.0,
            }
        }).collect();
        let mut order: Vec<usize> = (0..out.len()).collect();
        order.sort_by(|&ia, &ib| {
            let ord = keys[ia].total_cmp(&keys[ib]);
            let ord = if k.asc { ord } else { ord.reverse() };
            let ta = s.weapons.get(out[ia]).map_or(0, |w| w.sort);
            let tb = s.weapons.get(out[ib]).map_or(0, |w| w.sort);
            ord.then(tb.cmp(&ta)) // 主值并列时按获取时间倒序兜底：w.sort 大在前
        });
        let sorted: Vec<usize> = order.iter().map(|&i| out[i]).collect();
        *out = sorted;
    }
}

impl Workshop {
    pub(super) fn handle_filter(&mut self, a: Act) {
        self.f.ensure();
        if self.f.pending.is_some() {
            if (a.a || a.y) && self.f.confirm_t >= CONFIRM_GUARD { self.filter_confirm_go(); }
            else if a.b { self.f.pending = None; }
            return;
        }
        if let Some(cur) = self.f.sort_menu {
            let up = a.up || a.nav_up;
            let down = a.down || a.nav_down;
            if up {
                let next = cur.saturating_sub(1);
                self.f.sort_menu = Some(next);
                self.f.ensure_sort_top(next);
            } else if down {
                let next = (cur + 1).min(SORT_N - 1);
                self.f.sort_menu = Some(next);
                self.f.ensure_sort_top(next);
            }
            else if a.a { self.f.pick_sort(cur); }
            else if a.b { self.f.sort_menu = None; }
            return;
        }
        if a.lt || a.rt {
            let ps = self.pages();
            let i = ps.iter().position(|&p| p == self.page).unwrap_or(0);
            self.page = ps[if a.rt { (i + 1) % ps.len() } else { (i + ps.len() - 1) % ps.len() }];
            return;
        }
        if a.filter { return; }
        // 方向键 / 十字键上下也能移动焦点；WASD / 左摇杆上下走同一套导航
        let up = a.up || a.nav_up;
        let down = a.down || a.nav_down;
        match self.f.focus {
            Focus::Tool => {
                // 两列视觉顺序：5 开始筛选 / 6 保存筛选；1 预览 / 7 加载筛选；2 排序 / 3 倒序；0 同时生效 / 4 全清
                if up {
                    self.f.tool = match self.f.tool {
                        1 => 5,
                        7 => 6,
                        2 => 1,
                        3 => 7,
                        0 => 2,
                        4 => 3,
                        6 => 6,
                        _ => 5,
                    };
                }
                if down {
                    match self.f.tool {
                        5 => self.f.tool = 1,
                        6 => self.f.tool = 7,
                        1 => self.f.tool = 2,
                        7 => self.f.tool = 3,
                        2 => self.f.tool = 0,
                        3 => self.f.tool = 4,
                        0 | 4 => self.f.focus = Focus::Cond,
                        _ => self.f.tool = 5,
                    }
                }
                if self.f.focus != Focus::Tool {
                    return;
                }
                if a.nav_right || a.rb {
                    match self.f.tool {
                        5 => self.f.tool = 6,
                        1 => self.f.tool = 7,
                        2 => self.f.tool = 3,
                        0 => self.f.tool = 4,
                        _ => self.f.focus = Focus::Result,
                    }
                }
                if a.nav_left || a.lb {
                    match self.f.tool {
                        6 => self.f.tool = 5,
                        7 => self.f.tool = 1,
                        3 => self.f.tool = 2,
                        4 => self.f.tool = 0,
                        _ => {}
                    }
                }
                if a.b { self.f.focus = Focus::Cond; }
                if a.a { self.tool_click(self.f.tool); }
            }
            Focus::Cond => {
                let csel = self.f.csel.min(F_CONDS - 1);
                self.f.csel = csel;
                if up {
                    if csel == 0 { self.f.focus = Focus::Tool; self.f.tool = 0; }
                    else { self.f.csel -= 1; }
                }
                if down {
                    if csel + 1 >= F_CONDS { self.f.focus = Focus::Result; }
                    else { self.f.csel += 1; }
                }
                // 高亮上下移动时视口跟随：选到屏幕外的条目也能看见（排序菜单同款行为）
                fit_top(&mut self.f.ctop, self.f.csel, F_VIS, F_CONDS, self.follow);
                // LB/RB 和摇杆左右同效：只做左右切换（用户 2026-11-29 重述的按键表）
                if a.nav_left || a.lb { self.f.focus = Focus::Tool; self.f.tool = 0; }
                if a.nav_right || a.rb { self.f.focus = Focus::Result; }
                if a.left || a.right {
                    let l = self.lang().min(1);
                    let max_idx = self.f.max_idx(self.f.csel, self.snap.as_ref(), l, &self.codex, self.snap_gen);
                    self.f.step_clamped(self.f.csel, if a.left { -1 } else { 1 }, max_idx);
                }
                if a.b { self.reqs.push(Req::Close); return; }
                // BACK：数值类条件的 ≥/≤ 切换（选项类没有比较符，不响应）
                if a.back && self.f.conds.get(self.f.csel).is_some_and(|c| c.kind.numeric()) {
                    self.f.toggle_cmp(self.f.csel);
                }
                // 词条条件按当前显示的候选直接参与筛选（matches 只认 idx），A 和其它条件一样是开关；
                // 旧版「往 set 里勾选」的逻辑已删（审查报告 F3）
                if a.a { self.f.toggle_enable(self.f.csel); }
                if a.x { self.f.clear_one(self.f.csel); }
                if a.y { self.f.clear_all(); }
            }
            Focus::Result => {
                let n = self.v_filter.len();
                self.f.rsel = self.f.rsel.min(n.saturating_sub(1));
                if up { self.f.rsel = self.f.rsel.saturating_sub(1); }
                if down { self.f.rsel = (self.f.rsel + 1).min(n.saturating_sub(1)); }
                // 高亮上下移动时视口跟随（条件列表同款）
                fit_top(&mut self.f.top, self.f.rsel, RESULT_VIS, n, self.follow);
                // 十字键左右在结果区无作用（用户按键表：仅用于筛选项目调整），左右切换走摇杆 / LB/RB
                if a.nav_left || a.lb { self.f.focus = Focus::Cond; }
                if a.nav_right || a.rb || a.a { self.f.focus = Focus::Act; }
                if a.b { self.f.focus = Focus::Cond; }
            }
            Focus::Act => {
                // 1×6 纵排：上下切项；WASD 的 A 用来离开动作区，D 顺着走到下一项
                if up { self.f.act = if self.f.act == 0 { 5 } else { self.f.act - 1 }; }
                if down { self.f.act = (self.f.act + 1) % 6; }
                if a.nav_left || a.lb { self.f.focus = Focus::Result; }
                if a.nav_right || a.rb { self.f.act = (self.f.act + 1) % 6; }
                if a.a { self.filter_act_click(self.f.act); }
                if a.b { self.f.focus = Focus::Result; }
            }
        }
    }

    /// 左栏顶部按钮的统一执行入口：5 开始筛选 / 6 保存筛选 / 1 预览 / 7 加载筛选 / 2 排序 / 3 倒序 / 0 同时生效 / 4 全清
    fn tool_click(&mut self, i: usize) {
        match i.min(7) {
            0 => self.f.toggle_and(),
            1 => self.f.toggle_preview(),
            2 => self.f.toggle_sort_menu(),
            3 => self.f.toggle_order(),
            4 => self.f.clear_all(),
            5 => self.f.confirm_metrics(),
            6 => save_filter(self),
            7 => load_filter(self),
            _ => {}
        }
    }

    /// 鼠标点击 +/− 时的统一入口：选项类条件限制在有效数量内
    pub(super) fn filter_step(&mut self, i: usize, d: i32) {
        let l = self.lang().min(1);
        let max_idx = self.f.max_idx(i.min(F_CONDS - 1), self.snap.as_ref(), l, &self.codex, self.snap_gen);
        self.f.csel = i.min(F_CONDS - 1);
        self.f.step_clamped(i, d, max_idx);
    }

    /// 鼠标点左栏顶部按钮：显式把焦点落在 Tool 区
    pub(super) fn mouse_focus_tool(&mut self, i: usize) {
        self.f.ensure();
        self.f.tool = i.min(7);
        self.f.focus = Focus::Tool;
    }

    /// 鼠标点条件行：显式把焦点落在条件区，避免沿用键盘留下的 Result / Act
    pub(super) fn mouse_focus_cond(&mut self, i: usize) {
        self.f.ensure();
        self.f.csel = i.min(F_CONDS - 1);
        self.f.focus = Focus::Cond;
    }

    /// 鼠标点结果行：一击选中结果，二击进动作区，不走通用 A
    pub(super) fn mouse_result_click(&mut self, i: usize) {
        let again = self.f.rsel == i;
        self.f.rsel = i;
        self.f.focus = if again { Focus::Act } else { Focus::Result };
    }

    /// 鼠标点右侧动作按钮
    pub(super) fn mouse_act_click(&mut self, i: usize) {
        self.f.focus = Focus::Act;
        self.f.act = i;
        self.filter_act_click(i);
    }

    /// 筛选页底部「确认」的鼠标行为：不启停条件，只在结果 / 动作区推进或执行
    pub(super) fn mouse_guide_a(&mut self) {
        match self.f.focus {
            Focus::Tool => self.tool_click(self.f.tool),
            Focus::Cond => {}
            Focus::Result => self.f.focus = Focus::Act,
            Focus::Act => self.filter_act_click(self.f.act),
        }
    }

    /// 鼠标 / 键盘共用的按钮动作（单件静默、批量进确认框、跳转直接切页）
    pub(super) fn filter_act_click(&mut self, i: usize) {
        self.f.ensure();
        let Some(s) = self.snap.as_ref() else { return };
        let Some(&pos) = self.v_filter.get(self.f.rsel) else { return };
        let Some(w) = s.weapons.get(pos).cloned() else { return };
        let can_ovl = s.ovl_view[0].contains(&pos);
        if i == 5 && !can_ovl {
            self.msg = Some((false, self.t("这把武器不能超限", "This armament can't be overlimited").to_string()));
            return;
        }
        match i {
            0 => self.reqs.push(Req::Discard(w.idx)),
            1 => self.f.pending = Some(1),
            2 => self.reqs.push(Req::Lock { k: w.idx, mark: !w.locked }),
            3 => self.f.pending = Some(3),
            4 => {
                self.page = 1;
                self.rfilter = 0;
                self.query[1].clear();
                self.kf[1].clear();
                self.rsel = 0;
                self.rtop = 0;
                self.rcol = 0;
                self.refresh_views();
                let target = self.v_wpn.iter().position(|&x| x == pos).unwrap_or(0);
                self.rsel = target;
            }
            5 => {
                self.page = 2;
                self.otab = 0;
                self.query[2].clear();
                self.kf[2].clear();
                self.kf[3].clear();
                self.osel = 0;
                self.otop = 0;
                self.ocol = 0;
                self.refresh_views();
                // 超限页的武器栏只列能超限的（上面查过在不在）；搜索 / 筛选都清了，这里找得到
                self.osel = self.v_ovl.iter().position(|&x| x == pos).unwrap_or(0);
            }
            _ => return,
        }
        // 批量按钮只是弹出确认框，不是正在处理请求：这里不能进 waiting，
        // 否则 mouse()/handle() 会在点击「确定」「取消」前直接返回，弹窗就卡死。
        if i <= 3 && self.f.pending.is_none() {
            self.waiting = true;
            self.msg = Some((true, self.t("处理中……", "Working…").to_string()));
        }
    }

    /// 批量弃 / 取消弃置真正能操作的目标：穿着的、锁定的和 dark_core 一样跳过。
    /// 这些武器不能参与「弃置还是取消」的方向判断，否则锁定的未弃置武器会让取消又变成弃置。
    fn batch_discard_targets(&self) -> Vec<u32> {
        let Some(s) = self.snap.as_ref() else { return Vec::new() };
        self.v_filter.iter()
            .filter_map(|&i| s.weapons.get(i))
            .filter(|w| !w.worn && !w.locked)
            .map(|w| w.idx)
            .collect()
    }

    fn batch_lock_targets(&self) -> Vec<u32> {
        let Some(s) = self.snap.as_ref() else { return Vec::new() };
        self.v_filter.iter().filter_map(|&i| s.weapons.get(i).map(|w| w.idx)).collect()
    }

    /// 有一件还没弃置就批量弃置；全已弃置才是批量取消。
    fn batch_discard_mark(&self, ids: &[u32]) -> bool {
        let Some(s) = self.snap.as_ref() else { return false };
        ids.iter().filter_map(|k| s.wpos.get(k).and_then(|&p| s.weapons.get(p))).any(|w| !w.discard)
    }

    /// 有一件还没锁定就批量锁定；全已锁定才是批量取消锁定。
    fn batch_lock_mark(&self, ids: &[u32]) -> bool {
        let Some(s) = self.snap.as_ref() else { return false };
        ids.iter().filter_map(|k| s.wpos.get(k).and_then(|&p| s.weapons.get(p))).any(|w| !w.locked)
    }

    /// 弹窗标题按当前数据算方向，和实际发出的请求一致。
    fn batch_confirm_title(&self, act: usize) -> String {
        let zh = self.lang() == 0;
        match act {
            1 => {
                let ids = self.batch_discard_targets();
                let n = ids.len();
                if self.batch_discard_mark(&ids) {
                    if zh { format!("批量弃置 {n} 件武器？") } else { format!("Discard {n} weapons?") }
                } else if zh {
                    format!("批量取消弃置 {n} 件武器？")
                } else {
                    format!("Undiscard {n} weapons?")
                }
            }
            3 => {
                let ids = self.batch_lock_targets();
                let n = ids.len();
                if self.batch_lock_mark(&ids) {
                    if zh { format!("批量锁定 {n} 件武器？") } else { format!("Lock {n} weapons?") }
                } else if zh {
                    format!("批量取消锁定 {n} 件武器？")
                } else {
                    format!("Unlock {n} weapons?")
                }
            }
            _ => String::new(),
        }
    }

    fn filter_confirm_go(&mut self) {
        let Some(act) = self.f.pending.take() else { return };
        self.f.confirm_t = 0.0;
        match act {
            1 => {
                let ids = self.batch_discard_targets();
                if ids.is_empty() { return; }
                let mark = self.batch_discard_mark(&ids);
                let skipped = self.snap.as_ref()
                    .map(|s| self.v_filter.iter().filter_map(|&i| s.weapons.get(i)).filter(|w| w.locked).count())
                    .unwrap_or(0);
                // 诊断日志：记录批量弃置方向、目标数和被跳过的锁定武器数。
                crate::dlog(&format!("filter batch discard mark={} targets={} skipped_locked={}", mark, ids.len(), skipped));
                self.reqs.push(Req::DiscardSet { ids, mark });
            }
            3 => {
                let ids = self.batch_lock_targets();
                if ids.is_empty() { return; }
                let mark = self.batch_lock_mark(&ids);
                // 诊断日志：记录批量锁定 / 取消锁定的方向和目标数。
                crate::dlog(&format!("filter batch lock mark={} targets={}", mark, ids.len()));
                self.reqs.push(Req::LockSet { ids, mark });
            }
            _ => {}
        }
        self.waiting = true;
        self.msg = Some((true, self.t("处理中……", "Working…").to_string()));
    }

    /// 抽取这一帧绘制筛选页需要的少量快照数据：武器上限 3000（原仓库代码限制），整包克隆每帧 2–3MB
    /// 不可接受（审查报告 F2 满额评估），这里只抽画得到的行
    fn filter_frame(&self) -> FilterFrame {
        let Some(s) = self.snap.as_ref() else { return FilterFrame::default() };
        let n = self.v_filter.len();
        let top = self.f.top.min(n.saturating_sub(RESULT_VIS));
        let rows = window(top, RESULT_VIS, n, LIST_MARGIN)
            .filter_map(|i| self.v_filter.get(i).and_then(|&p| s.weapons.get(p).cloned()).map(|w| (i, w)))
            .collect();
        let detail = self.v_filter.get(self.f.rsel)
            .and_then(|&p| s.weapons.get(p).cloned())
            .and_then(|w| s.metrics.get(&w.idx).cloned().map(|m| (w, m)));
        let lists = self.f.lists_cache.as_ref()
            .filter(|(g, _)| *g == self.snap_gen)
            .map(|(_, lists)| lists.clone())
            .unwrap_or_default();
        FilterFrame { rows, detail, count: s.metrics.len(), metrics_done: Some(s.metrics_done), lists }
    }

    pub(super) fn draw_filter(&mut self, d: &mut Draw) {
        self.f.ensure();
        let l = self.lang().min(1);
        let codex = std::mem::take(&mut self.codex);
        let frame = self.filter_frame();
        self.draw_filter_left(d, &frame, l, &codex);
        self.draw_filter_result(d, &frame, l);
        self.draw_filter_detail(d, &frame.detail, l);
        self.draw_filter_actions(d, l);
        self.draw_filter_sort_menu(d, l, &codex);
        self.draw_filter_confirm(d, l);
        self.codex = codex;
    }

    /// 仿「超限」页“用 1 颗”按钮：外框 + 聚焦底图 + 居中文字（不显示任何按键图标）
    fn styled_btn(&mut self, d: &mut Draw, x: f32, y: f32, w: f32, h: f32, label: &str, on: bool, focus: bool) {
        if focus {
            d.sprite("MENU_FL_Cursor_Ent", x, y, w, h, 1.0);
        }
        d.sprite("MENU_FL_Cursor_EntWaku", x, y, w, h, if focus { 1.0 } else { 0.6 });
        let lw = d.width(label, 20.0);
        d.text_mid(x + (w - lw) / 2.0, y + h / 2.0, 20.0, if on { TEXT } else { DIM }, 1.0, label);
    }

    fn draw_filter_left(&mut self, d: &mut Draw, frame: &FilterFrame, l: usize, codex: &Codex) {
        let (x, y, w) = (70.0, 150.0, 360.0);
        d.sprite("MENU_BaseMain_02", x - 20.0, y - 10.0, w + 60.0, 820.0, 0.55);
        let (bw, bh) = (w - 24.0, 52.0);
        let bx = x + 12.0;
        let by = y + 8.0;
        let gap = 0.0; // 左侧按钮行间距比上一版再收窄 10px
        let (tf0, tf1, tf2, tf3, tf4, tf5, tf6, tf7) = (
            self.f.focus == Focus::Tool && self.f.tool == 0,
            self.f.focus == Focus::Tool && self.f.tool == 1,
            self.f.focus == Focus::Tool && self.f.tool == 2,
            self.f.focus == Focus::Tool && self.f.tool == 3,
            self.f.focus == Focus::Tool && self.f.tool == 4,
            self.f.focus == Focus::Tool && self.f.tool == 5,
            self.f.focus == Focus::Tool && self.f.tool == 6,
            self.f.focus == Focus::Tool && self.f.tool == 7,
        );
        let half = (bw - 8.0) / 2.0;
        let calc = if !self.f.metrics_confirmed { self.t("开始筛选", "Start filtering") }
            else if frame.metrics_done == Some(false) { self.t("计算中……", "Calculating…") }
            else { self.t("已计算", "Calculated") };
        let calc_on = !self.f.metrics_confirmed || frame.metrics_done != Some(true);
        self.styled_btn(d, bx, by, half, bh, calc, calc_on, tf5);
        self.hit(bx, by, half, bh, Hit::FCalc);
        let save = self.t("保存筛选", "Save filter");
        self.styled_btn(d, bx + half + 8.0, by, half, bh, save, true, tf6);
        self.hit(bx + half + 8.0, by, half, bh, Hit::FSave);
        let py = by + bh + gap;
        let prev = self.t("预览:+5超限", "Preview +5");
        self.styled_btn(d, bx, py, half, bh, prev, self.f.preview, tf1);
        self.hit(bx, py, half, bh, Hit::FPreview);
        let load = self.t("加载筛选", "Load filter");
        self.styled_btn(d, bx + half + 8.0, py, half, bh, load, true, tf7);
        self.hit(bx + half + 8.0, py, half, bh, Hit::FLoad);
        let (sx, sy, sw, sh) = (bx, py + bh + gap, bw, bh);
        let sort_name = SORT_NAMES[l.min(1)][self.f.sort.min(SORT_N - 1)].to_string();
        let sep = if l == 0 { "：" } else { ": " };
        let line = format!("{}{}{}", self.t("排序", "Sort"), sep, sort_name);
        let ord = format!("{} {}", if self.f.asc { self.t("正序", "Asc") } else { self.t("倒序", "Desc") }, if self.f.asc { "↑" } else { "↓" });
        self.styled_btn(d, sx, sy, sw, sh, &line, true, tf2);
        self.hit(sx, sy, sw - 100.0, sh, Hit::FSortBtn);
        if tf3 { d.rect(sx + sw - 100.0, sy, 100.0, sh, GOLD, 0.25); }
        d.text_mid(sx + sw - 70.0, sy + sh / 2.0, 18.0, GOLD, 1.0, &ord);
        self.hit(sx + sw - 100.0, sy, 100.0, sh, Hit::FSortOrd);
        let cy = sy + bh + gap;
        let on = self.f.and;
        let and_label = if on { self.t("同时生效", "All") } else { self.t("任一生效", "Any") };
        self.styled_btn(d, bx, cy, half, bh, and_label, on, tf0);
        self.hit(bx, cy, half, bh, Hit::FAnd);
        let clear = self.t("全清", "Clear all");
        self.styled_btn(d, bx + half + 8.0, cy, half, bh, clear, true, tf4);
        self.hit(bx + half + 8.0, cy, half, bh, Hit::FClearAll);

        let ly = cy + bh + 20.0;
        d.sprite("MENU_Line_01", x, ly - 8.0, w, 3.0, 0.8);
        self.hit(x, ly, w, F_ROWS * F_VIS as f32, Hit::Area(Scroll::FCond));
        let top = self.f.ctop.min(F_CONDS.saturating_sub(F_VIS));
        let n = frame.count;
        for i in top..(top + F_VIS).min(F_CONDS) {
            let c = self.f.conds[i].clone();
            let ry = ly + (i - top) as f32 * F_ROWS;
            if i == self.f.csel && self.f.focus == Focus::Cond {
                d.sprite("MENU_FL_Cursor_Wide", x - 8.0, ry + 2.0, w + 16.0, F_ROWS - 4.0, 1.0);
            }
            let col = if c.on { GOLD } else { DIM };
            d.text_mid(x + 2.0, ry + 16.0, 15.0, col, 1.0, if c.on { self.t("开", "On") } else { self.t("关", "Off") });
            self.hit(x, ry, 24.0, F_ROWS, Hit::FEnable(i));
            d.text_clip(x + 26.0, ry + 6.0, w - 38.0, 17.0, col, 1.0, &c.kind.label(l, codex));
            let choices = self.f.choices_from(i, &frame.lists, l);
            let val = if c.kind.numeric() {
                let mark = if c.ge { "≥" } else { "≤" };
                if c.kind == Kind::Overlimit {
                    format!("{}{:.0}", mark, c.num)
                } else {
                    format!("{}{:.1}", mark, c.num)
                }
            } else {
                // 选项列表里没有存的值（换了背包）时显示存的值，这时筛不出武器
                let pick = choices.get(c.idx).cloned().or_else(|| c.set.first().map(|v| match c.kind {
                    Kind::Wtype => v.parse::<u16>().map_or_else(|_| v.clone(), |t| wtype_name(t, l).to_string()),
                    _ => v.clone(),
                }));
                match pick {
                    Some(k) if c.kind == Kind::Spec => codex.key_name(&k, l),
                    Some(k) => k,
                    None => self.t("（无）", "(none)").to_string(),
                }
            };
            d.text_clip(x + 26.0, ry + 30.0, w - 150.0, 16.0, TEXT, if c.on { 1.0 } else { 0.6 }, &val);
            let step = 26.0;
            // 只有数值筛选有 ≥/≤；文字筛选固定按“=”匹配，不显示也不命中这个按钮
            if c.kind.numeric() {
                d.text_mid(x + w - 116.0, ry + F_ROWS / 2.0, 16.0, GOLD, 1.0, if c.ge { "≥" } else { "≤" });
                self.hit(x + w - 128.0, ry, 26.0, F_ROWS, Hit::FCmp(i));
            }
            d.text_mid(x + w - 90.0, ry + F_ROWS / 2.0, 16.0, DIM, 1.0, "×");
            d.text_mid(x + w - 64.0, ry + F_ROWS / 2.0, 16.0, DIM, 1.0, "−");
            d.text_mid(x + w - 32.0, ry + F_ROWS / 2.0, 16.0, DIM, 1.0, "+");
            self.hit(x + w - 102.0, ry, 24.0, F_ROWS, Hit::FClear(i));
            self.hit(x + w - 76.0, ry, step, F_ROWS, Hit::FStep(i, -1));
            self.hit(x + w - 44.0, ry, step, F_ROWS, Hit::FStep(i, 1));
            // 行首「开 / 关」命中区宽 24：从这里 x+24 起步，消掉 2px 重叠（审查报告 F13）
            self.hit(x + 24.0, ry, w - 152.0, F_ROWS, Hit::FCond(i));
        }
        self.bar(d, Scroll::FCond, x + w + 8.0, ly, F_ROWS * F_VIS as f32, top, F_VIS, F_CONDS);
        let ty = ly + F_ROWS * F_VIS as f32 + 10.0;
        d.text_clip(x, ty, w, 15.0, DIM, 1.0, &format!("{}/{}", self.t("武器数量", "Weapons"), n));
        d.text_clip(x, ty + 18.0, w, 15.0, DIM, 1.0, self.t("A确认,X重置,摇杆切换选择按钮,十字键切换筛选", "A confirm, X reset, stick: buttons, D-pad: filters"));
        d.text_clip(x, ty + 36.0, w, 15.0, DIM, 1.0, self.t("Enter确认,WASD切换按钮,↑↓切换筛选条目,←→切换筛选项目", "Enter confirm, WASD: buttons, ↑↓: rows, ←→: values"));
    }

    fn draw_filter_result(&mut self, d: &mut Draw, frame: &FilterFrame, l: usize) {
        let (x, y, w) = (455.0, 150.0, 520.0);
        d.sprite("MENU_BaseMain_02", x - 20.0, y - 10.0, w + 60.0, 820.0, 0.55);
        d.text(x, y + 6.0, 26.0, GOLD, 1.0, self.t("筛选结果", "Results"));
        d.sprite("MENU_Line_01", x, y + 46.0, w, 3.0, 0.8);
        let n = self.v_filter.len();
        let (ly, rh, vis) = (y + 82.0, 76.0, RESULT_VIS);
        let top = self.f.top.min(n.saturating_sub(vis));
        self.hit(x, ly, w, rh * vis as f32, Hit::Area(Scroll::FResult));
        if n == 0 {
            let msg = if !self.f.metrics_confirmed { self.t("按「开始筛选」计算全部武器数值", "Press Start filtering to calculate all weapons") }
                else if frame.metrics_done == Some(false) { self.t("正在计算武器数值……", "Calculating weapon values…") }
                else { self.t("没有符合条件的武器", "No armament matches") };
            d.wrapped(x + 20.0, ly + 20.0, w - 40.0, 22.0, DIM, 1.0, msg);
        }
        for &(i, ref wp) in &frame.rows {
            if !(top..(top + vis)).contains(&i) {
                // 窗口余量里的行只预载图：滚进来就已经有了
                d.preload(wp.icon);
                continue;
            }
            let ry = ly + (i - top) as f32 * rh;
            if i == self.f.rsel {
                d.sprite("MENU_FL_Cursor_Wide", x - 8.0, ry + 2.0, w + 16.0, rh - 4.0, if self.f.focus == Focus::Result { 1.0 } else { 0.45 });
            }
            if wp.loaded {
                d.icon(wp.icon, x + 12.0, ry + 6.0, 64.0, 1.0);
                d.badges(x + 13.0, ry + 7.0, 20.0, 64.0, wp.worn, wp.locked, wp.discard);
                d.text_clip(x + 92.0, ry + 10.0, w - 100.0, 24.0, RAR[wp.rar.min(3)], 1.0, &wp.name);
                let sub = format!("{} · +{}", wtype_name(wp.wtype, l), wp.level);
                d.text(x + 92.0, ry + 44.0, 19.0, DIM, 1.0, &sub);
            }
            self.hit(x, ry, w, rh, Hit::FResult(i));
        }
        self.bar(d, Scroll::FResult, x + w + 8.0, ly, rh * vis as f32, top, vis, n);
    }

    fn draw_filter_detail(&mut self, d: &mut Draw, detail: &Option<(Wpn, Metrics)>, _l: usize) {
        let (x, y, w) = (1010.0, 150.0, 510.0);
        let Some((wp, m)) = detail else { d.sprite("MENU_FL_MenuBase", x - 16.0, y - 8.0, w + 32.0, 830.0, 0.9); return };
        let mut shown = wp.clone();
        shown.spell = if self.f.preview { m.p_spell } else { m.spell };
        if self.f.preview {
            shown.level = m.level_at(true, 5);
            shown.atk = std::array::from_fn(|e| (m.p_base[e] as i32, m.p_bonus[e] as i32));
            shown.crit = m.p_crit;
            shown.guard = m.p_guard;
            shown.boost = m.p_boost;
            shown.weight = m.p_weight;
        }
        let cap = Some(std::array::from_fn(|i| m.cap_at(i, self.f.preview)));
        self.draw_wdetail_at(d, &shown, x, w, self.f.preview, cap);
    }

    /// 最右侧空出来的区域：六个功能按钮从上往下 1×6 排，宽度收窄
    fn draw_filter_actions(&mut self, d: &mut Draw, l: usize) {
        let (x, y, w) = (1575.0, 150.0, 290.0);
        d.sprite("MENU_FL_MenuBase", x - 16.0, y - 8.0, w + 32.0, 830.0, 0.9);
        let labels = [
            self.t("弃置 / 取消弃置", "Discard / Undiscard"),
            self.t("批量弃置 / 取消", "Batch discard / undo"),
            self.t("锁定 / 取消锁定", "Lock / Unlock"),
            self.t("批量锁定 / 取消", "Batch lock / unlock"),
            self.t("跳转重铸", "Go to Reforge"),
            self.t("跳转超限", "Go to Overlimit"),
        ];
        let (bw, bh, gap) = (w - 20.0, 58.0, 10.0);
        for i in 0..6 {
            let bx = x + 10.0;
            let by = y + 16.0 + i as f32 * (bh + gap);
            let focus = self.f.focus == Focus::Act && self.f.act == i;
            self.styled_btn(d, bx, by, bw, bh, labels[i], focus, focus);
            self.hit(bx, by, bw, bh, Hit::FAct(i));
        }
        let _ = l;
    }

    fn draw_filter_sort_menu(&mut self, d: &mut Draw, l: usize, _codex: &Codex) {
        let Some(cur) = self.f.sort_menu else { return };
        let n = SORT_N;
        let (x, y, w, rh) = (435.0, 150.0, 430.0, 46.0);
        let h = (n.min(SORT_VIS) as f32 * rh + 12.0).min(680.0);
        d.rect(x - 8.0, y - 4.0, w + 16.0, h, [12, 11, 8], 0.97);
        d.sprite("MENU_FL_MenuBase", x - 8.0, y - 4.0, w + 16.0, h, 1.0);
        self.hit(x, y, w, h - 12.0, Hit::Area(Scroll::FSort));
        let top = self.f.sort_top.min(n.saturating_sub(SORT_VIS));
        for i in top..(top + SORT_VIS).min(n) {
            let ry = y + 2.0 + (i - top) as f32 * rh;
            if i == cur { d.sprite("MENU_FL_Cursor_Wide", x - 6.0, ry + 1.0, w + 12.0, rh - 2.0, 1.0); }
            let name = SORT_NAMES[l.min(1)][i.min(SORT_N - 1)].to_string();
            d.text_mid(x + 12.0, ry + rh / 2.0, 20.0, if i == self.f.sort { GOLD } else { TEXT }, 1.0, &name);
            self.hit(x, ry, w, rh, Hit::FSortRow(i));
        }
    }

    fn draw_filter_confirm(&mut self, d: &mut Draw, _l: usize) {
        let Some(act) = self.f.pending else { return };
        let l1 = self.batch_confirm_title(act);
        let l2 = if act == 1 {
            self.t("穿着的、锁定的会自动跳过。", "Worn and locked ones are skipped.")
        } else if self.batch_lock_mark(&self.batch_lock_targets()) {
            self.t("锁定的武器同时取消弃置。", "Locking also clears discard marks.")
        } else {
            self.t("解锁后可以弃置、出售、回收。", "Unlocked armaments can be discarded, sold or recycled.")
        };
        // 原版对话框横条：渐隐深色带 + 对话框图 + 上下两条金色光线
        d.rect(-2000.0, -2000.0, 6000.0, 6000.0, [0, 0, 0], 0.5);
        d.band(-100.0, 400.0, 2120.0, 280.0, 0.92);
        d.sprite("MENU_FL_Dialog", -40.0, 410.0, 2000.0, 260.0, 0.8);
        d.sprite("MENU_FL_Cursor_Top", 160.0, 418.0, 1600.0, 22.0, 0.9);
        d.sprite("MENU_FL_Cursor_Top", 160.0, 640.0, 1600.0, 22.0, 0.9);
        for (i, t) in [l1.as_str(), l2].iter().enumerate() {
            let tw = d.width(t, 26.0).min(1700.0);
            d.text_clip(960.0 - tw / 2.0, 470.0 + i as f32 * 46.0, 1700.0, 26.0, if i == 0 { TEXT } else { GOLD }, 1.0, t);
        }
        let ok = self.t("确定", "Confirm");
        let no = self.t("取消", "Cancel");
        let (wo, wn) = (d.width(ok, 26.0), d.width(no, 26.0));
        let total = 44.0 + wo + 60.0 + 44.0 + wn;
        let mut bx = 960.0 - total / 2.0;
        let ready = self.f.confirm_t >= CONFIRM_GUARD;
        d.glyph("KG_XboxSeries_R_D", bx, 575.0, 38.0);
        d.text_mid(bx + 44.0, 594.0, 26.0, if ready { TEXT } else { DIM }, 1.0, ok);
        self.hit(bx, 570.0, 44.0 + wo, 48.0, Hit::Ok);
        bx += 44.0 + wo + 60.0;
        d.glyph("KG_XboxSeries_R_R", bx, 575.0, 38.0);
        d.text_mid(bx + 44.0, 594.0, 26.0, TEXT, 1.0, no);
        self.hit(bx, 570.0, 44.0 + wn, 48.0, Hit::Cancel);
    }
}

// ---------------------------------------------------------------------------
// 原仓库文件的唯一入口：ui.rs 只调用这里的函数，筛选页实现全在本文件。
// ---------------------------------------------------------------------------

pub(super) fn on_new_snap(w: &mut Workshop) {
    // 只清请求标记；手动确认按「打开装备工坊」算，同一会话换快照不再要求点按钮。
    w.f.metrics_asked = false;
}

/// 筛选页的结果列表（filter.rs refresh_views 每次都调）：不在筛选页不算；(快照代数, 条件) 没变不算。
/// 重算后选中的还是同一把武器；这把被筛掉了（比如条件是「弃置：否」、刚弃置了它）而焦点在动作区，焦点退回结果区，
/// 免得再按一下 A 就操作了顶上来的下一把
pub(super) fn refresh(w: &mut Workshop) {
    if w.page != 6 {
        return;
    }
    let key = (w.snap_gen, w.f.key());
    if w.f.view_key.as_ref() == Some(&key) {
        return;
    }
    let sel = w.snap.as_ref().and_then(|s| w.v_filter.get(w.f.rsel).and_then(|&p| s.weapons.get(p)).map(|x| x.idx));
    let snap = w.snap.as_ref();
    let vf = &mut w.v_filter;
    w.f.apply(snap, w.snap_gen, vf);
    // apply 会把选项类条件的值补上，存补完的条件，下次比较才不会白算一遍
    w.f.view_key = Some((w.snap_gen, w.f.key()));
    let now = sel.and_then(|k| w.snap.as_ref().and_then(|s| w.v_filter.iter().position(|&p| s.weapons.get(p).is_some_and(|x| x.idx == k))));
    match now {
        Some(p) => w.f.rsel = p,
        None => {
            if w.f.focus == Focus::Act {
                w.f.focus = Focus::Result;
            }
            w.f.rsel = w.f.rsel.min(w.v_filter.len().saturating_sub(1));
        }
    }
}

pub(super) fn loading(w: &Workshop) -> bool {
    w.f.metrics_asked && !w.snap.as_ref().is_some_and(|s| s.metrics_done)
}

pub(super) fn data_busy(w: &Workshop) -> bool {
    loading(w)
}

pub(super) fn request_metrics(w: &mut Workshop) {
    if !w.f.metrics_confirmed || w.f.metrics_asked { return; }
    w.f.metrics_asked = true;
    w.reqs.push(Req::Want("m\n".to_string()));
    w.loading = 30;
}

pub(super) fn asks(w: &Workshop, s: &Snap) -> Vec<Ask> {
    near(&w.v_filter, w.f.top, LIST_VIS, LIST_MARGIN, w.f.rsel)
        .into_iter()
        .filter_map(|p| s.weapons.get(p).map(|w| Ask::W(w.idx)))
        .collect()
}

pub(super) fn handle(w: &mut Workshop, a: Act) {
    w.handle_filter(a);
}

pub(super) fn confirm_pending(w: &Workshop) -> bool {
    w.f.pending.is_some()
}

pub(super) fn tick_confirm(w: &mut Workshop, dt: f32) {
    if w.f.pending.is_some() { w.f.confirm_t += dt; } else { w.f.confirm_t = 0.0; }
}

pub(super) fn scroll_info(w: &Workshop, sc: Scroll) -> Option<(usize, usize, usize)> {
    match sc {
        Scroll::FResult => Some((w.f.top, LIST_VIS, w.v_filter.len())),
        Scroll::FCond => Some((w.f.ctop, F_VIS, F_CONDS)),
        Scroll::FSort => Some((w.f.sort_top, SORT_VIS, SORT_N)),
        _ => None,
    }
}

pub(super) fn set_top(w: &mut Workshop, sc: Scroll, top: usize) -> bool {
    match sc {
        Scroll::FResult => { w.f.top = top; true }
        Scroll::FCond => { w.f.ctop = top; true }
        Scroll::FSort => { w.f.sort_top = top; true }
        _ => false,
    }
}

pub(super) fn scroll_of(h: Hit) -> Option<Scroll> {
    match h {
        Hit::FResult(_) => Some(Scroll::FResult),
        Hit::FCond(_) | Hit::FEnable(_) | Hit::FStep(..) | Hit::FCmp(_) | Hit::FClear(_) => Some(Scroll::FCond),
        Hit::Area(Scroll::FSort) | Hit::FSortRow(_) => Some(Scroll::FSort),
        _ => None,
    }
}

pub(super) fn is_button_hit(h: Hit) -> bool {
    matches!(
        h,
        Hit::FCalc | Hit::FSave | Hit::FLoad | Hit::FAnd | Hit::FPreview | Hit::FEnable(_) | Hit::FStep(..) | Hit::FCmp(_) | Hit::FClear(_)
            | Hit::FClearAll | Hit::FSortBtn | Hit::FSortOrd | Hit::FSortRow(_) | Hit::FAct(_)
    )
}

/// 筛选页自己的鼠标命中；返回 true 表示已消费，ui.rs 不再处理。
pub(super) fn mouse(w: &mut Workshop, hit: Option<Hit>) -> bool {
    match hit {
        Some(Hit::Ok) => { w.handle_filter(Act { a: true, ..Act::default() }); true }
        Some(Hit::Cancel) => { w.handle_filter(Act { b: true, ..Act::default() }); true }
        Some(Hit::Guide(k)) if k.a => { w.mouse_guide_a(); true }
        Some(Hit::FCalc) => { w.mouse_focus_tool(5); w.f.confirm_metrics(); true }
        Some(Hit::FSave) => { w.mouse_focus_tool(6); save_filter(w); true }
        Some(Hit::FLoad) => { w.mouse_focus_tool(7); load_filter(w); true }
        Some(Hit::FAnd) => { w.mouse_focus_tool(0); w.f.toggle_and(); true }
        Some(Hit::FPreview) => { w.mouse_focus_tool(1); w.f.toggle_preview(); true }
        Some(Hit::FCond(i)) => { w.mouse_focus_cond(i); true }
        Some(Hit::FEnable(i)) => { w.mouse_focus_cond(i); w.f.toggle_enable(i); true }
        Some(Hit::FStep(i, d)) => { w.mouse_focus_cond(i); w.filter_step(i, d); true }
        Some(Hit::FCmp(i)) => { w.mouse_focus_cond(i); w.f.toggle_cmp(i); true }
        Some(Hit::FClear(i)) => { w.mouse_focus_cond(i); w.f.clear_one(i); true }
        Some(Hit::FClearAll) => { w.mouse_focus_tool(4); w.f.clear_all(); true }
        Some(Hit::FSortBtn) => { w.mouse_focus_tool(2); w.f.toggle_sort_menu(); true }
        Some(Hit::FSortOrd) => { w.mouse_focus_tool(3); w.f.toggle_order(); true }
        Some(Hit::FSortRow(i)) => { w.f.pick_sort(i); true }
        Some(Hit::FAct(i)) => { w.mouse_act_click(i); true }
        Some(Hit::FResult(i)) => { w.mouse_result_click(i); true }
        _ => false,
    }
}

pub(super) fn draw(w: &mut Workshop, d: &mut Draw<'_>) {
    w.draw_filter(d);
}

pub(super) fn title_count(w: &Workshop) -> u32 {
    w.v_filter.len() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(idx: u32, rar: usize, base: f32, pre: f32, weight: f32) -> String {
        let z = "0,0,0,0,0";
        format!(
            "w\t{idx}\t{rar}\t0\t0\t1\t0\t{idx}\t-\t0\t{idx}\n\
             m\t{idx}\t{idx}\t0\t{base:.1},0,0,0,0\t10,0,0,0,0\t100\t{z}\t0\t{weight:.1}\t0,0,0,0,0\t\
             {pre:.1},0,0,0,0\t10,0,0,0,0\t100\t{z}\t0\t{weight:.1}\t0,0,0,0,0\t0\t0\t\n"
        )
    }

    fn line_with_flags(idx: u32, worn: u8, locked: u8, discard: u8) -> String {
        line(idx, 3, 100.0, 100.0, 5.0).replacen(
            &format!("w\t{idx}\t3\t0\t0\t1\t0\t{idx}\t-\t0\t{idx}\n"),
            &format!("w\t{idx}\t3\t{worn}\t{locked}\t1\t0\t{idx}\t-\t{discard}\t{idx}\n"),
            1,
        )
    }

    fn snap() -> Snap {
        let mut t = String::from("lang\t0\n");
        t += &line(1, 3, 100.0, 100.0, 5.0);
        t += &line(2, 0, 50.0, 200.0, 10.0);
        t += "mdone\n";
        Snap::parse(&t)
    }

    #[test]
    fn independent_sort_uses_acquired_and_status_values() {
        let mut t = String::from("lang\t0\n");
        t += &line(1, 3, 100.0, 100.0, 5.0);
        t += &line(2, 0, 50.0, 200.0, 10.0);
        t += "mst\t1\t10.0,0.0,0.0,0.0,0.0,0.0,0.0\t2\n";
        t += "mst\t2\t50.0,0.0,0.0,0.0,0.0,0.0,0.0\t1\n";
        t += "mdone\n";
        let mut w = Workshop::default();
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        assert_eq!(w.v_filter, vec![1, 0], "默认获取时间倒序：新的在前");

        w.f.pick_sort(9); // 异常累计值
        w.f.conds[Kind::Status as usize].idx = 0; // 出血管
        w.f.asc = false;
        w.refresh_views();
        assert_eq!(w.v_filter, vec![1, 0], "异常累计值倒序：50 在前");

        w.f.toggle_order();
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0, 1], "异常累计值正序：10 在前");

        w.f.pick_sort(8); // 异常类别，按首个异常序号
        w.f.asc = false;
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0, 1], "异常类别倒序：首个异常 2 在前");
    }

    #[test]
    fn all_sort_items_direction_value_and_tie_break() {
        fn build() -> Snap {
            let csv = |v: f32| format!("{v:.1},{v:.1},{v:.1},{v:.1},{v:.1}");
            let mut t = String::from("lang\t0\n");
            for (idx, high, order) in [(1u32, false, 1u32), (2, false, 3), (3, true, 2)] {
                let val = if high { 20.0 } else { 10.0 };
                let rar = if high { 2 } else { 1 };
                let wtype = if high { 50 } else { 0 };
                let spec = if high { "specB" } else { "specA" };
                let res = if high { "SchoolB" } else { "SchoolA" };
                let yes = if high { 0 } else { 1 };
                let status_first = if high { 2 } else { 1 };
                let level = if high { 20 } else { 10 };
                let nums = csv(val);
                t += &format!(
                    "w\t{idx}\t{rar}\t0\t{yes}\t{wtype}\t0\t{order}\t{spec}\t{yes}\t{idx}\n\
                     m\t{idx}\t{idx}\t{level}\t{nums}\t{nums}\t100\t{nums}\t{level}\t{val:.1}\t{nums}\t\
                     {nums}\t{nums}\t100\t{nums}\t{level}\t{val:.1}\t{nums}\t{yes}\t0\t{res}\n\
                     mst\t{idx}\t{val:.1},0,0,0,0,0,0\t{status_first}\n\
                     ms\t{idx}\t{val:.1}\t{val:.1}\n\
                     wop\t{idx}\t{val:.1}\n"
                );
            }
            t += "mdone\n";
            Snap::parse(&t)
        }

        let mut f = FilterState::default();
        f.ensure();
        let codex = Codex::default();
        for sort in 0..SORT_N {
            let s = build();
            let lists = DedupLists::build(&s, 0);
            let vals: Vec<f32> = s.weapons.iter().map(|w| {
                let m = s.metrics.get(&w.idx).expect("每把武器都有数值");
                f.sort_value(sort, &s, w, m, false, 0, &codex, &lists)
            }).collect();
            if sort == 0 {
                assert_eq!(vals, vec![1.0, 3.0, 2.0], "获取时间按 w.sort 取值");
            } else {
                assert_eq!(vals[0], vals[1], "排序 {sort} 的两把低值武器应并列");
                assert!(vals[2] > vals[0], "排序 {sort} 的高值武器取值应更大：{vals:?}");
            }

            let mut w = Workshop::default();
            w.set_snap(s);
            w.page = 6;
            w.f.ensure();
            w.f.pick_sort(sort);
            w.f.asc = false;
            w.refresh_views();
            let desc = if sort == 0 { vec![1, 2, 0] } else { vec![2, 1, 0] };
            assert_eq!(w.v_filter, desc, "排序 {sort} 倒序方向 / 并列兜底");
            w.f.asc = true;
            w.refresh_views();
            let asc = if sort == 0 { vec![0, 2, 1] } else { vec![1, 0, 2] };
            assert_eq!(w.v_filter, asc, "排序 {sort} 正序方向 / 并列兜底");
        }
    }

    /// 878 件级别的快照下排序仍正确（审查报告 F2：原来比较器里现算去重列表，量大时是平方级开销；
    /// 改成一次算好每件武器的主值再排，这里只断言结果正确性，不对耗时断言避免不稳定）
    #[test]
    fn sort_stays_correct_on_a_large_inventory() {
        let n = 500u32;
        let mut t = String::from("lang\t0\n");
        for k in 1..=n {
            let r = k % 3; // 三种具体类型轮着来
            let high = k % 2 == 0;
            let val = if high { 20.0 } else { 10.0 };
            let nums = format!("{val:.1},{val:.1},{val:.1},{val:.1},{val:.1}");
            t += &format!(
                "w\t{k}\t2\t0\t0\t{r}\t0\t{k}\t-\t0\t{k}\n\
                 m\t{k}\t{k}\t10\t{nums}\t{nums}\t100\t{nums}\t10\t{val:.1}\t{nums}\t\
                 {nums}\t{nums}\t100\t{nums}\t10\t{val:.1}\t{nums}\t0\t0\t\n"
            );
        }
        t += "mdone\n";
        let s = Snap::parse(&t);
        let mut w = Workshop::default();
        w.set_snap(s);
        w.page = 6;
        w.f.ensure();
        assert_eq!(w.snap.as_ref().map(|s| s.weapons.len()), Some(n as usize));

        // 具体类型排序（正序）：类型升序换组，组内主值并列按获取时间倒序兜底
        w.f.pick_sort(4);
        w.f.asc = true;
        w.refresh_views();
        assert_eq!(w.v_filter.len(), n as usize);
        let mut prev_type: Option<u16> = None;
        let mut prev_sort = u32::MAX;
        for &i in &w.v_filter {
            let wp = &w.snap.as_ref().unwrap().weapons[i];
            if prev_type == Some(wp.wtype) {
                assert!(wp.sort < prev_sort, "同类型内按获取时间倒序：{} 排在了 {} 后面", wp.sort, prev_sort);
            } else {
                assert!(prev_type.map_or(true, |t| wp.wtype > t), "类型应按升序换组：{:?} → {}", prev_type, wp.wtype);
            }
            prev_type = Some(wp.wtype);
            prev_sort = wp.sort;
        }
        let types_seen: Vec<u16> = w.v_filter.iter().map(|&i| w.snap.as_ref().unwrap().weapons[i].wtype).collect();
        let mut changes = 1;
        for pair in types_seen.windows(2) {
            if pair[0] != pair[1] {
                changes += 1;
                assert!(pair[1] > pair[0], "类型应按升序换组：{} → {}", pair[0], pair[1]);
            }
        }
        assert_eq!(changes, 3, "三种类型各成一组且连续（{} 次换组）", changes - 1);
    }

    #[test]
    fn result_selection_never_indexes_condition_rows() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.f.rsel = 100;
        w.f.focus = Focus::Result;
        w.handle_filter(Act { b: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Cond);
        w.handle_filter(Act { down: true, a: true, ..Act::default() });
        assert!(w.f.csel < F_CONDS);
    }

    #[test]
    fn mouse_guide_a_does_not_toggle_condition() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let i = Kind::PhysB as usize;
        w.mouse_focus_cond(i);
        let before = w.f.conds[i].on;
        w.mouse_guide_a();
        assert_eq!(w.f.conds[i].on, before, "底部确认不能再启停单项筛选");
        assert_eq!(w.f.focus, Focus::Cond);
    }

    #[test]
    fn double_click_result_moves_to_actions_without_toggling_condition() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        let i = Kind::PhysB as usize;
        w.mouse_focus_cond(i);
        let before = w.f.conds[i].on;
        w.f.rsel = 1;
        w.mouse_result_click(0);
        assert_eq!(w.f.focus, Focus::Result);
        w.mouse_result_click(0);
        assert_eq!(w.f.focus, Focus::Act);
        assert_eq!(w.f.conds[i].on, before, "结果行二击不能误触条件开关");
    }

    #[test]
    fn mouse_cond_click_resets_keyboard_focus() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.f.focus = Focus::Act;
        w.mouse_focus_cond(1);
        assert_eq!(w.f.focus, Focus::Cond);
        assert_eq!(w.f.csel, 1);
        w.f.focus = Focus::Result;
        w.mouse_focus_cond(2);
        assert_eq!(w.f.focus, Focus::Cond);
        assert_eq!(w.f.csel, 2);
    }

    #[test]
    fn guide_confirm_executes_selected_action() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        w.f.rsel = 1;
        w.mouse_result_click(0);
        w.mouse_result_click(0);
        assert_eq!(w.f.focus, Focus::Act);
        w.mouse_guide_a();
        assert!(w.reqs.iter().any(|r| matches!(r, Req::Discard(_))));
    }

    #[test]
    fn bonus_and_total_use_a_step_of_100() {
        let mut w = Workshop::default();
        w.f.ensure();
        for k in [Kind::PhysA, Kind::MagicA, Kind::FireA, Kind::ThunderA, Kind::HolyA, Kind::TotalAtk] {
            let idx = k as usize;
            w.f.step_clamped(idx, 1, usize::MAX);
            assert_eq!(w.f.conds[idx].num, 100.0, "{k:?} 的步长应为 100");
            w.f.step_clamped(idx, -1, usize::MAX);
            assert_eq!(w.f.conds[idx].num, 0.0);
        }
        let physb = Kind::PhysB as usize;
        w.f.step_clamped(physb, 1, usize::MAX);
        assert_eq!(w.f.conds[physb].num, 10.0, "物理基础仍保持步长 10");
    }

    /// 重算（data_busy）期间批量确认弹窗开着：按 B 是取消弹窗，不是关工坊（审查报告 F10）
    #[test]
    fn b_cancels_pending_dialog_while_metrics_are_computing() {
        let mut w = Workshop::default();
        let mut t = String::from("lang\t0\n");
        t += &line(1, 3, 100.0, 100.0, 5.0); // 没有 mdone：数值还没算完
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        w.f.confirm_metrics();
        w.f.metrics_asked = true; // data_busy = 问过 && 没算完
        w.f.pending = Some(1);
        w.handle(Act { b: true, ..Act::default() });
        assert!(w.f.pending.is_none(), "按 B 取消弹窗");
        assert!(w.reqs.iter().all(|r| !matches!(r, Req::Close)), "不该关工坊");
        // 没有弹窗时重算期间按 B 仍然是关工坊
        w.handle(Act { b: true, ..Act::default() });
        assert!(w.reqs.iter().any(|r| matches!(r, Req::Close)), "没弹窗时 B 关工坊");
    }

    /// 词条条件和其它条件一样，A 是开关；不再往遗留 set 里勾选（审查报告 F3）
    #[test]
    fn spec_a_key_toggles_the_switch_like_other_conditions() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let i = Kind::Spec as usize;
        w.f.focus = Focus::Cond;
        w.f.csel = i;
        w.handle_filter(Act { a: true, ..Act::default() });
        assert!(w.f.conds[i].on, "A 打开词条条件");
        assert!(w.f.conds[i].set.is_empty(), "A 不再往遗留 set 里写东西");
        w.handle_filter(Act { a: true, ..Act::default() });
        assert!(!w.f.conds[i].on, "再按 A 是关");
    }

    #[test]
    fn phys_base_filters_by_base_value() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.f.and = true;
        w.f.conds[Kind::PhysB as usize].on = true;
        w.f.conds[Kind::PhysB as usize].num = 80.0;
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0], "物理基础条件应只留下基础攻击 ≥80 的武器");
    }

    #[test]
    fn toggle_and_changes_the_filter_key() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        assert!(w.f.and);
        let before = w.f.key();
        w.f.toggle_and();
        assert!(!w.f.and);
        assert_ne!(before, w.f.key());
        w.f.toggle_and();
        assert!(w.f.and);
    }

    #[test]
    fn multi_choice_conditions_have_concrete_options() {
        let mut t = String::from("lang\t0\nw\t1\t3\t0\t0\t1\t0\t5\tdr_test\t0\t1\n");
        t += "m\t1\t1\t0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t1\t0\t火焰\n";
        t += "mdone\n";
        let s = Snap::parse(&t);
        let mut w = Workshop::default();
        w.set_snap(s);
        w.page = 6;
        w.f.ensure();
        let c = std::mem::take(&mut w.codex);
        assert_eq!(w.f.choices(Kind::Spec as usize, w.snap.as_ref(), 0, &c, w.snap_gen), vec!["dr_test"]);
        assert_eq!(w.f.choices(Kind::School as usize, w.snap.as_ref(), 0, &c, w.snap_gen), vec!["火焰"]);
        assert_eq!(w.f.choices(Kind::Status as usize, w.snap.as_ref(), 0, &c, w.snap_gen).len(), 7);
        w.codex = c;
    }

    #[test]
    fn spell_power_is_numeric_step_100_and_previewable() {
        let mut t = String::from("lang\t0\nw\t1\t3\t0\t0\t1\t0\t5\t-\t0\t1\n");
        t += "m\t1\t1\t0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t0\t0\t\n";
        t += "ms\t1\t350.0\t420.0\nmdone\n";
        let mut w = Workshop::default();
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        w.f.and = true;
        let i = Kind::SpellPower as usize;
        w.filter_step(i, 1);
        assert_eq!(w.f.conds[i].num, 100.0, "法术强度步长为 100");
        w.f.conds[i].on = true;
        w.f.conds[i].num = 300.0;
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0]);
        w.f.conds[i].num = 500.0;
        w.refresh_views();
        assert!(w.v_filter.is_empty());
        w.f.conds[i].num = 400.0;
        w.f.preview = true;
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0], "预览用法术强度预测值");
    }

    #[test]
    fn status_single_select_matches_the_named_bit() {
        let mut t = String::from("lang\t0\nw\t1\t3\t0\t0\t1\t0\t5\t-\t0\t1\n");
        t += "m\t1\t1\t0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t0\t2\t\n";
        t += "mdone\n";
        let mut w = Workshop::default();
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        w.f.and = true;
        let i = Kind::Status as usize;
        w.f.conds[i].on = true;
        w.f.conds[i].idx = 1; // 中毒
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0], "异常类别单选应按 idx 找对应位掩码");
        w.f.conds[i].set.push("中毒".to_string());
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0], "旧的 set 残留不应影响单选");
    }

    #[test]
    fn yes_no_filters_use_the_right_direction() {
        let mut t = String::from("lang\t0\nw\t1\t3\t0\t1\t1\t0\t5\t-\t1\t1\n");
        t += "m\t1\t1\t0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t1\t0\t\n";
        t += "mdone\n";
        let s = Snap::parse(&t);
        for kind in [Kind::Assault, Kind::Locked, Kind::Discard] {
            let mut w = Workshop::default();
            w.set_snap(s.clone());
            w.page = 6;
            w.f.ensure();
            w.f.and = true;
            let i = kind as usize;
            w.f.conds[i].on = true;
            w.f.conds[i].idx = 1;
            w.refresh_views();
            assert_eq!(w.v_filter, vec![0], "{kind:?} 选「是」应留下真值武器");

            w.f.conds[i].idx = 2;
            w.refresh_views();
            assert!(w.v_filter.is_empty(), "{kind:?} 选「否」不应留下真值武器");
        }
    }

    #[test]
    fn school_choices_strip_parentheses_and_blocked_entry() {
        assert_eq!(clean_school("火焰(提高魔力)"), "火焰");
        assert_eq!(clean_school("圣印（测试） "), "圣印");
        assert_eq!(clean_school("火焰＋40%"), "火焰");
        let mut t = String::from("lang\t0\nw\t1\t3\t0\t0\t1\t0\t5\t-\t0\t1\n");
        t += "m\t1\t1\t0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t1\t0\t火焰(测试)＋40%,免疫力、健壮度、理智度、抗死度＋40\n";
        t += "mdone\n";
        let mut w = Workshop::default();
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        let c = std::mem::take(&mut w.codex);
        assert_eq!(w.f.choices(Kind::School as usize, w.snap.as_ref(), 0, &c, w.snap_gen), vec!["火焰"]);
        w.codex = c;

        let mut t = String::from("lang\t1\nw\t1\t3\t0\t0\t1\t0\t5\t-\t0\t1\n");
        t += "m\t1\t1\t0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t1\t0\tSchoolA,Immunity, Robustness, Focus and Vitality +40\n";
        t += "mdone\n";
        let mut w = Workshop::default();
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        let c = std::mem::take(&mut w.codex);
        assert_eq!(w.f.choices(Kind::School as usize, w.snap.as_ref(), 1, &c, w.snap_gen), vec!["SchoolA"]);
        w.codex = c;
    }

    #[test]
    fn spec_filter_keeps_its_value() {
        let mut t = String::from("lang\t0\nw\t1\t3\t0\t0\t1\t0\t5\tdr_test\t0\t1\n");
        t += "m\t1\t1\t0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t1\t0\t\n";
        t += "mdone\n";
        let mut w = Workshop::default();
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        let idx = Kind::Spec as usize;
        w.f.conds[idx].on = true;
        w.f.conds[idx].idx = 0;
        w.f.conds[idx].set.clear();
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0], "没有存值时按显示的选项筛");
        assert_eq!(w.f.conds[idx].set, vec!["dr_test".to_string()], "筛的时候把值存下");
        // 存的值背包里没有了（换了角色 / 加载别处存的预设）：筛不出，不换成列表里同一位置的别的词条
        w.f.conds[idx].set = vec!["dr_gone".to_string()];
        w.refresh_views();
        assert!(w.v_filter.is_empty());
        assert_eq!(w.f.conds[idx].idx, usize::MAX, "序号放到列表外");
        w.filter_step(idx, -1);
        assert_eq!(w.f.conds[idx].idx, 0, "再按左右回到列表里");
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0]);
    }

    #[test]
    fn wtype_filter_follows_value_across_snapshots() {
        // 两种类型 3 / 5（w 行第 5 列）；选中 5，换一个多了类型 1 的快照，序号变了，仍然筛类型 5
        let mut t = String::from("lang\t0\nw\t1\t3\t0\t0\t3\t0\t1\t-\t0\t1\nw\t2\t3\t0\t0\t5\t0\t2\t-\t0\t2\n");
        let m = |k: u32| format!("m\t{k}\t1\t0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t100,0,0,0,0\t10,0,0,0,0\t100\t0,0,0,0,0\t0\t5.0\t0,0,0,0,0\t1\t0\t\n");
        t += &m(1);
        t += &m(2);
        let mut w = Workshop::default();
        w.set_snap(Snap::parse(&(t.clone() + "mdone\n")));
        w.page = 6;
        w.f.ensure();
        let i = Kind::Wtype as usize;
        w.f.conds[i].on = true;
        w.f.conds[i].idx = 2;
        w.refresh_views();
        assert_eq!(w.f.conds[i].set, vec!["5".to_string()]);
        let hit = |w: &Workshop| w.v_filter.iter().map(|&p| w.snap.as_ref().unwrap().weapons[p].wtype).collect::<Vec<_>>();
        assert_eq!(hit(&w), vec![5]);
        let t2 = t + "w\t3\t3\t0\t0\t1\t0\t3\t-\t0\t3\n" + &m(3) + "mdone\n";
        w.set_snap(Snap::parse(&t2));
        w.refresh_views();
        assert_eq!(w.f.conds[i].idx, 3, "类型 1 排到前面，5 的序号从 2 变成 3");
        assert_eq!(hit(&w), vec![5]);
    }

    #[test]
    fn finite_choices_do_not_wrap_past_the_end() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let rar = Kind::Rarity as usize;
        w.f.conds[rar].idx = 4;
        w.filter_step(rar, 1);
        assert_eq!(w.f.conds[rar].idx, 4, "传说之后不能再加");
        w.filter_step(rar, -1);
        assert_eq!(w.f.conds[rar].idx, 3, "往回能到史诗");

        let lv = Kind::Level as usize;
        w.f.conds[lv].num = 5.0;
        w.filter_step(lv, 1);
        assert_eq!(w.f.conds[lv].num, 5.0, "强化等级最多 +5");
    }

    #[test]
    fn rarity_is_a_text_choice_not_a_number() {
        assert!(!Kind::Rarity.numeric());
        assert!(Kind::Rarity.uses_idx());

        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let idx = Kind::Rarity as usize;
        w.f.conds[idx].on = true;
        w.f.conds[idx].idx = 4; // 传说（0=不限，1=普通，2=稀有，3=史诗，4=传说）
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0], "只留下传说武器");
    }

    #[test]
    fn category_choices_start_with_any() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let l = w.lang().min(1);
        let c = std::mem::take(&mut w.codex);
        let rar = w.f.choices(Kind::Rarity as usize, Some(&w.snap.clone().unwrap()), l, &c, w.snap_gen);
        let typ = w.f.choices(Kind::Wtype as usize, Some(&w.snap.clone().unwrap()), l, &c, w.snap_gen);
        let atk = w.f.choices(Kind::Assault as usize, Some(&w.snap.clone().unwrap()), l, &c, w.snap_gen);
        assert_eq!(rar[0], any_name(l));
        assert_eq!(typ[0], any_name(l));
        assert_eq!(atk[0], any_name(l));
        w.codex = c;
    }

    #[test]
    fn and_or_and_preview_change_the_result() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.f.and = true;
        w.f.conds[Kind::PhysB as usize].on = true;
        w.f.conds[Kind::PhysB as usize].num = 80.0;
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0], "物理基础 ≥80 只有第一把");

        w.f.conds[Kind::Weight as usize].on = true;
        w.f.conds[Kind::Weight as usize].num = 1000.0;
        w.f.conds[Kind::Weight as usize].ge = false;
        w.refresh_views();
        assert_eq!(w.v_filter, vec![0], "AND：重量条件也不满足第二把");
        w.f.and = false;
        w.refresh_views();
        assert_eq!(w.v_filter.len(), 2, "OR：重量条件让两把都进来");

        w.f.and = true;
        w.f.conds[Kind::Weight as usize].on = false;
        w.f.conds[Kind::PhysB as usize].num = 150.0;
        w.refresh_views();
        assert!(w.v_filter.is_empty(), "当前值没有 150 以上的");
        w.f.preview = true;
        w.refresh_views();
        assert_eq!(w.v_filter, vec![1], "预览用 +5 满超限的数值");
    }

    #[test]
    fn batch_confirm_sends_request_and_cancel_clears_pending() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        w.f.pending = Some(1);
        w.f.confirm_t = CONFIRM_GUARD;
        w.handle_filter(Act { a: true, ..Act::default() });
        assert!(w.f.pending.is_none(), "确定后确认框要关掉");
        assert!(matches!(w.reqs.as_slice(), [Req::DiscardSet { ids, mark: true }] if ids.len() == 2));

        w.f.pending = Some(3);
        w.handle_filter(Act { b: true, ..Act::default() });
        assert!(w.f.pending.is_none(), "取消后确认框也要关掉");
        assert_eq!(w.reqs.len(), 1, "取消不应发请求");
    }

    #[test]
    fn batch_discard_dialog_accepts_ok_and_cancel() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        assert_eq!(w.batch_confirm_title(1), "批量弃置 2 件武器？");

        w.filter_act_click(1);
        assert_eq!(w.f.pending, Some(1));
        assert!(!w.waiting, "弹确认框时不能进 waiting，否则确定/取消点不到");
        w.f.confirm_t = CONFIRM_GUARD;
        w.handle_filter(Act { b: true, ..Act::default() });
        assert!(w.f.pending.is_none(), "取消只关弹窗");
        assert!(w.reqs.is_empty(), "取消不应发请求");
        assert!(!w.waiting);

        w.filter_act_click(1);
        w.f.confirm_t = CONFIRM_GUARD;
        w.handle_filter(Act { a: true, ..Act::default() });
        assert!(matches!(w.reqs.as_slice(), [Req::DiscardSet { ids, mark: true }] if ids.len() == 2));
        assert!(w.waiting, "确定后发请求并进入处理中");
    }

    #[test]
    fn batch_undiscard_ignores_locked_results() {
        let mut t = String::from("lang\t0\n");
        t += &line_with_flags(1, 0, 0, 1);
        t += &line_with_flags(2, 0, 1, 0);
        t += &line_with_flags(3, 0, 1, 0);
        t += "mdone\n";
        let mut w = Workshop::default();
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        assert_eq!(w.v_filter.len(), 3);
        assert_eq!(w.batch_confirm_title(1), "批量取消弃置 1 件武器？");

        w.filter_act_click(1);
        w.f.confirm_t = CONFIRM_GUARD;
        w.handle_filter(Act { a: true, ..Act::default() });
        assert!(
            matches!(w.reqs.as_slice(), [Req::DiscardSet { ids, mark: false }] if ids == &vec![1]),
            "锁定的未弃置武器不参与方向判断，只取消真正弃置的那把"
        );
    }

    #[test]
    fn batch_lock_confirm_title_follows_lock_state() {
        let mut t = String::from("lang\t0\n");
        t += &line_with_flags(1, 0, 0, 0);
        t += &line_with_flags(2, 0, 0, 0);
        t += "mdone\n";
        let mut w = Workshop::default();
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        assert_eq!(w.batch_confirm_title(3), "批量锁定 2 件武器？");

        let mut t = String::from("lang\t0\n");
        t += &line_with_flags(1, 0, 1, 0);
        t += &line_with_flags(2, 0, 1, 0);
        t += "mdone\n";
        w.set_snap(Snap::parse(&t));
        w.refresh_views();
        assert_eq!(w.batch_confirm_title(3), "批量取消锁定 2 件武器？");

        w.filter_act_click(3);
        w.f.confirm_t = CONFIRM_GUARD;
        w.handle_filter(Act { a: true, ..Act::default() });
        assert!(matches!(w.reqs.as_slice(), [Req::LockSet { ids, mark: false }] if ids.len() == 2));
    }

    #[test]
    fn tool_navigation_uses_visual_layout() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.f.focus = Focus::Tool;
        w.f.tool = 4;
        w.handle_filter(Act { nav_up: true, ..Act::default() });
        assert_eq!(w.f.tool, 3, "全清上面是倒序");
        w.handle_filter(Act { nav_left: true, ..Act::default() });
        assert_eq!(w.f.tool, 2, "倒序左边回到排序");
        w.handle_filter(Act { nav_down: true, ..Act::default() });
        assert_eq!(w.f.tool, 0, "排序下面是同时生效");
        w.handle_filter(Act { nav_right: true, ..Act::default() });
        assert_eq!(w.f.tool, 4, "同时生效右边是全清");
        w.handle_filter(Act { nav_down: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Cond, "底行下面是筛选单项");
        w.f.focus = Focus::Tool;
        w.f.tool = 5;
        w.handle_filter(Act { nav_up: true, ..Act::default() });
        assert_eq!(w.f.tool, 5, "开始筛选在最上面，再往上不动");
        w.handle_filter(Act { nav_right: true, ..Act::default() });
        assert_eq!(w.f.tool, 6, "开始筛选右边是保存筛选");
        w.handle_filter(Act { nav_down: true, ..Act::default() });
        assert_eq!(w.f.tool, 7, "保存筛选下面是加载筛选");
        w.handle_filter(Act { nav_left: true, ..Act::default() });
        assert_eq!(w.f.tool, 1, "加载筛选左边是预览");
        w.handle_filter(Act { nav_up: true, ..Act::default() });
        assert_eq!(w.f.tool, 5, "预览上面是开始筛选");
    }

    #[test]
    fn nav_left_right_switch_focus_without_changing_condition_value() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let i = Kind::PhysB as usize;
        w.f.focus = Focus::Cond;
        w.f.csel = i;
        let before = w.f.conds[i].clone();
        w.handle_filter(Act { nav_left: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Tool);
        assert_eq!(w.f.tool, 0);
        assert_eq!(w.f.conds[i], before, "WASD 的左右不应改条件数值");
        w.handle_filter(Act { nav_right: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Tool);
        assert_eq!(w.f.tool, 4, "同时生效右边是全清");
        w.handle_filter(Act { nav_right: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Result);
        w.handle_filter(Act { nav_left: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Cond);
    }

    #[test]
    fn arrow_left_right_still_change_condition_value() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let i = Kind::PhysB as usize;
        w.f.focus = Focus::Cond;
        w.f.csel = i;
        let before = w.f.conds[i].num;
        w.handle_filter(Act { right: true, ..Act::default() });
        assert_ne!(w.f.conds[i].num, before, "方向键右仍是条件数值 +");
        assert_eq!(w.f.focus, Focus::Cond, "方向键左右不能切走焦点");
    }

    /// 用户 2026-11-29 重述的按键表：LB/RB 在筛选页只做左右切换，不再调行内第二阈值
    #[test]
    fn lb_rb_only_switch_focus_horizontally() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let i = Kind::PhysB as usize;
        w.f.focus = Focus::Cond;
        w.f.csel = i;
        let before = w.f.conds[i].clone();
        w.handle_filter(Act { lb: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Tool, "条件区 LB = 左切到工具区");
        assert_eq!(w.f.conds[i], before, "LB 不再改条件数值");
        w.f.focus = Focus::Cond;
        w.handle_filter(Act { rb: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Result, "条件区 RB = 右切到结果区");
        w.handle_filter(Act { lb: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Cond, "结果区 LB = 回条件区");
        w.f.focus = Focus::Act;
        w.f.act = 2;
        w.handle_filter(Act { lb: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Result, "动作区 LB = 回结果区");
        w.f.focus = Focus::Result;
        w.handle_filter(Act { rb: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Act, "结果区 RB = 进动作区");
        // 工具区：RB 右切到下一个按钮
        w.f.focus = Focus::Tool;
        w.f.tool = 5;
        w.handle_filter(Act { rb: true, ..Act::default() });
        assert_eq!(w.f.tool, 6, "工具区 RB 右切按钮");
    }

    /// BACK 只对数值类条件切 ≥/≤；选项类（稀有度等）没有比较符，不响应
    #[test]
    fn back_toggles_compare_only_for_numeric_conditions() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let num = Kind::PhysB as usize;
        w.f.focus = Focus::Cond;
        w.f.csel = num;
        let before = w.f.conds[num].ge;
        w.handle_filter(Act { back: true, ..Act::default() });
        assert_ne!(w.f.conds[num].ge, before, "数值类 BACK 切 ≥/≤");
        let rar = Kind::Rarity as usize;
        w.f.csel = rar;
        let before = w.f.conds[rar].ge;
        w.handle_filter(Act { back: true, ..Act::default() });
        assert_eq!(w.f.conds[rar].ge, before, "选项类 BACK 不响应");
    }

    /// 绘制帧只抽可见窗口 ± 余量的行 + 详情行，不再整包克隆（审查报告 F2 满额评估）
    #[test]
    fn filter_frame_extracts_the_visible_window_only() {
        let mut w = Workshop::default();
        let mut t = String::from("lang\t0\n");
        for k in 1..=30u32 {
            t += &line(k, 3, 100.0, 100.0, 5.0);
        }
        t += "mdone\n";
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        assert_eq!(w.v_filter.len(), 30);
        w.f.top = 12; // 窗口 = 12..21，加余量 = 6..27
        w.f.rsel = 0; // 选中行在窗口外：详情仍要单独抽到
        w.refresh_views();
        let frame = w.filter_frame();
        assert_eq!(frame.count, 30);
        assert_eq!(frame.metrics_done, Some(true));
        let rows: Vec<usize> = frame.rows.iter().map(|&(i, _)| i).collect();
        assert_eq!(rows, (6..27).collect::<Vec<_>>(), "抽取范围 = 可见窗口 ± 余量");
        assert!(!rows.contains(&0), "窗口外的普通行不抽");
        let Some((wp, m)) = &frame.detail else { panic!("rsel=0 的详情要单独抽到") };
        assert_eq!(wp.idx, 30, "默认获取时间倒序：列表第一行 = 最新加的武器 idx 30");
        assert_eq!(m.level, 0, "详情数值随行一起抽");
        // 没有快照时给默认帧
        let empty = Workshop::default().filter_frame();
        assert!(empty.rows.is_empty() && empty.detail.is_none() && empty.metrics_done.is_none());
    }

    /// 条件列表高亮上下移动时视口跟随：选到屏幕外的条目要滚进来（实机反馈，排序菜单同款行为）
    #[test]
    fn condition_list_follows_the_highlight() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.f.focus = Focus::Cond;
        w.f.csel = 0;
        w.f.ctop = 0;
        for _ in 0..15 {
            w.handle_filter(Act { down: true, ..Act::default() });
        }
        assert_eq!(w.f.csel, 15);
        assert_eq!(w.f.ctop, 7, "csel=15 超出一屏 9 行，视口应跟到 7");
        assert!(w.f.csel >= w.f.ctop && w.f.csel < w.f.ctop + F_VIS, "高亮必须在视口内");
        for _ in 0..15 {
            w.handle_filter(Act { up: true, ..Act::default() });
        }
        assert_eq!(w.f.csel, 0);
        assert_eq!(w.f.ctop, 0, "回到顶上视口也回位");
    }

    /// 结果列表高亮上下移动时视口跟随（条件列表同款）
    #[test]
    fn result_list_follows_the_highlight() {
        let mut w = Workshop::default();
        let mut t = String::from("lang\t0\n");
        for k in 1..=30u32 {
            t += &line(k, 3, 100.0, 100.0, 5.0);
        }
        t += "mdone\n";
        w.set_snap(Snap::parse(&t));
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        assert_eq!(w.v_filter.len(), 30);
        w.f.focus = Focus::Result;
        w.f.rsel = 0;
        w.f.top = 0;
        for _ in 0..20 {
            w.handle_filter(Act { down: true, ..Act::default() });
        }
        assert_eq!(w.f.rsel, 20);
        assert_eq!(w.f.top, 12, "rsel=20 超出一屏 9 行，视口应跟到 12");
        assert!(w.f.rsel >= w.f.top && w.f.rsel < w.f.top + RESULT_VIS, "高亮必须在视口内");
        for _ in 0..20 {
            w.handle_filter(Act { up: true, ..Act::default() });
        }
        assert_eq!(w.f.rsel, 0);
        assert_eq!(w.f.top, 0, "回到顶上视口也回位");
    }

    /// 十字键左右在结果区 / 动作区彻底无作用（用户按键表：仅用于筛选项目调整）
    #[test]
    fn dpad_left_right_do_nothing_outside_conditions() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        w.f.focus = Focus::Result;
        w.f.rsel = 1;
        w.handle_filter(Act { left: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Result, "结果区十字键左无作用");
        w.handle_filter(Act { right: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Result, "结果区十字键右无作用");
        w.f.focus = Focus::Act;
        w.f.act = 2;
        w.handle_filter(Act { left: true, ..Act::default() });
        assert_eq!(w.f.act, 2, "动作区十字键左无作用");
        w.handle_filter(Act { right: true, ..Act::default() });
        assert_eq!(w.f.act, 2, "动作区十字键右无作用");
    }

    #[test]
    fn cond_edges_enter_tool_and_result() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.f.focus = Focus::Cond;
        w.f.csel = 0;
        w.handle_filter(Act { nav_up: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Tool);
        assert_eq!(w.f.tool, 0);
        w.f.focus = Focus::Cond;
        w.f.csel = F_CONDS - 1;
        w.handle_filter(Act { nav_down: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Result);
    }

    #[test]
    fn act_nav_left_returns_result_and_confirm_executes() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.refresh_views();
        w.f.focus = Focus::Act;
        w.f.act = 3;
        w.handle_filter(Act { nav_left: true, ..Act::default() });
        assert_eq!(w.f.focus, Focus::Result);
        w.f.focus = Focus::Act;
        w.f.act = 3;
        w.f.rsel = 1;
        w.handle_filter(Act { nav_right: true, ..Act::default() });
        assert_eq!(w.f.act, 4, "WASD 的右在动作区顺着走到下一项");
    }

    #[test]
    fn tool_confirm_executes_selected_button() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.f.focus = Focus::Tool;
        w.f.tool = 0;
        let before = w.f.and;
        w.handle_filter(Act { a: true, ..Act::default() });
        assert_ne!(w.f.and, before, "确认应执行当前顶部按钮");
        assert_eq!(w.f.focus, Focus::Tool, "执行后仍留在 Tool 区");
    }

    #[test]
    fn x_or_tab_resets_only_current_condition() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let i = Kind::PhysB as usize;
        w.f.focus = Focus::Cond;
        w.f.csel = i;
        w.f.conds[i] = Cond {
            kind: Kind::PhysB,
            on: true,
            ge: false,
            num: 123.0,
            num2: 45.0,
            set: vec!["测试".to_string()],
            idx: 3,
        };
        let other = w.f.conds[Kind::Rarity as usize].clone();
        w.handle_filter(Act { x: true, ..Act::default() });
        assert_eq!(w.f.conds[i], Cond { kind: Kind::PhysB, ..Cond::default() }, "X / Tab 应重置当前单项");
        assert_eq!(w.f.conds[Kind::Rarity as usize], other, "其它条件不受影响");
    }

    #[test]
    fn overlimit_filter_uses_each_weapons_own_percentage() {
        let mut s = snap();
        s.weapons[0].ocap[0] = Some([100.0, 100.0, 100.0, 114.0, 1.0]);
        s.weapons[1].ocap[0] = Some([100.0, 100.0, 100.0, 108.0, 1.0]);
        let mut w = Workshop::default();
        w.set_snap(s);
        w.page = 6;
        w.f.ensure();
        w.f.conds[Kind::Overlimit as usize] = Cond {
            kind: Kind::Overlimit,
            on: true,
            ge: true,
            num: 12.0,
            ..Cond::default()
        };
        w.refresh_views();
        assert_eq!(w.v_filter.len(), 1, "只有 14% 的武器满足 >= 12");
        assert_eq!(w.v_filter[0], 0);
    }

    #[test]
    fn overlimit_step_is_one() {
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        let i = Kind::Overlimit as usize;
        w.f.step_clamped(i, 1, usize::MAX);
        assert_eq!(w.f.conds[i].num, 1.0, "超限筛选步长应为 1");
        w.f.step_clamped(i, 1, usize::MAX);
        assert_eq!(w.f.conds[i].num, 2.0);
    }

    #[test]
    fn overlimit_le_one_excludes_ten() {
        let mut t = String::from("lang\t0\n");
        t += &line(1, 3, 100.0, 100.0, 5.0);
        t += &line(2, 0, 50.0, 200.0, 10.0);
        t += &line(3, 0, 50.0, 200.0, 10.0);
        t += "mdone\n";
        let mut s = Snap::parse(&t);
        s.weapons[0].ocap[0] = Some([100.0, 100.0, 100.0, 100.0, 1.0]);
        s.weapons[1].ocap[0] = Some([100.0, 100.0, 100.0, 101.0, 1.0]);
        s.weapons[2].ocap[0] = Some([100.0, 100.0, 100.0, 110.0, 1.0]);
        let mut w = Workshop::default();
        w.set_snap(s);
        w.page = 6;
        w.f.ensure();
        w.f.conds[Kind::Overlimit as usize] = Cond {
            kind: Kind::Overlimit,
            on: true,
            ge: false,
            num: 1.0,
            ..Cond::default()
        };
        w.refresh_views();
        assert_eq!(w.v_filter.len(), 2, "<=1 只应包含 0% 和 1%，不能包含 10%");
        assert!(!w.v_filter.contains(&2));
    }

    #[test]
    fn critical_is_not_a_single_filter() {
        let mut w = Workshop::default();
        w.f.ensure();
        assert_eq!(F_CONDS, all_kinds().len(), "条件数量应等于条件种类数");
        assert_eq!(F_CONDS, 31, "删除致命一击后应为 31 个条件");
        let labels: Vec<String> = w.f.conds.iter().map(|c| c.kind.label(0, &w.codex)).collect();
        assert!(!labels.iter().any(|x| x == "致命一击"), "单项筛选不应再出现致命一击");
    }

    #[test]
    fn metrics_request_requires_manual_confirm() {
        let mut w = Workshop::default();
        w.page = 6;
        w.f.ensure();
        request_metrics(&mut w);
        assert!(w.reqs.is_empty(), "未点开始筛选不能请求全量数值");
        w.f.confirm_metrics();
        request_metrics(&mut w);
        assert_eq!(w.reqs.len(), 1, "确认后只发一次数值批请求");
        assert!(matches!(&w.reqs[0], Req::Want(t) if t == "m\n"));
        request_metrics(&mut w);
        assert_eq!(w.reqs.len(), 1, "重复调用不能再发请求");
    }

    #[test]
    fn reset_rearms_manual_confirm_but_new_snap_does_not() {
        let mut w = Workshop::default();
        w.f.metrics_confirmed = true;
        w.set_snap(snap());
        assert!(w.f.metrics_confirmed, "同一工坊会话换快照不重新要求确认");
        assert!(!w.f.metrics_asked, "换快照仍要重新拿数值");
        w.reset();
        assert!(!w.f.metrics_confirmed, "重新打开工坊要重新确认");
    }

    #[test]
    fn calc_button_confirms_metrics() {
        let mut w = Workshop::default();
        w.page = 6;
        w.f.ensure();
        assert!(mouse(&mut w, Some(Hit::FCalc)));
        assert!(w.f.metrics_confirmed, "点开始筛选后允许计算");
        assert_eq!(w.f.tool, 5);
        assert_eq!(w.f.focus, Focus::Tool);
    }

    #[test]
    fn preset_round_trip_keeps_filter_state() {
        let mut f = FilterState::default();
        f.ensure();
        f.and = false;
        f.preview = true;
        f.sort = 9;
        f.asc = true;
        let i = Kind::PhysA as usize;
        f.conds[i].on = true;
        f.conds[i].ge = false;
        f.conds[i].num = 12.5;
        f.conds[i].num2 = -1.0;
        f.conds[i].idx = 2;
        f.conds[i].set.push("测试\t名\\".to_string());
        let text = serialize_preset(&f);
        let (and, preview, sort, asc, conds) = parse_preset(&text).expect("版本正确应能解析");
        assert!(!and && preview && asc);
        assert_eq!(sort, 9);
        assert_eq!(conds[i].on, true);
        assert_eq!(conds[i].ge, false);
        assert_eq!(conds[i].num.to_bits(), 12.5f32.to_bits());
        assert_eq!(conds[i].num2.to_bits(), (-1.0f32).to_bits());
        assert_eq!(conds[i].idx, 2);
        assert_eq!(conds[i].set, vec!["测试\t名\\"]);
    }

    #[test]
    fn preset_rejects_wrong_version_and_missing_conditions() {
        let mut f = FilterState::default();
        f.ensure();
        let text = serialize_preset(&f);
        let wrong = text.replace("v\t1.0.0", "v\t2.0.0");
        assert!(parse_preset(&wrong).is_none(), "版本不同按默认筛选");
        let missing = text.lines().filter(|l| !l.starts_with("cond\tRarity")).collect::<Vec<_>>().join("\n");
        assert!(parse_preset(&missing).is_none(), "条件不全按默认筛选");
    }

    #[test]
    fn preset_ignores_legacy_sort_keys() {
        let mut f = FilterState::default();
        f.ensure();
        f.sort = 5;
        f.asc = true;
        let text = serialize_preset(&f)
            .replace("sort_item\t5", "sort\t32")
            .replace("sort_asc\t1", "asc\t1");
        let (_, _, sort, asc, _) = parse_preset(&text).expect("筛选条件仍然有效");
        assert_eq!(sort, 0, "旧 sort 编号不再解释成新排序项");
        assert!(!asc, "旧 asc 行不再生效");
    }

    #[test]
    fn sort_menu_is_independent_from_filter_conditions() {
        assert_eq!(SORT_N, 33);
        assert_eq!(sort_kind(0), None, "获取时间不是筛选单项");
        assert_eq!(sort_kind(9), None, "异常累计值不是筛选单项");
        assert_eq!(sort_kind(8), Some(Kind::Status));
        assert_eq!(sort_kind(32), Some(Kind::Boost));
    }

    #[test]
    fn sort_menu_wheel_and_keyboard_keep_view_visible() {
        assert_eq!(scroll_of(Hit::FSortRow(0)), Some(Scroll::FSort));
        assert_eq!(scroll_of(Hit::Area(Scroll::FSort)), Some(Scroll::FSort));
        let mut w = Workshop::default();
        w.set_snap(snap());
        w.page = 6;
        w.f.ensure();
        w.f.pick_sort(0);
        w.f.toggle_sort_menu();
        assert_eq!(w.f.sort_menu, Some(0));
        assert_eq!(w.f.sort_top, 0);

        w.wheel(Scroll::FSort, 1);
        assert_eq!(w.f.sort_top, WHEEL_ROWS);
        assert_eq!(w.f.sort_menu, Some(0), "滚轮只翻视口，不改选中项");
        for _ in 0..30 { w.wheel(Scroll::FSort, 1); }
        assert_eq!(w.f.sort_top, SORT_N - SORT_VIS);
        for _ in 0..30 { w.wheel(Scroll::FSort, -1); }
        assert_eq!(w.f.sort_top, 0);

        w.f.ensure_sort_top(SORT_N - 1);
        assert_eq!(w.f.sort_top, SORT_N - SORT_VIS);
        w.f.ensure_sort_top(0);
        assert_eq!(w.f.sort_top, 0);
    }

    #[test]
    fn filter_tip_is_transient_and_separate_from_msg() {
        let mut w = Workshop::default();
        set_tip(&mut w, true, "当前筛选已保存".to_string());
        assert!(matches!(&w.filter_tip, Some((true, m, t)) if m == "当前筛选已保存" && *t == 1.5));
        assert!(w.msg.is_none(), "专用短提示不应影响 self.msg");
    }
}
