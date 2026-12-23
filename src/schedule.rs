//! 建具表・面積表（図形の情報から表を作る）。CSV に書き出したり、図面に表として置いたりする

use crate::arch::OpeningKind;
use crate::model::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Openings,
    Areas,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::Openings => "建具表",
            Kind::Areas => "面積表",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub title: String,
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// 合計の行
    pub foot: Option<Vec<String>>,
    /// 数字の列（右寄せ）
    pub numeric: Vec<bool>,
}

/// 1㎡ = 0.3025 坪
const TSUBO: f64 = 0.3025;

/// 建具表。同じ記号（記号が空なら同じ種類・幅・高さ）をまとめて数える。シンボルの中のドア・窓も数える
pub fn opening_table(doc: &Doc) -> Table {
    // シンボルの中も見る（ドア・窓はばらさずに集める）
    fn collect(s: &Shape, depth: usize, out: &mut Vec<Shape>) {
        match s.geom {
            Geom::Opening { .. } => out.push(s.clone()),
            Geom::Symbol { .. } if depth < 8 => s.world_parts().iter().for_each(|p| collect(p, depth + 1, out)),
            _ => {}
        }
    }
    let mut all = vec![];
    doc.shapes.iter().for_each(|s| collect(s, 0, &mut all));
    // (記号, 種類, 幅, 高さ) → 数
    let mut named: BTreeMap<(String, usize, i64, i64), usize> = BTreeMap::new();
    let mut unnamed: BTreeMap<(usize, i64, i64), usize> = BTreeMap::new();
    let kind_index = |k: OpeningKind| OpeningKind::ALL.iter().position(|&x| x == k).unwrap_or(0);
    for s in &all {
        let Geom::Opening { w, h, kind, mark, .. } = &s.geom else { continue };
        let key = (kind_index(*kind), w.round() as i64, h.round() as i64);
        if mark.trim().is_empty() {
            *unnamed.entry(key).or_default() += 1;
        } else {
            *named.entry((mark.trim().to_owned(), key.0, key.1, key.2)).or_default() += 1;
        }
    }
    let used: Vec<String> = named.keys().map(|k| k.0.clone()).collect();
    let mut rows: Vec<(String, usize, i64, i64, usize)> = named.into_iter().map(|((m, k, w, h), n)| (m, k, w, h, n)).collect();
    // 記号のないものに D1, D2… / W1, W2… を付ける（使っている記号は飛ばす）
    let (mut dn, mut wn) = (0, 0);
    for ((k, w, h), n) in unnamed {
        let win = OpeningKind::ALL[k].is_window();
        let mark = loop {
            let c = if win {
                wn += 1;
                format!("W{wn}")
            } else {
                dn += 1;
                format!("D{dn}")
            };
            if !used.contains(&c) {
                break c;
            }
        };
        rows.push((mark, k, w, h, n));
    }
    // ドアが先、窓が後。その中は記号の順（D2 < D10 になるよう数字で比べる）
    rows.sort_by(|a, b| {
        let wa = OpeningKind::ALL[a.1].is_window();
        let wb = OpeningKind::ALL[b.1].is_window();
        wa.cmp(&wb).then_with(|| mark_key(&a.0).cmp(&mark_key(&b.0)))
    });
    let total: usize = rows.iter().map(|r| r.4).sum();
    Table {
        title: "建具表".into(),
        head: ["記号", "種類", "幅", "高さ", "箇所"].map(String::from).to_vec(),
        rows: rows.into_iter().map(|(m, k, w, h, n)| vec![m, OpeningKind::ALL[k].label().to_owned(), w.to_string(), h.to_string(), n.to_string()]).collect(),
        foot: (total > 0).then(|| vec!["合計".into(), String::new(), String::new(), String::new(), total.to_string()]),
        numeric: vec![false, false, true, true, true],
    }
}

fn mark_key(m: &str) -> (String, u64, String) {
    let head: String = m.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let rest = &m[head.len()..];
    let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    (head, num.parse().unwrap_or(0), rest[num.len()..].to_owned())
}

/// 閉じた図形の面積（mm²）
pub fn area_of(s: &Shape) -> Option<f64> {
    match &s.geom {
        Geom::Rect { a, b } => Some(((b.x - a.x) * (b.y - a.y)).abs()),
        Geom::Poly { pts, closed: true } if pts.len() >= 3 => Some(poly_area(pts).abs()),
        Geom::Circle { r, .. } => Some(std::f64::consts::PI * r * r),
        _ => None,
    }
}

fn poly_area(pts: &[P]) -> f64 {
    (0..pts.len()).map(|i| {
        let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
        p.x * q.y - q.x * p.y
    }).sum::<f64>() / 2.0
}

fn contains(s: &Shape, p: P) -> bool {
    match &s.geom {
        Geom::Circle { c, r } => p.dist(*c) <= *r,
        _ => s.outline().is_some_and(|o| point_in_poly(p, &o)),
    }
}

/// 面積表。見えている閉じた図形（四角形・多角形・円）の面積。class を決めればそのクラスだけ。
/// 図形の中にある文字（いちばん小さい図形に割り当て、図形の真ん中にいちばん近い1つ）を室名にする
pub fn area_table(doc: &Doc, class: Option<u32>) -> Table {
    let areas: Vec<(usize, f64)> = doc
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| doc.vis_of(s) != Vis::Hide && class.is_none_or(|c| s.class == c))
        .filter_map(|(i, s)| area_of(s).map(|a| (i, a)))
        .filter(|&(_, a)| a > 1e-6)
        .collect();
    // 文字 → それを含むいちばん小さい図形
    let mut names: BTreeMap<usize, (f64, String)> = BTreeMap::new();
    for s in &doc.shapes {
        let Geom::Text { text, .. } = &s.geom else { continue };
        let Some(c) = s.text_box() else { continue };
        let mid = c[0].mid(c[2]);
        if let Some(&(i, _)) = areas.iter().filter(|&&(i, _)| contains(&doc.shapes[i], mid)).min_by(|a, b| a.1.partial_cmp(&b.1).unwrap()) {
            let bb = doc.shapes[i].bbox();
            let d = mid.dist(bb.min.mid(bb.max));
            if names.get(&i).is_none_or(|(best, _)| d < *best) {
                names.insert(i, (d, text.replace('\n', " ")));
            }
        }
    }
    let mut total = 0.0;
    let rows: Vec<Vec<String>> = areas
        .iter()
        .map(|&(i, a)| {
            let m2 = a / 1e6;
            total += m2;
            let s = &doc.shapes[i];
            let name = names.get(&i).map(|v| v.1.clone()).unwrap_or_else(|| s.kind_name().to_owned());
            vec![name, doc.class_name(s.class).to_owned(), format!("{m2:.2}"), format!("{:.2}", m2 * TSUBO)]
        })
        .collect();
    Table {
        title: "面積表".into(),
        head: ["室名", "クラス", "面積（㎡）", "坪"].map(String::from).to_vec(),
        foot: (!rows.is_empty()).then(|| vec!["合計".into(), String::new(), format!("{total:.2}"), format!("{:.2}", total * TSUBO)]),
        rows,
        numeric: vec![false, false, true, true],
    }
}

/// CSV（Excel で開けるよう先頭に BOM を付ける）
pub fn to_csv(t: &Table) -> String {
    let cell = |s: &str| if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_owned() };
    let mut out = String::from("\u{feff}");
    for row in std::iter::once(&t.head).chain(t.rows.iter()).chain(t.foot.iter()) {
        out.push_str(&row.iter().map(|c| cell(c)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    }
    out
}

/// 表を線と文字にする。top_left は表の左上、h は文字の高さ（図面の mm）
pub fn table_shapes(t: &Table, top_left: P, h: f64, layer: u32, class: u32) -> Vec<Shape> {
    let pad = h * 0.6;
    let row_h = h * 2.0;
    let all_rows: Vec<&Vec<String>> = std::iter::once(&t.head).chain(t.rows.iter()).chain(t.foot.iter()).collect();
    let ncol = t.head.len();
    let widths: Vec<f64> = (0..ncol).map(|c| all_rows.iter().map(|r| text_width(r.get(c).map_or("", |s| s), h)).fold(h * 2.0, f64::max) + pad * 2.0).collect();
    let total_w: f64 = widths.iter().sum();
    let title_h = h * 1.4;
    let mk = |g: Geom, weight: f64| Shape { geom: g, weight, layer, class, style: Style::default() };
    let mut out = vec![mk(Geom::Text { p: P::new(top_left.x, top_left.y + title_h * 1.6), text: t.title.clone(), h: title_h, angle: 0.0 }, 0.25)];
    let n = all_rows.len();
    let bottom = top_left.y - row_h * n as f64;
    // 横線（外と見出しの下、合計の上は太め）
    for k in 0..=n {
        let y = top_left.y - row_h * k as f64;
        let thick = k == 0 || k == n || k == 1 || (t.foot.is_some() && k == n - 1);
        out.push(mk(Geom::Line { a: P::new(top_left.x, y), b: P::new(top_left.x + total_w, y) }, if thick { 0.35 } else { 0.13 }));
    }
    // 縦線
    let mut x = top_left.x;
    for c in 0..=ncol {
        out.push(mk(Geom::Line { a: P::new(x, top_left.y), b: P::new(x, bottom) }, if c == 0 || c == ncol { 0.35 } else { 0.13 }));
        if c < ncol {
            x += widths[c];
        }
    }
    // 文字（数字の列は右寄せ）
    for (k, row) in all_rows.iter().enumerate() {
        let y = top_left.y - row_h * k as f64 - (row_h - h) / 2.0;
        let mut x = top_left.x;
        for (c, cell) in row.iter().enumerate().take(ncol) {
            if !cell.is_empty() {
                let right = k > 0 && t.numeric.get(c).copied().unwrap_or(false);
                let tx = if right { x + widths[c] - pad - text_width(cell, h) } else { x + pad };
                out.push(mk(Geom::Text { p: P::new(tx, y), text: cell.clone(), h, angle: 0.0 }, 0.25));
            }
            x += widths[c];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opening(kind: OpeningKind, w: f64, mark: &str) -> Shape {
        Shape { geom: Geom::Opening { p: P::new(0.0, 0.0), angle: 0.0, w, t: 100.0, kind, hinge: false, swing: false, h: kind.default_height(), mark: mark.into() }, weight: 0.13, layer: 0, class: 0, style: Style::default() }
    }

    #[test]
    fn openings_are_grouped_and_numbered() {
        let d = Doc {
            shapes: vec![
                opening(OpeningKind::Door, 800.0, ""),
                opening(OpeningKind::Door, 800.0, ""),
                opening(OpeningKind::Door, 700.0, "D1"),
                opening(OpeningKind::Window, 1690.0, ""),
            ],
            ..Default::default()
        };
        let t = opening_table(&d);
        let marks: Vec<&str> = t.rows.iter().map(|r| r[0].as_str()).collect();
        assert_eq!(marks, vec!["D1", "D2", "W1"]);
        assert_eq!(t.rows[1][4], "2"); // 800 のドアが2つ（D1 は使っているので D2）
        assert_eq!(t.foot.as_ref().unwrap()[4], "4");
        let csv = to_csv(&t);
        assert!(csv.starts_with('\u{feff}') && csv.contains("D2,片開きドア,800,2000,2"));
    }

    #[test]
    fn areas_use_room_names() {
        let rect = |ax, ay, bx, by| Shape { geom: Geom::Rect { a: P::new(ax, ay), b: P::new(bx, by) }, weight: 0.25, layer: 0, class: 0, style: Style::default() };
        let text = |x, y, s: &str| Shape { geom: Geom::Text { p: P::new(x, y), text: s.into(), h: 300.0, angle: 0.0 }, ..rect(0.0, 0.0, 0.0, 0.0) };
        let d = Doc { shapes: vec![rect(0.0, 0.0, 10000.0, 10000.0), rect(0.0, 0.0, 3640.0, 2730.0), text(500.0, 1500.0, "洋室")], ..Default::default() };
        let t = area_table(&d, None);
        assert_eq!(t.rows[1][0], "洋室");
        assert_eq!(t.rows[1][2], "9.94");
        assert_eq!(t.rows[0][0], "四角形");
        let shapes = table_shapes(&t, P::new(0.0, 0.0), 250.0, 0, 0);
        assert!(shapes.iter().any(|s| matches!(&s.geom, Geom::Text { text, .. } if text == "洋室")));
    }
}
