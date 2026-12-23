//! 図形データと計算（画面とは切り離した土台）。
//! 座標の単位は mm、Y は上向きがプラス。

use crate::sheet::Sheet;
use crate::symbol::scale_symbol;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct P {
    pub x: f64,
    pub y: f64,
}

impl P {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn dist(self, o: P) -> f64 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt()
    }
    pub fn mid(self, o: P) -> P {
        P::new((self.x + o.x) / 2.0, (self.y + o.y) / 2.0)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Geom {
    Line { a: P, b: P },
    Rect { a: P, b: P }, // 対角の2点（回っていない四角形）
    /// 点を結んだ形。回転した四角形もこれになる
    Poly { pts: Vec<P>, closed: bool },
    Circle { c: P, r: f64 },
    /// start から反時計回りに sweep（ラジアン）
    Arc { c: P, r: f64, start: f64, sweep: f64 },
    /// 文字。p は左上、h は1行の高さ（図面上の mm）、angle は反時計回り（ラジアン）
    Text { p: P, text: String, h: f64, angle: f64 },
    /// 寸法。a, b を dir の向き（ラジアン）で測り、寸法線は p を通る。h は数字の高さ（図面上の mm）
    Dim { a: P, b: P, p: P, dir: f64, h: f64 },
    /// 引出線。a が矢印の先、b が折れ点。文字は b の横に付く
    Leader { a: P, b: P, text: String, h: f64 },
    /// シンボルを置いたもの。中身は Doc::symbols の id 番。
    /// 部品の形を横 sx・縦 sy 倍してから angle 回し、p に置く（p が挿入点）
    Symbol {
        id: u32,
        p: P,
        angle: f64,
        sx: f64,
        sy: f64,
        /// 中身の写し（シンボルの座標のまま）。保存はせず、読み込み時などに Doc::refresh_symbols で入れる
        #[serde(skip)]
        local: std::sync::Arc<Vec<Shape>>,
    },
    /// 壁。中心線 a→b、厚さ t（mm）
    Wall {
        a: P,
        b: P,
        t: f64,
        #[serde(skip)]
        cache: crate::arch::WallCache,
    },
    /// ドア・窓。p は壁の中心線の上の真ん中、angle は壁の向き、w は幅、t は壁の厚さ（置いた壁に合わせる）。
    /// hinge で吊元（開く軸）を左右反転、swing で開く側を反転
    Opening {
        p: P,
        angle: f64,
        w: f64,
        t: f64,
        kind: crate::arch::OpeningKind,
        #[serde(default)]
        hinge: bool,
        #[serde(default)]
        swing: bool,
        /// 高さ（mm、建具表に出す）
        #[serde(default = "crate::arch::default_open_h")]
        h: f64,
        /// 建具記号（空なら建具表で D1, W1… と自動で付ける）
        #[serde(default)]
        mark: String,
    },
}

impl Geom {
    /// いくつかの図形からできている図形（シンボル、壁、ドア・窓）。中身は Shape::world_parts
    pub fn is_compound(&self) -> bool {
        matches!(self, Geom::Symbol { .. } | Geom::Wall { .. } | Geom::Opening { .. })
    }
}

/// 文字の外形（左上、右上、右下、左下）
pub fn text_corners(p: P, text: &str, h: f64, angle: f64) -> [P; 4] {
    let lines: Vec<&str> = text.split('\n').collect();
    let w = lines.iter().map(|l| text_width(l, h)).fold(0.0, f64::max).max(h * 0.5);
    let hh = text_height(text, h);
    let c = [P::new(0.0, 0.0), P::new(w, 0.0), P::new(w, -hh), P::new(0.0, -hh)];
    c.map(|q| rot(P::new(p.x + q.x, p.y + q.y), p, angle))
}

pub fn text_height(text: &str, h: f64) -> f64 {
    h * (1.0 + LINE_GAP * (text.split('\n').count() as f64 - 1.0))
}

/// 引出線の肩（折れ点から横に出る短い線）の終わりと、文字の左上
pub fn leader_parts(a: P, b: P, text: &str, h: f64) -> (P, P) {
    let side = if b.x >= a.x { 1.0 } else { -1.0 };
    let e = P::new(b.x + side * h, b.y);
    let w = text_corners(P::new(0.0, 0.0), text, h, 0.0)[1].x;
    let x = if side > 0.0 { e.x + h * 0.3 } else { e.x - h * 0.3 - w };
    (e, P::new(x, b.y + text_height(text, h) / 2.0))
}

/// 文字の幅の目安（全角は高さと同じ、半角はその0.6倍）
pub fn text_width(t: &str, h: f64) -> f64 {
    t.chars().map(|c| if c.is_ascii() { 0.6 } else { 1.0 }).sum::<f64>() * h
}

pub const LINE_GAP: f64 = 1.25;

/// 寸法の数字（3桁ごとにカンマ）
pub fn dim_label(v: f64) -> String {
    let n = v.round() as i64;
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        out.insert(0, '-');
    }
    out
}

/// 寸法を描くための形
pub struct DimParts {
    pub d1: P,
    pub d2: P,
    pub value: f64,
    /// 数字の中央下の点と、文字の向き（読める向きにそろえた角度）
    pub text_at: P,
    pub text_angle: f64,
    /// 補助線（測る点 → 寸法線の少し先）
    pub ext: [(P, P); 2],
}

pub fn dim_parts(a: P, b: P, p: P, dir: f64, h: f64) -> DimParts {
    let u = P::new(dir.cos(), dir.sin());
    let dot = |v: P, w: P| v.x * w.x + v.y * w.y;
    let proj = |q: P| {
        let t = dot(P::new(q.x - p.x, q.y - p.y), u);
        P::new(p.x + u.x * t, p.y + u.y * t)
    };
    let (d1, d2) = (proj(a), proj(b));
    let value = dot(P::new(b.x - a.x, b.y - a.y), u).abs();
    let ext_of = |from: P, to: P| {
        let l = from.dist(to);
        if l < 1e-9 {
            return (from, to);
        }
        let k = (l + h * 0.6) / l;
        let s = h * 0.4 / l;
        (P::new(from.x + (to.x - from.x) * s.min(1.0), from.y + (to.y - from.y) * s.min(1.0)), P::new(from.x + (to.x - from.x) * k, from.y + (to.y - from.y) * k))
    };
    let mut ta = dir.rem_euclid(std::f64::consts::TAU);
    if ta > std::f64::consts::FRAC_PI_2 + 1e-9 && ta <= 3.0 * std::f64::consts::FRAC_PI_2 + 1e-9 {
        ta -= std::f64::consts::PI;
    }
    let m = d1.mid(d2);
    let up = P::new(-ta.sin(), ta.cos());
    let text_at = P::new(m.x + up.x * h * 0.3, m.y + up.y * h * 0.3);
    DimParts { d1, d2, value, text_at, text_angle: ta, ext: [ext_of(a, d1), ext_of(b, d2)] }
}

impl Shape {
    /// 文字の外形（左上、右上、右下、左下）
    pub fn text_box(&self) -> Option<[P; 4]> {
        match &self.geom {
            Geom::Text { p, text, h, angle } => Some(text_corners(*p, text, *h, *angle)),
            Geom::Leader { a, b, text, h } => Some(text_corners(leader_parts(*a, *b, text, *h).1, text, *h, 0.0)),
            Geom::Dim { a, b, p, dir, h } => {
                let d = dim_parts(*a, *b, *p, *dir, *h);
                let w = text_width(&dim_label(d.value), *h);
                let c = [P::new(-w / 2.0, *h), P::new(w / 2.0, *h), P::new(w / 2.0, 0.0), P::new(-w / 2.0, 0.0)];
                Some(c.map(|q| rot(P::new(d.text_at.x + q.x, d.text_at.y + q.y), d.text_at, d.text_angle)))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shape {
    pub geom: Geom,
    /// 線の太さ（mm、印刷時の太さ）
    pub weight: f64,
    /// 置いてあるデザインレイヤの番号（Layer::id）
    #[serde(default)]
    pub layer: u32,
    /// クラスの番号（Class::id）。0 は「一般」
    #[serde(default)]
    pub class: u32,
    /// 線の色・線種・塗り
    #[serde(default)]
    pub style: Style,
}

/// 線種。長さは紙の上の mm（縮尺を変えても紙の上では同じ）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
    Chain,
    Chain2,
}

impl Dash {
    pub const ALL: [Dash; 5] = [Dash::Solid, Dash::Dashed, Dash::Dotted, Dash::Chain, Dash::Chain2];
    pub fn label(self) -> &'static str {
        match self {
            Dash::Solid => "実線",
            Dash::Dashed => "破線",
            Dash::Dotted => "点線",
            Dash::Chain => "一点鎖線",
            Dash::Chain2 => "二点鎖線",
        }
    }
    /// 描く長さ、空ける長さ、… の繰り返し（紙の上の mm）。実線は空
    pub fn pattern(self) -> &'static [f64] {
        match self {
            Dash::Solid => &[],
            Dash::Dashed => &[3.0, 1.0],
            Dash::Dotted => &[0.4, 0.8],
            Dash::Chain => &[8.0, 1.0, 0.6, 1.0],
            Dash::Chain2 => &[8.0, 1.0, 0.6, 1.0, 0.6, 1.0],
        }
    }
}

/// 塗り
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FillKind {
    #[default]
    None,
    Solid,
    /// 斜線のハッチング（45°）
    Hatch,
    /// 交差したハッチング
    Cross,
}

impl FillKind {
    pub const ALL: [FillKind; 4] = [FillKind::None, FillKind::Solid, FillKind::Hatch, FillKind::Cross];
    pub fn label(self) -> &'static str {
        match self {
            FillKind::None => "なし",
            FillKind::Solid => "塗りつぶし",
            FillKind::Hatch => "斜線",
            FillKind::Cross => "クロス",
        }
    }
}

/// ハッチングの線の間隔（紙の上の mm）
pub const HATCH_GAP: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub color: [u8; 3],
    pub dash: Dash,
    pub fill: FillKind,
    pub fill_color: [u8; 3],
}

impl Default for Style {
    fn default() -> Self {
        Style { color: [0, 0, 0], dash: Dash::Solid, fill: FillKind::None, fill_color: [210, 210, 210] }
    }
}

/// 折れ線を線種のパターンで切る。描く部分だけを返す（パターンは図面上の mm）
pub fn dash_polyline(pts: &[P], pattern: &[f64]) -> Vec<Vec<P>> {
    let total: f64 = pattern.iter().sum();
    if pattern.is_empty() || total <= 0.0 {
        return vec![pts.to_vec()];
    }
    let mut out: Vec<Vec<P>> = Vec::new();
    let mut idx = 0; // パターンの何番目か
    let mut left = pattern[0]; // その区切りの残り
    let mut cur: Vec<P> = Vec::new();
    if let Some(&p0) = pts.first() {
        cur.push(p0);
    }
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = a.dist(b);
        let mut t = 0.0;
        while len - t > 1e-12 {
            let step = left.min(len - t);
            t += step;
            left -= step;
            let q = P::new(a.x + (b.x - a.x) * t / len, a.y + (b.y - a.y) * t / len);
            if idx % 2 == 0 {
                cur.push(q);
            }
            if left <= 1e-12 {
                if idx % 2 == 0 && cur.len() > 1 {
                    out.push(std::mem::take(&mut cur));
                }
                cur.clear();
                idx = (idx + 1) % pattern.len();
                left = pattern[idx];
                if idx % 2 == 0 {
                    cur.push(q);
                }
            }
        }
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

/// 点が多角形の中にあるか
pub fn point_in_poly(p: P, poly: &[P]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

/// 多角形の中に、角度 ang（ラジアン）、間隔 gap の平行線を引く
pub fn hatch_lines(poly: &[P], ang: f64, gap: f64, max_lines: usize) -> Vec<(P, P)> {
    if poly.len() < 3 || gap <= 0.0 {
        return vec![];
    }
    let o = P::new(0.0, 0.0);
    let r: Vec<P> = poly.iter().map(|&q| rot(q, o, -ang)).collect();
    let (lo, hi) = r.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| (lo.min(q.y), hi.max(q.y)));
    let first = (lo / gap).ceil() as i64;
    let last = (hi / gap).floor() as i64;
    if last < first || (last - first) as usize > max_lines {
        return vec![];
    }
    let mut out = Vec::new();
    for k in first..=last {
        let y = k as f64 * gap;
        let mut xs: Vec<f64> = Vec::new();
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            if (a.y <= y) != (b.y <= y) {
                xs.push(a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y));
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        for pair in xs.chunks_exact(2) {
            out.push((rot(P::new(pair[0], y), o, ang), rot(P::new(pair[1], y), o, ang)));
        }
    }
    out
}

/// 多角形を三角形に分ける（耳を切り取る方法）。画面で塗るときに使う
pub fn triangulate(poly: &[P]) -> Vec<[usize; 3]> {
    let n = poly.len();
    if n < 3 {
        return vec![];
    }
    let area: f64 = (0..n).map(|i| {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        a.x * b.y - b.x * a.y
    }).sum();
    let mut idx: Vec<usize> = if area >= 0.0 { (0..n).collect() } else { (0..n).rev().collect() };
    let cross = |a: P, b: P, c: P| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let mut out = Vec::new();
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let m = idx.len();
        let mut cut = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (poly[ia], poly[ib], poly[ic]);
            if cross(a, b, c) <= 1e-12 {
                continue;
            }
            let ear = idx.iter().all(|&j| {
                if j == ia || j == ib || j == ic {
                    return true;
                }
                let p = poly[j];
                !(cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0)
            });
            if ear {
                out.push([ia, ib, ic]);
                idx.remove(i);
                cut = true;
                break;
            }
        }
        if !cut {
            break;
        }
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

pub fn rot(p: P, c: P, ang: f64) -> P {
    let (s, co) = ang.sin_cos();
    let (dx, dy) = (p.x - c.x, p.y - c.y);
    P::new(c.x + dx * co - dy * s, c.y + dx * s + dy * co)
}

pub fn polar(c: P, r: f64, ang: f64) -> P {
    P::new(c.x + r * ang.cos(), c.y + r * ang.sin())
}

/// 角度 a が start から反時計回り sweep の範囲に入っているか
pub fn angle_in(a: f64, start: f64, sweep: f64) -> bool {
    let t = std::f64::consts::TAU;
    let d = (a - start).rem_euclid(t);
    d <= sweep + 1e-12
}

const CIRCLE_SEGS: usize = 96;

impl Shape {
    pub fn kind_name(&self) -> &'static str {
        match self.geom {
            Geom::Line { .. } => "直線",
            Geom::Rect { .. } => "四角形",
            Geom::Poly { closed: true, .. } => "多角形",
            Geom::Poly { closed: false, .. } => "折れ線",
            Geom::Circle { .. } => "円",
            Geom::Arc { .. } => "円弧",
            Geom::Text { .. } => "文字",
            Geom::Dim { .. } => "寸法",
            Geom::Leader { .. } => "引出線",
            Geom::Symbol { .. } => "シンボル",
            Geom::Wall { .. } => "壁",
            Geom::Opening { kind, .. } => kind.label(),
        }
    }

    pub fn bbox(&self) -> BBox {
        match &self.geom {
            Geom::Line { a, b } | Geom::Rect { a, b } => BBox::from_points(*a, *b),
            Geom::Poly { pts, .. } => pts.iter().skip(1).fold(BBox::from_points(pts[0], pts[0]), |bb, &p| bb.union(BBox::from_points(p, p))),
            Geom::Circle { c, r } => BBox::from_points(P::new(c.x - r, c.y - r), P::new(c.x + r, c.y + r)),
            Geom::Arc { c, r, start, sweep } => {
                let a = polar(*c, *r, *start);
                let b = polar(*c, *r, start + sweep);
                let mut bb = BBox::from_points(a, b);
                for k in 0..4 {
                    let q = k as f64 * std::f64::consts::FRAC_PI_2;
                    if angle_in(q, *start, *sweep) {
                        let p = polar(*c, *r, q);
                        bb = bb.union(BBox::from_points(p, p));
                    }
                }
                bb
            }
            Geom::Text { .. } | Geom::Dim { .. } | Geom::Leader { .. } => {
                let pts: Vec<P> = self.segments().into_iter().flat_map(|(a, b)| [a, b]).collect();
                pts.iter().fold(BBox::from_points(pts[0], pts[0]), |bb, &p| bb.union(BBox::from_points(p, p)))
            }
            Geom::Symbol { p, .. } | Geom::Opening { p, .. } => self.world_parts().iter().map(|s| s.bbox()).fold(BBox::from_points(*p, *p), |a, b| a.union(b)),
            Geom::Wall { a, b, t, .. } => {
                let c = crate::arch::plain_corners(*a, *b, *t);
                self.world_parts().iter().map(|s| s.bbox()).fold(BBox::from_points(c[0], c[2]).union(BBox::from_points(c[1], c[3])), |x, y| x.union(y))
            }
        }
    }

    /// 線分に分けた形（当たり判定、範囲選択、描画に使う）
    pub fn segments(&self) -> Vec<(P, P)> {
        match &self.geom {
            Geom::Line { a, b } => vec![(*a, *b)],
            Geom::Rect { a, b } => {
                let c = rect_corners(*a, *b);
                vec![(c[0], c[1]), (c[1], c[2]), (c[2], c[3]), (c[3], c[0])]
            }
            Geom::Poly { pts, closed } => {
                let mut v: Vec<(P, P)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
                if *closed && pts.len() > 2 {
                    v.push((*pts.last().unwrap(), pts[0]));
                }
                v
            }
            Geom::Circle { c, r } => arc_points(*c, *r, 0.0, std::f64::consts::TAU, CIRCLE_SEGS).windows(2).map(|w| (w[0], w[1])).collect(),
            Geom::Arc { c, r, start, sweep } => {
                let n = ((sweep / std::f64::consts::TAU) * CIRCLE_SEGS as f64).ceil().max(4.0) as usize;
                arc_points(*c, *r, *start, *sweep, n).windows(2).map(|w| (w[0], w[1])).collect()
            }
            Geom::Text { .. } => {
                let c = self.text_box().unwrap();
                vec![(c[0], c[1]), (c[1], c[2]), (c[2], c[3]), (c[3], c[0])]
            }
            Geom::Dim { a, b, p, dir, h } => {
                let d = dim_parts(*a, *b, *p, *dir, *h);
                let c = self.text_box().unwrap();
                vec![(d.d1, d.d2), d.ext[0], d.ext[1], (c[0], c[1]), (c[1], c[2]), (c[2], c[3]), (c[3], c[0])]
            }
            Geom::Leader { a, b, text, h } => {
                let (e, _) = leader_parts(*a, *b, text, *h);
                let c = self.text_box().unwrap();
                vec![(*a, *b), (*b, e), (c[0], c[1]), (c[1], c[2]), (c[2], c[3]), (c[3], c[0])]
            }
            Geom::Symbol { p, .. } | Geom::Opening { p, .. } | Geom::Wall { a: p, .. } => {
                let v: Vec<(P, P)> = self.world_parts().iter().flat_map(|s| s.segments()).collect();
                if v.is_empty() {
                    vec![(*p, *p)]
                } else {
                    v
                }
            }
        }
    }

    /// 塗れる図形の外形（閉じた形だけ）
    pub fn outline(&self) -> Option<Vec<P>> {
        match &self.geom {
            Geom::Rect { a, b } => Some(rect_corners(*a, *b).to_vec()),
            Geom::Poly { pts, closed: true } if pts.len() > 2 => Some(pts.clone()),
            Geom::Circle { c, r } => {
                let mut v = arc_points(*c, *r, 0.0, std::f64::consts::TAU, CIRCLE_SEGS);
                v.pop();
                Some(v)
            }
            _ => None,
        }
    }

    /// 図形までの距離（クリックで選ぶとき）。塗ってある図形は中をクリックしても当たる
    pub fn dist(&self, p: P) -> f64 {
        if self.style.fill != FillKind::None {
            if let Some(o) = self.outline() {
                if point_in_poly(p, &o) {
                    return 0.0;
                }
            }
        }
        match &self.geom {
            Geom::Circle { c, r } => (p.dist(*c) - r).abs(),
            Geom::Arc { c, r, start, sweep } => {
                let ang = (p.y - c.y).atan2(p.x - c.x);
                if angle_in(ang, *start, *sweep) {
                    (p.dist(*c) - r).abs()
                } else {
                    p.dist(polar(*c, *r, *start)).min(p.dist(polar(*c, *r, start + sweep)))
                }
            }
            Geom::Text { .. } | Geom::Dim { .. } | Geom::Leader { .. } => {
                // 文字の枠の中なら当たり
                let c = self.text_box().unwrap();
                let inside = (0..4).all(|k| {
                    let (a, b) = (c[k], c[(k + 1) % 4]);
                    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x) <= 1e-9
                });
                if inside {
                    0.0
                } else {
                    self.segments().iter().map(|&(a, b)| dist_to_segment(p, a, b)).fold(f64::INFINITY, f64::min)
                }
            }
            Geom::Symbol { p: at, .. } => self.world_parts().iter().map(|s| s.dist(p)).fold(p.dist(*at), f64::min),
            Geom::Wall { a, b, t, cache } => {
                let c = cache.corners.unwrap_or_else(|| crate::arch::plain_corners(*a, *b, *t));
                if point_in_poly(p, &c) {
                    0.0
                } else {
                    self.world_parts().iter().map(|s| s.dist(p)).fold(f64::INFINITY, f64::min)
                }
            }
            Geom::Opening { p: at, angle, w, t, .. } => {
                if point_in_poly(p, &crate::arch::opening_box(*at, *angle, *w, t.max(1.0))) {
                    0.0
                } else {
                    self.world_parts().iter().map(|s| s.dist(p)).fold(p.dist(*at), f64::min)
                }
            }
            _ => self.segments().iter().map(|&(a, b)| dist_to_segment(p, a, b)).fold(f64::INFINITY, f64::min),
        }
    }

    /// 吸い付く点
    pub fn snap_points(&self) -> Vec<(P, SnapKind)> {
        let mut v = Vec::new();
        match &self.geom {
            Geom::Line { a, b } => {
                v.push((*a, SnapKind::End));
                v.push((*b, SnapKind::End));
                v.push((a.mid(*b), SnapKind::Mid));
            }
            Geom::Rect { .. } | Geom::Poly { .. } => {
                for (a, b) in self.segments() {
                    v.push((a, SnapKind::End));
                    v.push((a.mid(b), SnapKind::Mid));
                }
                if let Geom::Poly { pts, closed: false } = &self.geom {
                    v.push((*pts.last().unwrap(), SnapKind::End));
                }
            }
            Geom::Circle { c, r } => {
                v.push((*c, SnapKind::Center));
                for k in 0..4 {
                    v.push((polar(*c, *r, k as f64 * std::f64::consts::FRAC_PI_2), SnapKind::Quad));
                }
            }
            Geom::Arc { c, r, start, sweep } => {
                v.push((*c, SnapKind::Center));
                v.push((polar(*c, *r, *start), SnapKind::End));
                v.push((polar(*c, *r, start + sweep), SnapKind::End));
                v.push((polar(*c, *r, start + sweep / 2.0), SnapKind::Mid));
            }
            Geom::Text { p, .. } => v.push((*p, SnapKind::End)),
            Geom::Leader { a, b, .. } => {
                v.push((*a, SnapKind::End));
                v.push((*b, SnapKind::End));
            }
            Geom::Dim { a, b, p, dir, h } => {
                let d = dim_parts(*a, *b, *p, *dir, *h);
                v.push((d.d1, SnapKind::End));
                v.push((d.d2, SnapKind::End));
                v.push((d.d1.mid(d.d2), SnapKind::Mid));
            }
            Geom::Symbol { p, .. } => {
                v.push((*p, SnapKind::Center));
                for s in self.world_parts() {
                    v.extend(s.snap_points());
                }
            }
            Geom::Wall { a, b, t, cache } => {
                // 中心線の端と真ん中、面の角
                v.push((*a, SnapKind::End));
                v.push((*b, SnapKind::End));
                v.push((a.mid(*b), SnapKind::Mid));
                for c in cache.corners.unwrap_or_else(|| crate::arch::plain_corners(*a, *b, *t)) {
                    v.push((c, SnapKind::End));
                }
            }
            Geom::Opening { p, angle, w, .. } => {
                let u = P::new(angle.cos() * w / 2.0, angle.sin() * w / 2.0);
                v.push((*p, SnapKind::Center));
                v.push((P::new(p.x - u.x, p.y - u.y), SnapKind::End));
                v.push((P::new(p.x + u.x, p.y + u.y), SnapKind::End));
            }
        }
        v
    }

    fn map_points(&mut self, f: impl Fn(P) -> P) {
        match &mut self.geom {
            Geom::Line { a, b } | Geom::Rect { a, b } => {
                *a = f(*a);
                *b = f(*b);
            }
            Geom::Poly { pts, .. } => pts.iter_mut().for_each(|p| *p = f(*p)),
            Geom::Circle { c, .. } | Geom::Arc { c, .. } => *c = f(*c),
            Geom::Text { p, .. } => *p = f(*p),
            Geom::Leader { a, b, .. } => {
                *a = f(*a);
                *b = f(*b);
            }
            Geom::Dim { a, b, p, .. } => {
                *a = f(*a);
                *b = f(*b);
                *p = f(*p);
            }
            Geom::Symbol { p, .. } | Geom::Opening { p, .. } => *p = f(*p),
            Geom::Wall { a, b, cache, .. } => {
                // 角のつながりの計算結果も一緒に動かす（シンボルの中の壁など、計算し直されないところ用）
                let old = a.dist(*b);
                *a = f(*a);
                *b = f(*b);
                if let Some(c) = cache.corners.as_mut() {
                    *c = c.map(&f);
                }
                let k = if old > 1e-9 { a.dist(*b) / old } else { 1.0 };
                if (k - 1.0).abs() > 1e-12 {
                    for g in cache.gaps.iter_mut().chain(cache.side_gaps.iter_mut().flatten()) {
                        *g = (g.0 * k, g.1 * k);
                    }
                }
            }
        }
    }

    pub fn translate(&mut self, dx: f64, dy: f64) {
        self.map_points(|p| P::new(p.x + dx, p.y + dy));
    }

    /// anchor を固定して横 sx 倍、縦 sy 倍（マイナスで反転）
    pub fn scale_about(&mut self, anchor: P, sx: f64, sy: f64) {
        if let Geom::Symbol { angle, sx: ix, sy: iy, .. } = &mut self.geom {
            scale_symbol(angle, ix, iy, sx, sy);
        }
        if let Geom::Wall { cache, .. } = &mut self.geom {
            // 反転すると a→b の左右が入れ替わる
            if sx * sy < 0.0 {
                if let Some(c) = cache.corners.as_mut() {
                    *c = [c[3], c[2], c[1], c[0]];
                }
                cache.side_gaps.swap(0, 1);
            }
        }
        if let Geom::Opening { angle, swing, .. } = &mut self.geom {
            // 反転すると向きが逆回りになり、開く側も入れ替わる
            if sx < 0.0 {
                *angle = std::f64::consts::PI - *angle;
                *swing = !*swing;
            }
            if sy < 0.0 {
                *angle = -*angle;
                *swing = !*swing;
            }
        }
        self.map_points(|p| P::new(anchor.x + (p.x - anchor.x) * sx, anchor.y + (p.y - anchor.y) * sy));
        match &mut self.geom {
            Geom::Circle { r, .. } => {
                // 円は円のまま。大きく変わった方の倍率に合わせる
                *r *= if (sx.abs() - 1.0).abs() >= (sy.abs() - 1.0).abs() { sx.abs() } else { sy.abs() };
            }
            Geom::Arc { r, start, sweep, .. } => {
                *r *= if (sx.abs() - 1.0).abs() >= (sy.abs() - 1.0).abs() { sx.abs() } else { sy.abs() };
                if sx < 0.0 {
                    *start = std::f64::consts::PI - (*start + *sweep);
                }
                if sy < 0.0 {
                    *start = -(*start + *sweep);
                }
            }
            Geom::Text { h, .. } => {
                // 反転しても文字は読める向きのまま。大きさは縦の倍率に合わせる
                if (sy.abs() - 1.0).abs() > 1e-9 {
                    *h *= sy.abs();
                }
            }
            Geom::Dim { dir, .. } => {
                if sx < 0.0 {
                    *dir = std::f64::consts::PI - *dir;
                }
                if sy < 0.0 {
                    *dir = -*dir;
                }
            }
            _ => {}
        }
    }

    /// 基準点 `r` を固定して、幅と高さを変える
    pub fn resize(&mut self, new_w: f64, new_h: f64, r: RefPoint) {
        let bb = self.bbox();
        let anchor = bb.ref_point(r);
        let sx = if bb.w() > 1e-9 { new_w / bb.w() } else { 1.0 };
        let sy = if bb.h() > 1e-9 { new_h / bb.h() } else { 1.0 };
        self.scale_about(anchor, sx, sy);
    }

    /// c を中心に ang（ラジアン、反時計回り）回す
    pub fn rotate_about(&mut self, c: P, ang: f64) {
        if let Geom::Rect { a, b } = self.geom {
            // 90度単位なら四角形のまま、そうでなければ多角形にする
            let q = ang / std::f64::consts::FRAC_PI_2;
            if (q - q.round()).abs() < 1e-9 {
                let bb = BBox::from_points(rot(a, c, ang), rot(b, c, ang));
                self.geom = Geom::Rect { a: bb.min, b: bb.max };
                return;
            }
            self.geom = Geom::Poly { pts: rect_corners(a, b).to_vec(), closed: true };
        }
        self.map_points(|p| rot(p, c, ang));
        match &mut self.geom {
            Geom::Arc { start, .. } => *start += ang,
            Geom::Text { angle, .. } => *angle += ang,
            Geom::Dim { dir, .. } => *dir += ang,
            Geom::Symbol { angle, .. } | Geom::Opening { angle, .. } => *angle += ang,
            _ => {}
        }
    }

    /// 形を変えるつまみの位置（選んだ図形1つに出す）
    pub fn handles(&self) -> Vec<P> {
        match &self.geom {
            Geom::Line { a, b } | Geom::Leader { a, b, .. } => vec![*a, *b],
            Geom::Rect { a, b } => rect_corners(*a, *b).to_vec(),
            Geom::Poly { pts, .. } => pts.clone(),
            Geom::Circle { c, r } => vec![*c, polar(*c, *r, 0.0)],
            Geom::Arc { c, r, start, sweep } => vec![*c, polar(*c, *r, *start), polar(*c, *r, start + sweep)],
            Geom::Text { p, .. } | Geom::Symbol { p, .. } | Geom::Opening { p, .. } => vec![*p],
            Geom::Wall { a, b, .. } => vec![*a, *b],
            Geom::Dim { a, b, p, dir, h } => {
                let d = dim_parts(*a, *b, *p, *dir, *h);
                vec![*a, *b, d.d1.mid(d.d2)]
            }
        }
    }

    /// つまみ k を動かすときに、Shift で角度をそろえる基準の点
    pub fn handle_anchor(&self, k: usize) -> Option<P> {
        let hs = self.handles();
        match &self.geom {
            Geom::Line { .. } | Geom::Leader { .. } | Geom::Wall { .. } => Some(hs[1 - k]),
            Geom::Rect { .. } => Some(hs[(k + 2) % 4]),
            Geom::Poly { pts, closed } => {
                let n = pts.len();
                if k > 0 {
                    Some(pts[k - 1])
                } else if *closed || n > 1 {
                    Some(if *closed { pts[n - 1] } else { pts[1] })
                } else {
                    None
                }
            }
            Geom::Circle { c, .. } | Geom::Arc { c, .. } if k > 0 => Some(*c),
            Geom::Dim { a, b, .. } if k < 2 => Some(if k == 0 { *b } else { *a }),
            _ => None,
        }
    }

    /// つまみ k を to へ動かして形を変える
    pub fn move_handle(&mut self, k: usize, to: P) {
        match &mut self.geom {
            Geom::Line { a, b } | Geom::Leader { a, b, .. } | Geom::Wall { a, b, .. } => {
                if k == 0 {
                    *a = to;
                } else {
                    *b = to;
                }
            }
            Geom::Rect { a, b } => {
                // 向かいの角は動かさない
                let opp = rect_corners(*a, *b)[(k + 2) % 4];
                *a = opp;
                *b = to;
            }
            Geom::Poly { pts, .. } => {
                if let Some(p) = pts.get_mut(k) {
                    *p = to;
                }
            }
            Geom::Circle { c, r } => {
                if k == 0 {
                    *c = to;
                } else {
                    *r = c.dist(to).max(1e-6);
                }
            }
            Geom::Arc { c, r, start, sweep } => {
                let ang = (to.y - c.y).atan2(to.x - c.x);
                match k {
                    0 => *c = to,
                    1 => {
                        // 始まりを動かす（終わりはそのまま）。半径もつまみに合わせる
                        let end = *start + *sweep;
                        *start = ang;
                        *sweep = (end - ang).rem_euclid(std::f64::consts::TAU).max(1e-6);
                        *r = c.dist(to).max(1e-6);
                    }
                    _ => {
                        *sweep = (ang - *start).rem_euclid(std::f64::consts::TAU).max(1e-6);
                        *r = c.dist(to).max(1e-6);
                    }
                }
            }
            Geom::Text { p, .. } | Geom::Symbol { p, .. } | Geom::Opening { p, .. } => *p = to,
            Geom::Dim { a, b, p, .. } => match k {
                0 => *a = to,
                1 => *b = to,
                _ => *p = to, // 寸法線はこの点を通る
            },
        }
    }

    /// 情報パレットに出す角度（度）。決まった向きがない図形は None
    pub fn angle_deg(&self) -> Option<f64> {
        match &self.geom {
            Geom::Line { a, b } => Some((b.y - a.y).atan2(b.x - a.x).to_degrees()),
            Geom::Poly { pts, closed: true } if pts.len() == 4 => Some((pts[1].y - pts[0].y).atan2(pts[1].x - pts[0].x).to_degrees()),
            Geom::Rect { .. } => Some(0.0),
            Geom::Text { angle, .. } | Geom::Symbol { angle, .. } | Geom::Opening { angle, .. } => Some(angle.to_degrees()),
            Geom::Wall { a, b, .. } => Some((b.y - a.y).atan2(b.x - a.x).to_degrees()),
            _ => None,
        }
    }
}

pub fn arc_points(c: P, r: f64, start: f64, sweep: f64, n: usize) -> Vec<P> {
    (0..=n).map(|i| polar(c, r, start + sweep * i as f64 / n as f64)).collect()
}

pub fn rect_corners(a: P, b: P) -> [P; 4] {
    [P::new(a.x, a.y), P::new(b.x, a.y), P::new(b.x, b.y), P::new(a.x, b.y)]
}

#[derive(Clone, Copy, Debug)]
pub struct BBox {
    pub min: P,
    pub max: P,
}

impl BBox {
    pub fn from_points(a: P, b: P) -> Self {
        Self {
            min: P::new(a.x.min(b.x), a.y.min(b.y)),
            max: P::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }
    pub fn union(self, o: BBox) -> BBox {
        BBox {
            min: P::new(self.min.x.min(o.min.x), self.min.y.min(o.min.y)),
            max: P::new(self.max.x.max(o.max.x), self.max.y.max(o.max.y)),
        }
    }
    pub fn w(&self) -> f64 {
        self.max.x - self.min.x
    }
    pub fn h(&self) -> f64 {
        self.max.y - self.min.y
    }
    pub fn contains(&self, p: P) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }

    /// 線分がこの四角に触れているか（中にある、または辺と交わる）
    pub fn touches_segment(&self, a: P, b: P) -> bool {
        if self.contains(a) || self.contains(b) {
            return true;
        }
        let c = rect_corners(self.min, self.max);
        (0..4).any(|i| segments_cross(a, b, c[i], c[(i + 1) % 4]))
    }

    pub fn ref_point(&self, r: RefPoint) -> P {
        let fx = [0.0, 0.5, 1.0][r.col as usize];
        let fy = [1.0, 0.5, 0.0][r.row as usize]; // 上の段が row 0
        P::new(self.min.x + self.w() * fx, self.min.y + self.h() * fy)
    }
}

/// 9つの基準点。row 0 が上、col 0 が左。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefPoint {
    pub row: u8,
    pub col: u8,
}

impl Default for RefPoint {
    fn default() -> Self {
        Self { row: 2, col: 0 } // 左下
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapKind {
    End,
    Mid,
    Center,
    Quad,
    Grid,
    /// 2本の線が交わる点
    Inter,
    /// 線の上（一番近い点）
    On,
}

impl SnapKind {
    pub fn label(self) -> &'static str {
        match self {
            SnapKind::End => "端点",
            SnapKind::Mid => "中点",
            SnapKind::Center => "中心",
            SnapKind::Quad => "四分点",
            SnapKind::Grid => "グリッド",
            SnapKind::Inter => "交点",
            SnapKind::On => "線上",
        }
    }
}

/// 始点 a から見た p の向きを step 度ごとに丸める（Shift で垂直・水平に描く）
pub fn constrain_angle(a: P, p: P, step_deg: f64) -> P {
    let (dx, dy) = (p.x - a.x, p.y - a.y);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-9 || step_deg <= 0.0 {
        return p;
    }
    let step = step_deg.to_radians();
    let ang = (dy.atan2(dx) / step).round() * step;
    // 丸めた向きの線上へ、カーソルを真っすぐ下ろした位置
    let (ux, uy) = (ang.cos(), ang.sin());
    let t = dx * ux + dy * uy;
    P::new(a.x + ux * t, a.y + uy * t)
}

/// 四角形を正方形にする（Shift）
pub fn constrain_square(a: P, p: P) -> P {
    let (dx, dy) = (p.x - a.x, p.y - a.y);
    let m = dx.abs().max(dy.abs());
    P::new(a.x + m * dx.signum(), a.y + m * dy.signum())
}

/// 2本の線分が交わるか
pub fn segments_cross(a: P, b: P, c: P, d: P) -> bool {
    let cross = |o: P, p: P, q: P| (p.x - o.x) * (q.y - o.y) - (p.y - o.y) * (q.x - o.x);
    let (d1, d2) = (cross(c, d, a), cross(c, d, b));
    let (d3, d4) = (cross(a, b, c), cross(a, b, d));
    (d1 * d2 <= 0.0) && (d3 * d4 <= 0.0) && !(d1 == 0.0 && d2 == 0.0 && d3 == 0.0 && d4 == 0.0)
}

/// 点と線分の距離
pub fn dist_to_segment(p: P, a: P, b: P) -> f64 {
    p.dist(closest_on_segment(p, a, b))
}

/// 線分 a-b の上で p に一番近い点
pub fn closest_on_segment(p: P, a: P, b: P) -> P {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-12 {
        return a;
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    P::new(a.x + t * dx, a.y + t * dy)
}

/// 2本の線分の交点（交わらなければ None）
pub fn segment_intersection(a: P, b: P, c: P, d: P) -> Option<P> {
    let r = P::new(b.x - a.x, b.y - a.y);
    let q = P::new(d.x - c.x, d.y - c.y);
    let den = r.x * q.y - r.y * q.x;
    if den.abs() < 1e-12 {
        return None;
    }
    let (ex, ey) = (c.x - a.x, c.y - a.y);
    let t = (ex * q.y - ey * q.x) / den;
    let u = (ex * r.y - ey * r.x) / den;
    let eps = 1e-9;
    ((-eps..=1.0 + eps).contains(&t) && (-eps..=1.0 + eps).contains(&u)).then(|| P::new(a.x + r.x * t, a.y + r.y * t))
}

/// 表示のしかた（レイヤ・クラス共通）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Vis {
    #[default]
    Show,
    Gray,
    Hide,
}

impl Vis {
    pub fn next(self) -> Vis {
        match self {
            Vis::Show => Vis::Gray,
            Vis::Gray => Vis::Hide,
            Vis::Hide => Vis::Show,
        }
    }
    /// 2つを重ねたときの見え方（隠す方・薄い方が勝つ）
    pub fn combine(self, o: Vis) -> Vis {
        use Vis::*;
        match (self, o) {
            (Hide, _) | (_, Hide) => Hide,
            (Gray, _) | (_, Gray) => Gray,
            _ => Show,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layer {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub vis: Vis,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Class {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub vis: Vis,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Doc {
    pub shapes: Vec<Shape>,
    /// 下から上への重なり順
    pub layers: Vec<Layer>,
    pub classes: Vec<Class>,
    pub active_layer: u32,
    pub active_class: u32,
    /// 縮尺の分母（100 なら 1:100）
    pub scale: f64,
    /// シートレイヤ（印刷する用紙）
    pub sheets: Vec<Sheet>,
    /// 工事名（図枠に書く）
    pub project: String,
    /// シンボル（登録した部品）
    pub symbols: Vec<crate::symbol::SymbolDef>,
}

impl Default for Doc {
    fn default() -> Self {
        Doc {
            shapes: vec![],
            layers: vec![Layer { id: 0, name: "デザインレイヤ-1".into(), vis: Vis::Show }],
            classes: vec![Class { id: 0, name: "一般".into(), vis: Vis::Show }],
            active_layer: 0,
            active_class: 0,
            scale: 100.0,
            sheets: vec![],
            project: String::new(),
            symbols: vec![],
        }
    }
}

/// 保存ファイル（.pkn）の中身。中身は読みやすい JSON
#[derive(Serialize, Deserialize)]
struct FileV1 {
    format: String,
    version: u32,
    #[serde(flatten)]
    doc: Doc,
}

pub const FILE_EXT: &str = "pkn";

impl Doc {
    pub fn to_file_string(&self) -> String {
        let f = FileV1 { format: "PowerKnot".into(), version: 5, doc: self.clone() };
        serde_json::to_string_pretty(&f).expect("serialize")
    }

    pub fn from_file_str(s: &str) -> Result<Doc, String> {
        let f: FileV1 = serde_json::from_str(s).map_err(|e| format!("ファイルを読めませんでした: {e}"))?;
        if f.format != "PowerKnot" {
            return Err("PowerKnot のファイルではありません".into());
        }
        if f.version > 5 {
            return Err(format!("新しい版（{}）のファイルです。アプリを更新してください", f.version));
        }
        let mut d = f.doc;
        d.normalize();
        Ok(d)
    }

    pub fn sample() -> Self {
        let s = |g, weight, layer, class| Shape { geom: g, weight, layer, class, style: Style::default() };
        let mut d = Doc {
            shapes: vec![
                s(Geom::Rect { a: P::new(-2000.0, -2000.0), b: P::new(9280.0, 6550.0) }, 0.18, 1, 0),
                s(Geom::Rect { a: P::new(0.0, 0.0), b: P::new(7280.0, 4550.0) }, 0.35, 0, 1),
                s(Geom::Line { a: P::new(3640.0, 0.0), b: P::new(3640.0, 2730.0) }, 0.35, 0, 1),
                s(Geom::Rect { a: P::new(600.0, 600.0), b: P::new(1600.0, 2600.0) }, 0.18, 0, 2),
                s(Geom::Dim { a: P::new(0.0, 4550.0), b: P::new(7280.0, 4550.0), p: P::new(0.0, 5550.0), dir: 0.0, h: 250.0 }, 0.13, 0, 3),
                s(Geom::Dim { a: P::new(7280.0, 0.0), b: P::new(7280.0, 4550.0), p: P::new(8280.0, 0.0), dir: std::f64::consts::FRAC_PI_2, h: 250.0 }, 0.13, 0, 3),
                s(Geom::Text { p: P::new(0.0, -600.0), text: "1F 平面図".into(), h: 350.0, angle: 0.0 }, 0.25, 0, 0),
            ],
            layers: vec![
                Layer { id: 1, name: "敷地".into(), vis: Vis::Gray },
                Layer { id: 0, name: "1F 平面".into(), vis: Vis::Show },
            ],
            classes: vec![
                Class { id: 0, name: "一般".into(), vis: Vis::Show },
                Class { id: 1, name: "壁".into(), vis: Vis::Show },
                Class { id: 2, name: "家具".into(), vis: Vis::Show },
                Class { id: 3, name: "寸法".into(), vis: Vis::Show },
            ],
            active_layer: 0,
            active_class: 1,
            scale: 100.0,
            sheets: vec![],
            project: "見本邸".into(),
            symbols: vec![],
        };
        d.shapes[0].style.dash = Dash::Chain2; // 敷地の線
        d.shapes[3].style.fill = FillKind::Solid; // 家具
        d.shapes[3].style.fill_color = [254, 240, 138];
        // シートレイヤ A-01 に、平面図を 1:100 で貼っておく
        let mut sheet = Sheet::default();
        let mut vp = d.make_viewport(&sheet);
        vp.name = "1F 平面図".into();
        sheet.viewports.push(vp);
        d.sheets.push(sheet);
        d
    }

    /// 読み込んだデータの食い違いを直す（古いファイルや手で書き換えたファイル向け）
    pub fn normalize(&mut self) {
        if self.layers.is_empty() {
            self.layers.push(Layer { id: 0, name: "デザインレイヤ-1".into(), vis: Vis::Show });
        }
        if !self.classes.iter().any(|c| c.id == 0) {
            self.classes.insert(0, Class { id: 0, name: "一般".into(), vis: Vis::Show });
        }
        let first = self.layers[0].id;
        let layer_ids: Vec<u32> = self.layers.iter().map(|l| l.id).collect();
        let class_ids: Vec<u32> = self.classes.iter().map(|c| c.id).collect();
        for s in &mut self.shapes {
            if !layer_ids.contains(&s.layer) {
                s.layer = first;
            }
            if !class_ids.contains(&s.class) {
                s.class = 0;
            }
        }
        if !layer_ids.contains(&self.active_layer) {
            self.active_layer = self.layers.last().unwrap().id;
        }
        if !class_ids.contains(&self.active_class) {
            self.active_class = 0;
        }
        if !(self.scale > 0.0) {
            self.scale = 100.0;
        }
        self.refresh_symbols();
        self.refresh_arch();
    }

    /// 縮尺を変える。文字と寸法の数字は紙の上での大きさを保つ
    pub fn set_scale(&mut self, new_scale: f64) {
        if !(new_scale > 0.0) || (new_scale - self.scale).abs() < 1e-12 {
            return;
        }
        let k = new_scale / self.scale;
        for s in self.shapes.iter_mut().chain(self.symbols.iter_mut().flat_map(|d| d.shapes.iter_mut())) {
            match &mut s.geom {
                Geom::Text { h, .. } | Geom::Dim { h, .. } | Geom::Leader { h, .. } => *h *= k,
                _ => {}
            }
        }
        self.scale = new_scale;
        self.refresh_symbols();
    }

    pub fn layer(&self, id: u32) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }
    pub fn class(&self, id: u32) -> Option<&Class> {
        self.classes.iter().find(|c| c.id == id)
    }
    pub fn layer_name(&self, id: u32) -> &str {
        self.layer(id).map_or("?", |l| &l.name)
    }
    pub fn class_name(&self, id: u32) -> &str {
        self.class(id).map_or("?", |c| &c.name)
    }
    pub fn new_layer_id(&self) -> u32 {
        self.layers.iter().map(|l| l.id).max().map_or(0, |m| m + 1)
    }
    pub fn new_class_id(&self) -> u32 {
        self.classes.iter().map(|c| c.id).max().map_or(0, |m| m + 1)
    }

    /// 図形の見え方。作業中のレイヤ以外もレイヤの設定どおりに見せる
    pub fn vis_of(&self, s: &Shape) -> Vis {
        let lv = self.layer(s.layer).map_or(Vis::Show, |l| l.vis);
        let lv = if s.layer == self.active_layer { Vis::Show } else { lv };
        let cv = self.class(s.class).map_or(Vis::Show, |c| c.vis);
        lv.combine(cv)
    }

    /// 選んだり動かしたりできるか（作業中のレイヤにあって、クラスが「表示」）
    pub fn editable(&self, i: usize) -> bool {
        let s = &self.shapes[i];
        s.layer == self.active_layer && self.vis_of(s) == Vis::Show
    }

    /// レイヤの重なり順（下から）に並べた図形の番号
    pub fn draw_order(&self) -> Vec<usize> {
        let mut v = Vec::with_capacity(self.shapes.len());
        for l in &self.layers {
            v.extend(self.shapes.iter().enumerate().filter(|(_, s)| s.layer == l.id).map(|(i, _)| i));
        }
        v
    }

    /// 範囲選択。touching=false なら四角の中に全部入っている図形、true なら触れている図形も
    pub fn in_box(&self, bb: BBox, touching: bool) -> Vec<usize> {
        self.shapes
            .iter()
            .enumerate()
            .filter(|&(i, s)| {
                if !self.editable(i) {
                    return false;
                }
                let segs = s.segments();
                if touching {
                    segs.iter().any(|&(a, b)| bb.touches_segment(a, b))
                } else {
                    segs.iter().all(|&(a, b)| bb.contains(a) && bb.contains(b))
                }
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// 一番近い図形（距離 tol mm 以内）。
    /// 線の近くをクリックしたらその線を選び、塗った図形や壁の「中」をクリックしたときは一番上の図形を選ぶ
    pub fn hit(&self, p: P, tol: f64) -> Option<usize> {
        let mut best: Option<(usize, u8, f64)> = None;
        for (i, s) in self.shapes.iter().enumerate() {
            if !self.editable(i) {
                continue;
            }
            let d = s.dist(p);
            if d > tol {
                continue;
            }
            let edge = s.segments().iter().map(|&(a, b)| dist_to_segment(p, a, b)).fold(f64::INFINITY, f64::min);
            // 線の近く（tier 0）を、図形の中（tier 1）より先にする。同じなら後から描いた（上にある）図形
            let (tier, key) = if edge <= tol { (0u8, edge) } else { (1u8, 0.0) };
            if best.map_or(true, |(_, bt, bk)| tier < bt || (tier == bt && key <= bk)) {
                best = Some((i, tier, key));
            }
        }
        best.map(|(i, _, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_keeps_reference_point() {
        let mut s = Shape { geom: Geom::Rect { a: P::new(0.0, 0.0), b: P::new(100.0, 50.0) }, weight: 0.25, layer: 0, class: 0, style: Style::default() };
        let r = RefPoint { row: 0, col: 2 }; // 右上
        let before = s.bbox().ref_point(r);
        s.resize(200.0, 80.0, r);
        let bb = s.bbox();
        assert!((bb.w() - 200.0).abs() < 1e-9 && (bb.h() - 80.0).abs() < 1e-9);
        assert!(bb.ref_point(r).dist(before) < 1e-9);
    }

    #[test]
    fn rect_has_8_snap_points() {
        let s = Shape { geom: Geom::Rect { a: P::new(0.0, 0.0), b: P::new(10.0, 10.0) }, weight: 0.25, layer: 0, class: 0, style: Style::default() };
        assert_eq!(s.snap_points().len(), 8);
    }

    #[test]
    fn shift_makes_vertical() {
        let a = P::new(0.0, 0.0);
        let q = constrain_angle(a, P::new(3.0, 100.0), 45.0);
        assert!(q.x.abs() < 1e-9 && (q.y - 100.0).abs() < 1e-6);
        let q = constrain_angle(a, P::new(100.0, -4.0), 45.0);
        assert!(q.y.abs() < 1e-9);
        let q = constrain_square(a, P::new(30.0, -10.0));
        assert_eq!((q.x, q.y), (30.0, -30.0));
    }

    #[test]
    fn line_on_filled_rect_can_be_picked() {
        let mut rect = Shape { geom: Geom::Rect { a: P::new(0.0, 0.0), b: P::new(100.0, 100.0) }, weight: 0.25, layer: 0, class: 0, style: Style::default() };
        rect.style.fill = FillKind::Solid;
        let line = Shape { geom: Geom::Line { a: P::new(10.0, 50.0), b: P::new(90.0, 50.0) }, ..rect.clone() };
        // 線を先に描いて、あとから塗った四角形をかぶせても線を選べる
        let d = Doc { shapes: vec![Shape { style: Style::default(), ..line }, rect], ..Default::default() };
        assert_eq!(d.hit(P::new(50.0, 51.0), 3.0), Some(0));
        assert_eq!(d.hit(P::new(50.0, 70.0), 3.0), Some(1));
        assert_eq!(d.hit(P::new(0.0, 50.5), 3.0), Some(1));
        assert!(segment_intersection(P::new(0.0, 0.0), P::new(10.0, 10.0), P::new(0.0, 10.0), P::new(10.0, 0.0)).unwrap().dist(P::new(5.0, 5.0)) < 1e-9);
    }

    #[test]
    fn file_round_trip() {
        let d = Doc::sample();
        let s = d.to_file_string();
        assert!(s.contains("\"format\": \"PowerKnot\""));
        let back = Doc::from_file_str(&s).unwrap();
        assert_eq!(back.shapes.len(), d.shapes.len());
        assert!(Doc::from_file_str("{\"format\":\"x\",\"version\":1,\"shapes\":[]}").is_err());
    }

    #[test]
    fn box_select() {
        let line = |ax, ay, bx, by| Shape { geom: Geom::Line { a: P::new(ax, ay), b: P::new(bx, by) }, weight: 0.25, layer: 0, class: 0, style: Style::default() };
        let d = Doc { shapes: vec![line(1.0, 1.0, 2.0, 2.0), line(1.0, 1.0, 20.0, 1.0), line(-5.0, 5.0, 15.0, 5.0), line(30.0, 30.0, 40.0, 40.0)], ..Default::default() };
        let bb = BBox::from_points(P::new(0.0, 0.0), P::new(10.0, 10.0));
        assert_eq!(d.in_box(bb, false), vec![0]);
        assert_eq!(d.in_box(bb, true), vec![0, 1, 2]);
    }

    #[test]
    fn old_file_still_opens() {
        // 版1（レイヤなし）のファイル
        let v1 = r#"{"format":"PowerKnot","version":1,"shapes":[{"geom":{"type":"Line","a":{"x":0,"y":0},"b":{"x":1,"y":1}},"weight":0.25}]}"#;
        let d = Doc::from_file_str(v1).unwrap();
        assert_eq!(d.layers.len(), 1);
        assert_eq!(d.shapes[0].layer, d.layers[0].id);
        assert_eq!(d.shapes[0].class, 0);
    }

    #[test]
    fn layers_and_classes_limit_editing() {
        let mut d = Doc::sample();
        // 敷地レイヤ(1)の図形は、作業中の 1F(0) からは触れない
        assert!(!d.editable(0));
        assert!(d.editable(1));
        // 家具クラスを非表示にすると、家具は見えず選べない
        d.classes[2].vis = Vis::Hide;
        assert_eq!(d.vis_of(&d.shapes[3]), Vis::Hide);
        assert!(!d.editable(3));
        // 敷地を作業中にすれば、グレー設定でも作業中は普通に見える
        d.active_layer = 1;
        assert_eq!(d.vis_of(&d.shapes[0]), Vis::Show);
        assert!(d.editable(0));
    }

    #[test]
    fn circle_and_arc() {
        use std::f64::consts::*;
        let c = Shape { geom: Geom::Circle { c: P::new(0.0, 0.0), r: 10.0 }, weight: 0.25, layer: 0, class: 0, style: Style::default() };
        assert!((c.dist(P::new(12.0, 0.0)) - 2.0).abs() < 1e-9);
        assert!((c.bbox().w() - 20.0).abs() < 1e-9);
        // 0°から90°の円弧: 外枠は 0..10 x 0..10
        let mut a = Shape { geom: Geom::Arc { c: P::new(0.0, 0.0), r: 10.0, start: 0.0, sweep: FRAC_PI_2 }, weight: 0.25, layer: 0, class: 0, style: Style::default() };
        let bb = a.bbox();
        assert!(bb.min.x.abs() < 1e-9 && (bb.max.x - 10.0).abs() < 1e-9 && (bb.max.y - 10.0).abs() < 1e-9);
        // 左右反転すると 90°から180°
        a.scale_about(P::new(0.0, 0.0), -1.0, 1.0);
        if let Geom::Arc { start, sweep, .. } = a.geom {
            assert!((start - FRAC_PI_2).abs() < 1e-9 && (sweep - FRAC_PI_2).abs() < 1e-9);
        }
    }

    #[test]
    fn rotate_rect() {
        let mut r = Shape { geom: Geom::Rect { a: P::new(0.0, 0.0), b: P::new(20.0, 10.0) }, weight: 0.25, layer: 0, class: 0, style: Style::default() };
        r.rotate_about(P::new(0.0, 0.0), std::f64::consts::FRAC_PI_2);
        assert!(matches!(r.geom, Geom::Rect { .. }));
        let bb = r.bbox();
        assert!((bb.w() - 10.0).abs() < 1e-9 && (bb.h() - 20.0).abs() < 1e-9);
        r.rotate_about(P::new(0.0, 0.0), 30f64.to_radians());
        assert!(matches!(r.geom, Geom::Poly { closed: true, .. }));
        assert!((r.angle_deg().unwrap() - 30.0).abs() < 1e-6);
    }

    #[test]
    fn dimension_values() {
        // 水平寸法: 斜めの2点でも横の長さだけを測る
        let d = dim_parts(P::new(0.0, 0.0), P::new(3640.0, 500.0), P::new(0.0, -1000.0), 0.0, 250.0);
        assert!((d.value - 3640.0).abs() < 1e-9);
        assert!((d.d1.y + 1000.0).abs() < 1e-9 && (d.d2.x - 3640.0).abs() < 1e-9);
        // 斜め寸法
        let a = P::new(0.0, 0.0);
        let b = P::new(300.0, 400.0);
        let d = dim_parts(a, b, a, 0.8f64.atan2(0.6), 250.0);
        assert!((d.value - 500.0).abs() < 1e-9);
        // 縦寸法の数字は下から上へ読む向き
        let d = dim_parts(P::new(0.0, 0.0), P::new(0.0, 1000.0), P::new(-500.0, 0.0), -std::f64::consts::FRAC_PI_2, 250.0);
        assert!((d.text_angle - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert_eq!(dim_label(1234567.4), "1,234,567");
        assert_eq!(dim_label(910.0), "910");
    }

    #[test]
    fn text_box_and_scale() {
        let mut d = Doc::default();
        d.shapes.push(Shape { geom: Geom::Text { p: P::new(0.0, 0.0), text: "AB\n平面図".into(), h: 250.0, angle: 0.0 }, weight: 0.25, layer: 0, class: 0, style: Style::default() });
        let bb = d.shapes[0].bbox();
        assert!((bb.w() - 750.0).abs() < 1e-9); // 全角3文字
        assert!((bb.h() - 250.0 * 2.25).abs() < 1e-9);
        assert_eq!(d.hit(P::new(100.0, -100.0), 1.0), Some(0)); // 枠の中をクリック
        d.set_scale(50.0);
        let Geom::Text { h, .. } = d.shapes[0].geom else { panic!() };
        assert!((h - 125.0).abs() < 1e-9);
        let back = Doc::from_file_str(&d.to_file_string()).unwrap();
        assert_eq!(back.scale, 50.0);
    }

    #[test]
    fn dashes_hatch_and_fill() {
        // 10 の長さを 3 描いて 1 空ける → 描く部分は 3, 3, 2
        let d = dash_polyline(&[P::new(0.0, 0.0), P::new(10.0, 0.0)], &[3.0, 1.0]);
        let lens: Vec<f64> = d.iter().map(|v| v.windows(2).map(|w| w[0].dist(w[1])).sum()).collect();
        assert_eq!(lens.len(), 3);
        assert!((lens[0] - 3.0).abs() < 1e-9 && (lens[2] - 2.0).abs() < 1e-9);
        // 角をまたいでも続く
        let d = dash_polyline(&[P::new(0.0, 0.0), P::new(2.0, 0.0), P::new(2.0, 2.0)], &[3.0, 1.0]);
        assert_eq!(d[0].len(), 3);
        // 10×10 の正方形に間隔 1 の水平線 → 中を通る線は 9 本（端の 0 と 10 は数え方で入らないことがある）
        let sq = [P::new(0.0, 0.0), P::new(10.0, 0.0), P::new(10.0, 10.0), P::new(0.0, 10.0)];
        let h = hatch_lines(&sq, 0.0, 1.0, 1000);
        assert!(h.len() >= 9 && h.len() <= 11);
        assert!(h.iter().all(|(a, b)| (a.dist(*b) - 10.0).abs() < 1e-9));
        // L字（へこんだ形）も三角形に分けられる
        let l = [P::new(0.0, 0.0), P::new(2.0, 0.0), P::new(2.0, 1.0), P::new(1.0, 1.0), P::new(1.0, 2.0), P::new(0.0, 2.0)];
        assert_eq!(triangulate(&l).len(), 4);
        // 塗った四角形は中をクリックしても選べる
        let mut r = Shape { geom: Geom::Rect { a: P::new(0.0, 0.0), b: P::new(10.0, 10.0) }, weight: 0.25, layer: 0, class: 0, style: Style::default() };
        assert!(r.dist(P::new(5.0, 5.0)) > 4.0);
        r.style.fill = FillKind::Solid;
        assert_eq!(r.dist(P::new(5.0, 5.0)), 0.0);
    }

    #[test]
    fn handles_reshape() {
        let st = Style::default();
        // 寸法線の位置を動かしても長さは変わらない
        let mut d = Shape { geom: Geom::Dim { a: P::new(0.0, 0.0), b: P::new(1000.0, 0.0), p: P::new(0.0, 500.0), dir: 0.0, h: 250.0 }, weight: 0.13, layer: 0, class: 0, style: st };
        d.move_handle(2, P::new(300.0, 900.0));
        let Geom::Dim { a, b, p, dir, h } = d.geom.clone() else { panic!() };
        let parts = dim_parts(a, b, p, dir, h);
        assert!((parts.value - 1000.0).abs() < 1e-9 && (parts.d1.y - 900.0).abs() < 1e-9);
        // 測る点を動かすと長さが変わる
        d.move_handle(1, P::new(1500.0, 0.0));
        let Geom::Dim { a, b, p, dir, h } = d.geom.clone() else { panic!() };
        assert!((dim_parts(a, b, p, dir, h).value - 1500.0).abs() < 1e-9);
        // 引出線の矢印の先を伸ばす
        let mut l = Shape { geom: Geom::Leader { a: P::new(0.0, 0.0), b: P::new(100.0, 100.0), text: "x".into(), h: 10.0 }, weight: 0.13, layer: 0, class: 0, style: st };
        l.move_handle(0, P::new(-50.0, -50.0));
        assert_eq!(l.handles()[0], P::new(-50.0, -50.0));
        // 四角形は向かいの角が残る
        let mut r = Shape { geom: Geom::Rect { a: P::new(0.0, 0.0), b: P::new(10.0, 10.0) }, weight: 0.25, layer: 0, class: 0, style: st };
        r.move_handle(2, P::new(20.0, 5.0));
        let bb = r.bbox();
        assert_eq!((bb.min, bb.max), (P::new(0.0, 0.0), P::new(20.0, 5.0)));
        // 円の半径
        let mut c = Shape { geom: Geom::Circle { c: P::new(0.0, 0.0), r: 10.0 }, weight: 0.25, layer: 0, class: 0, style: st };
        c.move_handle(1, P::new(0.0, 30.0));
        assert!((c.bbox().w() - 60.0).abs() < 1e-9);
    }

    #[test]
    fn hit_line() {
        let d = Doc { shapes: vec![Shape { geom: Geom::Line { a: P::new(0.0, 0.0), b: P::new(100.0, 0.0) }, weight: 0.25, layer: 0, class: 0, style: Style::default() }], ..Default::default() };
        assert_eq!(d.hit(P::new(50.0, 3.0), 5.0), Some(0));
        assert_eq!(d.hit(P::new(50.0, 30.0), 5.0), None);
    }
}
