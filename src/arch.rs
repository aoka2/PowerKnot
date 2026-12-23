//! 壁・ドア・窓（数値で形が変わる建築の部品）。
//! 壁は中心線 a→b と厚さ t。つながった端は角をきれいに合わせ、ドア・窓のところは壁を切り欠く。
//! ドア・窓は壁の中心線の上の点 p と向き angle、幅 w を持ち、形は数値から作る。

use crate::model::*;
use serde::{Deserialize, Serialize};

/// 古いファイルのドア・窓の高さ
pub fn default_open_h() -> f64 {
    2000.0
}

/// 建具の種類
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OpeningKind {
    /// 片開きドア
    #[default]
    Door,
    /// 両開きドア
    DoubleDoor,
    /// 片引き戸
    Sliding,
    /// 引違い窓
    Window,
    /// はめ殺し窓
    Fix,
}

impl OpeningKind {
    pub const ALL: [OpeningKind; 5] = [OpeningKind::Door, OpeningKind::DoubleDoor, OpeningKind::Sliding, OpeningKind::Window, OpeningKind::Fix];
    pub fn label(self) -> &'static str {
        match self {
            OpeningKind::Door => "片開きドア",
            OpeningKind::DoubleDoor => "両開きドア",
            OpeningKind::Sliding => "片引き戸",
            OpeningKind::Window => "引違い窓",
            OpeningKind::Fix => "はめ殺し窓",
        }
    }
    pub fn is_window(self) -> bool {
        matches!(self, OpeningKind::Window | OpeningKind::Fix)
    }
    /// 新しく置くときの高さ（mm）
    pub fn default_height(self) -> f64 {
        if self.is_window() { 1100.0 } else { 2000.0 }
    }
    /// 新しく置くときの幅（mm）
    pub fn default_width(self) -> f64 {
        match self {
            OpeningKind::Door | OpeningKind::Sliding => 800.0,
            OpeningKind::DoubleDoor => 1600.0,
            OpeningKind::Window => 1690.0,
            OpeningKind::Fix => 900.0,
        }
    }
}

/// 壁の描き方（つながり、切り欠き）。保存はせず Doc::refresh_arch で毎回作る
#[derive(Clone, Debug, Default)]
pub struct WallCache {
    /// 左（a→b の左）a 側、左 b 側、右 b 側、右 a 側の角
    pub corners: Option<[P; 4]>,
    /// 端の小口の線を描くか（a 側、b 側）
    pub cap: [bool; 2],
    /// ドア・窓で抜くところ（a からの距離の範囲）
    pub gaps: Vec<(f64, f64)>,
    /// T字につながる壁で、片側の面だけ抜くところ（左、右）
    pub side_gaps: [Vec<(f64, f64)>; 2],
}

fn dot(a: P, b: P) -> f64 {
    a.x * b.x + a.y * b.y
}
fn cross(a: P, b: P) -> f64 {
    a.x * b.y - a.y * b.x
}
fn add(a: P, b: P, k: f64) -> P {
    P::new(a.x + b.x * k, a.y + b.y * k)
}
fn sub(a: P, b: P) -> P {
    P::new(a.x - b.x, a.y - b.y)
}
fn left(d: P) -> P {
    P::new(-d.y, d.x)
}
/// 点 p から向き d の直線と、点 q から向き e の直線の交点
fn meet(p: P, d: P, q: P, e: P) -> Option<P> {
    let c = cross(d, e);
    if c.abs() < 1e-9 {
        return None;
    }
    let t = cross(sub(q, p), e) / c;
    Some(add(p, d, t))
}

/// 壁の向き（単位）と長さ
pub fn wall_axis(a: P, b: P) -> Option<(P, f64)> {
    let l = a.dist(b);
    (l > 1e-9).then(|| (P::new((b.x - a.x) / l, (b.y - a.y) / l), l))
}

/// つながりを考えない壁の角
pub fn plain_corners(a: P, b: P, t: f64) -> [P; 4] {
    let Some((u, _)) = wall_axis(a, b) else { return [a; 4] };
    let n = left(u);
    [add(a, n, t / 2.0), add(b, n, t / 2.0), add(b, n, -t / 2.0), add(a, n, -t / 2.0)]
}

/// 凸な多角形を「a から u 向きの距離 >= s」（keep_greater）か「<= s」で切る
fn clip(poly: &[P], a: P, u: P, s: f64, keep_greater: bool) -> Vec<P> {
    let f = |p: P| {
        let v = dot(sub(p, a), u) - s;
        if keep_greater {
            v
        } else {
            -v
        }
    };
    let mut out = vec![];
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        let (fp, fq) = (f(p), f(q));
        if fp >= 0.0 {
            out.push(p);
        }
        if (fp >= 0.0) != (fq >= 0.0) {
            let t = fp / (fp - fq);
            out.push(P::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t));
        }
    }
    out
}

/// 区間 [lo, hi] から、抜く区間を取り除いた残り
fn remaining(lo: f64, hi: f64, cuts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut cs: Vec<(f64, f64)> = cuts.iter().map(|&(a, b)| (a.min(b), a.max(b))).filter(|&(a, b)| b > lo && a < hi).collect();
    cs.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
    let mut out = vec![];
    let mut cur = lo;
    for (a, b) in cs {
        if a > cur + 1e-6 {
            out.push((cur, a));
        }
        cur = cur.max(b);
    }
    if hi > cur + 1e-6 {
        out.push((cur, hi));
    }
    out
}

fn part(geom: Geom, base: &Shape, weight: f64) -> Shape {
    Shape { geom, weight, layer: base.layer, class: base.class, style: Style { fill: FillKind::None, ..base.style } }
}

/// 壁を、塗りの多角形と線に分けたもの
pub fn wall_parts(s: &Shape) -> Vec<Shape> {
    let Geom::Wall { a, b, t, cache } = &s.geom else { return vec![] };
    let (a, b, t) = (*a, *b, *t);
    let Some((u, l)) = wall_axis(a, b) else { return vec![] };
    let n = left(u);
    let c = cache.corners.unwrap_or_else(|| plain_corners(a, b, t));
    let cap = if cache.corners.is_some() { cache.cap } else { [true, true] };
    let proj = |p: P| dot(sub(p, a), u);
    let at = |s: f64, off: f64| add(add(a, u, s), n, off);
    let mut out = vec![];
    // 塗り（ドア・窓のところは抜く）
    if s.style.fill != FillKind::None {
        let lo = proj(c[0]).min(proj(c[3])) - 1.0;
        let hi = proj(c[1]).max(proj(c[2])) + 1.0;
        for (s0, s1) in remaining(lo, hi, &cache.gaps) {
            let piece = clip(&clip(&c, a, u, s0, true), a, u, s1, false);
            if piece.len() >= 3 {
                let mut sh = part(Geom::Poly { pts: piece, closed: true }, s, 0.05);
                sh.style.fill = s.style.fill;
                sh.style.color = s.style.fill_color;
                sh.style.dash = Dash::Solid;
                out.push(sh);
            }
        }
    }
    // 両側の面の線
    for (side, (p, q), off) in [(0usize, (c[0], c[1]), t / 2.0), (1, (c[3], c[2]), -t / 2.0)] {
        let mut cuts = cache.gaps.clone();
        cuts.extend(cache.side_gaps[side].iter().copied());
        let (s0, s1) = (proj(p), proj(q));
        for (x, y) in remaining(s0, s1, &cuts) {
            let pa = if (x - s0).abs() < 1e-6 { p } else { at(x, off) };
            let pb = if (y - s1).abs() < 1e-6 { q } else { at(y, off) };
            out.push(part(Geom::Line { a: pa, b: pb }, s, s.weight));
        }
    }
    // 小口（つながっていない端）
    if cap[0] && !cache.gaps.iter().any(|&(g0, g1)| g0 <= 0.0 && g1 >= 0.0) {
        out.push(part(Geom::Line { a: c[0], b: c[3] }, s, s.weight));
    }
    if cap[1] && !cache.gaps.iter().any(|&(g0, g1)| g0 <= l && g1 >= l) {
        out.push(part(Geom::Line { a: c[1], b: c[2] }, s, s.weight));
    }
    // ドア・窓の両脇の小口
    for &(g0, g1) in &cache.gaps {
        for g in [g0, g1] {
            if g > 1e-6 && g < l - 1e-6 {
                out.push(part(Geom::Line { a: at(g, t / 2.0), b: at(g, -t / 2.0) }, s, s.weight));
            }
        }
    }
    out
}

/// ドア・窓の形
pub fn opening_parts(s: &Shape) -> Vec<Shape> {
    let Geom::Opening { p, angle, w, t, kind, hinge, swing, .. } = &s.geom else { return vec![] };
    let (w, t) = (*w, *t);
    let h = w / 2.0;
    let thin = s.weight.min(0.13);
    let line = |ax: f64, ay: f64, bx: f64, by: f64| part(Geom::Line { a: P::new(ax, ay), b: P::new(bx, by) }, s, thin);
    let half_pi = std::f64::consts::FRAC_PI_2;
    // 吊元が左（x=-w/2）、+y 側に開く形で作ってから反転する
    let mut local = match kind {
        OpeningKind::Door => vec![
            line(-h, t / 2.0, -h, t / 2.0 + w),
            part(Geom::Arc { c: P::new(-h, t / 2.0), r: w, start: 0.0, sweep: half_pi }, s, thin),
        ],
        OpeningKind::DoubleDoor => vec![
            line(-h, t / 2.0, -h, t / 2.0 + h),
            part(Geom::Arc { c: P::new(-h, t / 2.0), r: h, start: 0.0, sweep: half_pi }, s, thin),
            line(h, t / 2.0, h, t / 2.0 + h),
            part(Geom::Arc { c: P::new(h, t / 2.0), r: h, start: half_pi, sweep: half_pi }, s, thin),
        ],
        OpeningKind::Sliding => {
            // 戸は壁の厚みの中。開ける向きに矢印
            let y0 = -t * 0.15;
            let y1 = t * 0.15;
            let mut v = vec![part(Geom::Rect { a: P::new(-h, y0), b: P::new(h, y1) }, s, thin)];
            let ay = t / 2.0 + w * 0.08;
            v.push(line(h * 0.5, ay, -h * 0.5, ay));
            v.push(line(-h * 0.5, ay, -h * 0.5 + w * 0.06, ay + w * 0.03));
            v.push(line(-h * 0.5, ay, -h * 0.5 + w * 0.06, ay - w * 0.03));
            v
        }
        OpeningKind::Window => vec![
            line(-h, t / 2.0, h, t / 2.0),
            line(-h, -t / 2.0, h, -t / 2.0),
            line(-h, t * 0.12, w * 0.05, t * 0.12),
            line(-w * 0.05, -t * 0.12, h, -t * 0.12),
        ],
        OpeningKind::Fix => vec![line(-h, t / 2.0, h, t / 2.0), line(-h, -t / 2.0, h, -t / 2.0), line(-h, 0.0, h, 0.0)],
    };
    let o = P::new(0.0, 0.0);
    let (sx, sy) = (if *hinge { -1.0 } else { 1.0 }, if *swing { -1.0 } else { 1.0 });
    for sh in &mut local {
        if sx < 0.0 || sy < 0.0 {
            sh.scale_about(o, sx, sy);
        }
        sh.rotate_about(o, *angle);
        sh.translate(p.x, p.y);
    }
    local
}

/// ドア・窓の外形（壁の厚みの四角）
pub fn opening_box(p: P, angle: f64, w: f64, t: f64) -> [P; 4] {
    let u = P::new(angle.cos(), angle.sin());
    let n = left(u);
    let (h, k) = (w / 2.0, t / 2.0);
    [add(add(p, u, -h), n, k), add(add(p, u, h), n, k), add(add(p, u, h), n, -k), add(add(p, u, -h), n, -k)]
}

/// 置こうとしている点に一番近い壁（中心線への足、向き、厚さ）
pub fn nearest_wall(doc: &Doc, q: P, tol: f64) -> Option<(P, f64, f64)> {
    let mut best: Option<(f64, P, f64, f64)> = None;
    for s in &doc.shapes {
        let Geom::Wall { a, b, t, .. } = &s.geom else { continue };
        if doc.vis_of(s) == Vis::Hide {
            continue;
        }
        let Some((u, l)) = wall_axis(*a, *b) else { continue };
        let k = dot(sub(q, *a), u).clamp(0.0, l);
        let foot = add(*a, u, k);
        let d = foot.dist(q);
        if d <= t / 2.0 + tol && best.map_or(true, |b| d < b.0) {
            best = Some((d, foot, u.y.atan2(u.x), *t));
        }
    }
    best.map(|(_, p, a, t)| (p, a, t))
}

impl Doc {
    /// 壁のつながりとドア・窓の切り欠きを計算し直す（毎フレーム、読み込み時、書き出し前）
    pub fn refresh_arch(&mut self) {
        struct W {
            i: usize,
            a: P,
            b: P,
            t: f64,
            u: P,
            l: f64,
        }
        let walls: Vec<W> = self
            .shapes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match &s.geom {
                Geom::Wall { a, b, t, .. } => wall_axis(*a, *b).map(|(u, l)| W { i, a: *a, b: *b, t: *t, u, l }),
                _ => None,
            })
            .collect();
        if walls.is_empty() {
            return;
        }
        let tol = 1.0;
        let mut caches: Vec<WallCache> = walls.iter().map(|w| WallCache { corners: Some(plain_corners(w.a, w.b, w.t)), cap: [true, true], ..Default::default() }).collect();
        for (wi, w) in walls.iter().enumerate() {
            for e in 0..2 {
                let q = if e == 0 { w.a } else { w.b };
                let d_i = if e == 0 { w.u } else { P::new(-w.u.x, -w.u.y) };
                let others: Vec<(usize, usize)> = walls
                    .iter()
                    .enumerate()
                    .filter(|&(j, _)| j != wi)
                    .flat_map(|(j, o)| [(j, 0usize, o.a), (j, 1, o.b)])
                    .filter(|&(_, _, p)| p.dist(q) <= tol)
                    .map(|(j, ej, _)| (j, ej))
                    .collect();
                let mut c = caches[wi].corners.unwrap();
                // d_i（つなぎ目から壁の中へ向かう向き）の左の面の角と右の面の角。
                // e==0 なら d_i=a→b なので角0と角3、e==1 なら逆向きなので角2と角1
                let (ki, ko) = if e == 0 { (0, 3) } else { (2, 1) };
                match others.len() {
                    0 => {
                        // T字: ほかの壁の途中に当たっていたら、その面まで伸ばす
                        for (j, o) in walls.iter().enumerate() {
                            if j == wi || cross(w.u, o.u).abs() < 1e-3 {
                                continue;
                            }
                            let k = dot(sub(q, o.a), o.u);
                            let off = cross(o.u, sub(q, o.a)); // 左がプラス
                            if k <= tol || k >= o.l - tol || off.abs() > o.t / 2.0 + tol {
                                continue;
                            }
                            let far = if e == 0 { w.b } else { w.a };
                            let side = if cross(o.u, sub(far, o.a)) >= 0.0 { 1.0 } else { -1.0 };
                            let face = add(o.a, left(o.u), side * o.t / 2.0);
                            let nl = left(d_i);
                            let p1 = meet(add(q, nl, w.t / 2.0), d_i, face, o.u);
                            let p2 = meet(add(q, nl, -w.t / 2.0), d_i, face, o.u);
                            if let (Some(p1), Some(p2)) = (p1, p2) {
                                c[ki] = p1;
                                c[ko] = p2;
                                caches[wi].cap[e] = false;
                                let (s1, s2) = (dot(sub(p1, o.a), o.u), dot(sub(p2, o.a), o.u));
                                let sidx = if side > 0.0 { 0 } else { 1 };
                                caches[j].side_gaps[sidx].push((s1.min(s2), s1.max(s2)));
                            }
                            break;
                        }
                    }
                    1 => {
                        let (j, ej) = others[0];
                        let o = &walls[j];
                        let d_j = if ej == 0 { o.u } else { P::new(-o.u.x, -o.u.y) };
                        let (nli, nlj) = (left(d_i), left(d_j));
                        // i の左の面は j の右の面と、i の右の面は j の左の面と交わる
                        let inner = meet(add(q, nli, w.t / 2.0), d_i, add(q, nlj, -o.t / 2.0), d_j);
                        let outer = meet(add(q, nli, -w.t / 2.0), d_i, add(q, nlj, o.t / 2.0), d_j);
                        caches[wi].cap[e] = false;
                        if let (Some(pi), Some(po)) = (inner, outer) {
                            // 鋭すぎる角は伸ばしすぎないよう、そのまま突き付ける
                            let lim = 4.0 * w.t.max(o.t);
                            if pi.dist(q) < lim && po.dist(q) < lim {
                                c[ki] = pi;
                                c[ko] = po;
                            }
                        }
                    }
                    _ => caches[wi].cap[e] = false,
                }
                caches[wi].corners = Some(c);
            }
        }
        // ドア・窓: 乗っている壁を切り欠き、厚さを壁に合わせる
        let mut thick: Vec<(usize, f64)> = vec![];
        for (oi, s) in self.shapes.iter().enumerate() {
            let Geom::Opening { p, angle, w: ow, .. } = &s.geom else { continue };
            let dir = P::new(angle.cos(), angle.sin());
            for (wi, w) in walls.iter().enumerate() {
                if cross(w.u, dir).abs() > 1e-3 {
                    continue;
                }
                let off = cross(w.u, sub(*p, w.a));
                let k = dot(sub(*p, w.a), w.u);
                if off.abs() <= w.t / 2.0 + tol && k >= -tol && k <= w.l + tol {
                    caches[wi].gaps.push((k - ow / 2.0, k + ow / 2.0));
                    thick.push((oi, w.t));
                    break;
                }
            }
        }
        for (w, c) in walls.iter().zip(caches) {
            if let Geom::Wall { cache, .. } = &mut self.shapes[w.i].geom {
                *cache = c;
            }
        }
        for (oi, tw) in thick {
            if let Geom::Opening { t, .. } = &mut self.shapes[oi].geom {
                *t = tw;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(ax: f64, ay: f64, bx: f64, by: f64) -> Shape {
        let mut style = Style::default();
        style.fill = FillKind::Solid;
        Shape { geom: Geom::Wall { a: P::new(ax, ay), b: P::new(bx, by), t: 100.0, cache: WallCache::default() }, weight: 0.35, layer: 0, class: 0, style }
    }

    fn corners(d: &Doc, i: usize) -> [P; 4] {
        let Geom::Wall { cache, .. } = &d.shapes[i].geom else { panic!() };
        cache.corners.unwrap()
    }

    #[test]
    fn l_corner_is_mitered() {
        let mut d = Doc { shapes: vec![wall(0.0, 0.0, 1000.0, 0.0), wall(1000.0, 0.0, 1000.0, 1000.0)], ..Default::default() };
        d.refresh_arch();
        let c = corners(&d, 0);
        // 左（内側）の b 側は (950, 50)、右（外側）は (1050, -50)
        assert!(c[1].dist(P::new(950.0, 50.0)) < 1e-6, "{:?}", c);
        assert!(c[2].dist(P::new(1050.0, -50.0)) < 1e-6, "{:?}", c);
        let c2 = corners(&d, 1);
        assert!(c2[0].dist(P::new(950.0, 50.0)) < 1e-6 || c2[3].dist(P::new(950.0, 50.0)) < 1e-6, "{:?}", c2);
        // 角には小口の線を引かない
        let lines = wall_parts(&d.shapes[0]).iter().filter(|s| matches!(s.geom, Geom::Line { .. })).count();
        assert_eq!(lines, 3); // 両面と a 側の小口
    }

    #[test]
    fn t_junction_trims_and_cuts_face() {
        let mut d = Doc { shapes: vec![wall(0.0, 0.0, 2000.0, 0.0), wall(1000.0, 0.0, 1000.0, 1000.0)], ..Default::default() };
        d.refresh_arch();
        let c = corners(&d, 1);
        assert!((c[0].y - 50.0).abs() < 1e-6 && (c[3].y - 50.0).abs() < 1e-6, "{:?}", c);
        let Geom::Wall { cache, .. } = &d.shapes[0].geom else { panic!() };
        assert_eq!(cache.side_gaps[0], vec![(950.0, 1050.0)]);
    }

    #[test]
    fn door_cuts_wall() {
        let door = Shape { geom: Geom::Opening { p: P::new(500.0, 0.0), angle: 0.0, w: 800.0, t: 0.0, kind: OpeningKind::Door, hinge: false, swing: false, h: 2000.0, mark: String::new() }, weight: 0.13, layer: 0, class: 0, style: Style::default() };
        let mut d = Doc { shapes: vec![wall(0.0, 0.0, 2000.0, 0.0), door], ..Default::default() };
        d.refresh_arch();
        let Geom::Opening { t, .. } = d.shapes[1].geom else { panic!() };
        assert_eq!(t, 100.0);
        let parts = wall_parts(&d.shapes[0]);
        let fills = parts.iter().filter(|s| matches!(s.geom, Geom::Poly { .. })).count();
        assert_eq!(fills, 2);
        // 扉の先端は壁から幅だけ離れる
        let op = opening_parts(&d.shapes[1]);
        let bb = op.iter().map(|s| s.bbox()).reduce(|a, b| a.union(b)).unwrap();
        assert!((bb.max.y - 850.0).abs() < 1e-6, "{bb:?}");
        // ファイルに入れて戻しても形が同じ
        let mut back = Doc::from_file_str(&d.to_file_string()).unwrap();
        back.refresh_arch();
        assert_eq!(wall_parts(&back.shapes[0]).len(), parts.len());
        // PDF と DXF にも出る（DXF は線と円弧にばらす）
        assert!(crate::pdf::export(&d, crate::pdf::Paper::A4, true, None).is_ok());
        let dxf = String::from_utf8_lossy(&crate::dxf::export(&d)).into_owned();
        assert_eq!(dxf.lines().filter(|l| l.trim() == "ARC").count(), 1);
    }
}
