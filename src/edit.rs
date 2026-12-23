//! 編集の計算: オフセット、トリム、2本の線を角でつなぐ（結合）。画面から切り離した土台

use crate::model::*;
use std::f64::consts::TAU;

/// 交点を求めるための形の部品（線分か円弧）
#[derive(Clone, Copy, Debug)]
pub enum Prim {
    Seg(P, P),
    /// start から反時計回りに sweep。円は sweep = TAU
    Arc { c: P, r: f64, start: f64, sweep: f64 },
}

/// 交点を求められる図形の部品。文字・寸法・引出線は対象外。シンボル・壁は中身でみる
pub fn prims(s: &Shape) -> Vec<Prim> {
    match &s.geom {
        Geom::Line { a, b } => vec![Prim::Seg(*a, *b)],
        Geom::Rect { .. } | Geom::Poly { .. } => s.segments().into_iter().map(|(a, b)| Prim::Seg(a, b)).collect(),
        Geom::Circle { c, r } => vec![Prim::Arc { c: *c, r: *r, start: 0.0, sweep: TAU }],
        Geom::Arc { c, r, start, sweep } => vec![Prim::Arc { c: *c, r: *r, start: *start, sweep: *sweep }],
        Geom::Text { .. } | Geom::Dim { .. } | Geom::Leader { .. } => vec![],
        Geom::Symbol { .. } | Geom::Wall { .. } | Geom::Opening { .. } => crate::symbol::flatten(std::slice::from_ref(s)).iter().filter(|p| !p.geom.is_compound()).flat_map(prims).collect(),
    }
}

fn on_arc(ang: f64, start: f64, sweep: f64) -> bool {
    sweep >= TAU - 1e-12 || angle_in(ang, start, sweep)
}

/// 2つの部品の交点
pub fn intersect(p: Prim, q: Prim) -> Vec<P> {
    match (p, q) {
        (Prim::Seg(a, b), Prim::Seg(c, d)) => segment_intersection(a, b, c, d).into_iter().collect(),
        (Prim::Seg(a, b), Prim::Arc { c, r, start, sweep }) | (Prim::Arc { c, r, start, sweep }, Prim::Seg(a, b)) => {
            line_circle(a, b, c, r).into_iter().filter(|&(t, x)| (-1e-9..=1.0 + 1e-9).contains(&t) && on_arc((x.y - c.y).atan2(x.x - c.x), start, sweep)).map(|(_, x)| x).collect()
        }
        (Prim::Arc { c: c1, r: r1, start: s1, sweep: w1 }, Prim::Arc { c: c2, r: r2, start: s2, sweep: w2 }) => circle_circle(c1, r1, c2, r2)
            .into_iter()
            .filter(|x| on_arc((x.y - c1.y).atan2(x.x - c1.x), s1, w1) && on_arc((x.y - c2.y).atan2(x.x - c2.x), s2, w2))
            .collect(),
    }
}

/// 直線 a→b（t で表す）と円の交点
fn line_circle(a: P, b: P, c: P, r: f64) -> Vec<(f64, P)> {
    let d = P::new(b.x - a.x, b.y - a.y);
    let f = P::new(a.x - c.x, a.y - c.y);
    let qa = d.x * d.x + d.y * d.y;
    if qa < 1e-18 {
        return vec![];
    }
    let qb = 2.0 * (f.x * d.x + f.y * d.y);
    let qc = f.x * f.x + f.y * f.y - r * r;
    let disc = qb * qb - 4.0 * qa * qc;
    if disc < 0.0 {
        return vec![];
    }
    let sq = disc.sqrt();
    let mut v = vec![];
    for t in [(-qb - sq) / (2.0 * qa), (-qb + sq) / (2.0 * qa)] {
        if !v.iter().any(|&(u, _): &(f64, P)| (u - t).abs() < 1e-12) {
            v.push((t, P::new(a.x + d.x * t, a.y + d.y * t)));
        }
    }
    v
}

fn circle_circle(c1: P, r1: f64, c2: P, r2: f64) -> Vec<P> {
    let d = c1.dist(c2);
    if d < 1e-12 || d > r1 + r2 + 1e-9 || d < (r1 - r2).abs() - 1e-9 {
        return vec![];
    }
    let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h = (r1 * r1 - a * a).max(0.0).sqrt();
    let (ux, uy) = ((c2.x - c1.x) / d, (c2.y - c1.y) / d);
    let m = P::new(c1.x + ux * a, c1.y + uy * a);
    if h < 1e-9 {
        return vec![m];
    }
    vec![P::new(m.x - uy * h, m.y + ux * h), P::new(m.x + uy * h, m.y - ux * h)]
}

// ---------------- オフセット ----------------

/// 図形を距離 d だけずらした写し。toward の側に作る。作れない図形は None
pub fn offset(s: &Shape, d: f64, toward: P) -> Option<Shape> {
    let geom = match &s.geom {
        Geom::Line { a, b } => {
            let n = unit_normal(*a, *b)?;
            let side = if (toward.x - a.x) * n.x + (toward.y - a.y) * n.y >= 0.0 { d } else { -d };
            Geom::Line { a: P::new(a.x + n.x * side, a.y + n.y * side), b: P::new(b.x + n.x * side, b.y + n.y * side) }
        }
        Geom::Rect { a, b } => {
            let bb = BBox::from_points(*a, *b);
            let inside = bb.contains(toward);
            let k = if inside { -d } else { d };
            if bb.w() + 2.0 * k <= 1e-6 || bb.h() + 2.0 * k <= 1e-6 {
                return None;
            }
            Geom::Rect { a: P::new(bb.min.x - k, bb.min.y - k), b: P::new(bb.max.x + k, bb.max.y + k) }
        }
        Geom::Circle { c, r } => {
            let r2 = if toward.dist(*c) < *r { r - d } else { r + d };
            if r2 <= 1e-6 {
                return None;
            }
            Geom::Circle { c: *c, r: r2 }
        }
        Geom::Arc { c, r, start, sweep } => {
            let r2 = if toward.dist(*c) < *r { r - d } else { r + d };
            if r2 <= 1e-6 {
                return None;
            }
            Geom::Arc { c: *c, r: r2, start: *start, sweep: *sweep }
        }
        Geom::Poly { pts, closed } => {
            if pts.len() < 2 {
                return None;
            }
            // 左側（進む向きの左）へのずらし量の符号を、toward の側で決める
            let k = if *closed {
                let area: f64 = (0..pts.len()).map(|i| {
                    let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
                    p.x * q.y - q.x * p.y
                }).sum::<f64>();
                let ccw = area > 0.0;
                let inside = point_in_poly(toward, pts);
                // 反時計回りなら左が内側
                if inside == ccw { d } else { -d }
            } else {
                let (i, _) = s.segments().iter().enumerate().map(|(i, &(a, b))| (i, dist_to_segment(toward, a, b))).min_by(|x, y| x.1.partial_cmp(&y.1).unwrap())?;
                let (a, b) = (pts[i], pts[i + 1]);
                let n = unit_normal(a, b)?;
                if (toward.x - a.x) * n.x + (toward.y - a.y) * n.y >= 0.0 { d } else { -d }
            };
            Geom::Poly { pts: offset_polyline(pts, *closed, k)?, closed: *closed }
        }
        _ => return None,
    };
    Some(Shape { geom, ..s.clone() })
}

/// a→b の左向きの単位法線
fn unit_normal(a: P, b: P) -> Option<P> {
    let l = a.dist(b);
    (l > 1e-9).then(|| P::new(-(b.y - a.y) / l, (b.x - a.x) / l))
}

/// 折れ線を左へ k ずらす（角は延長して合わせる）
fn offset_polyline(pts: &[P], closed: bool, k: f64) -> Option<Vec<P>> {
    // 同じ点が続くと向きが決まらないので除く
    let mut v: Vec<P> = vec![];
    for &p in pts {
        if v.last().is_none_or(|q: &P| q.dist(p) > 1e-9) {
            v.push(p);
        }
    }
    if closed && v.len() > 2 && v[0].dist(*v.last().unwrap()) < 1e-9 {
        v.pop();
    }
    let n = v.len();
    if n < 2 {
        return None;
    }
    let seg_count = if closed { n } else { n - 1 };
    let lines: Vec<(P, P)> = (0..seg_count)
        .map(|i| {
            let (a, b) = (v[i], v[(i + 1) % n]);
            let nn = unit_normal(a, b).unwrap();
            (P::new(a.x + nn.x * k, a.y + nn.y * k), P::new(b.x + nn.x * k, b.y + nn.y * k))
        })
        .collect();
    let meet = |l1: (P, P), l2: (P, P)| -> P {
        let r = P::new(l1.1.x - l1.0.x, l1.1.y - l1.0.y);
        let q = P::new(l2.1.x - l2.0.x, l2.1.y - l2.0.y);
        let den = r.x * q.y - r.y * q.x;
        if den.abs() < 1e-12 {
            return l1.1; // まっすぐ続くとき
        }
        let t = ((l2.0.x - l1.0.x) * q.y - (l2.0.y - l1.0.y) * q.x) / den;
        P::new(l1.0.x + r.x * t, l1.0.y + r.y * t)
    };
    let mut out = vec![];
    for i in 0..n {
        let p = if closed {
            meet(lines[(i + seg_count - 1) % seg_count], lines[i % seg_count])
        } else if i == 0 {
            lines[0].0
        } else if i == n - 1 {
            lines[seg_count - 1].1
        } else {
            meet(lines[i - 1], lines[i])
        };
        out.push(p);
    }
    Some(out)
}

// ---------------- トリム ----------------

/// 図形の、交点で区切られたうち at を含む部分を取り除いた残り。
/// cutters はほかの図形の部品。区切る交点がなければ None
pub fn trim(s: &Shape, at: P, cutters: &[Prim]) -> Option<Vec<Shape>> {
    let with = |g: Geom| Shape { geom: g, ..s.clone() };
    match &s.geom {
        Geom::Line { a, b } => {
            let l = a.dist(*b);
            if l < 1e-9 {
                return None;
            }
            let ts = cut_params_seg(*a, *b, cutters);
            let t_at = proj_t(at, *a, *b);
            let (lo, hi) = interval(&ts, t_at, 0.0, 1.0)?;
            let lerp = |t: f64| P::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            let mut out = vec![];
            if lo > 1e-9 {
                out.push(with(Geom::Line { a: *a, b: lerp(lo) }));
            }
            if hi < 1.0 - 1e-9 {
                out.push(with(Geom::Line { a: lerp(hi), b: *b }));
            }
            Some(out)
        }
        Geom::Rect { a, b } => trim(&with(Geom::Poly { pts: rect_corners(*a, *b).to_vec(), closed: true }), at, cutters),
        Geom::Poly { pts, closed } => trim_poly(s, pts, *closed, at, cutters),
        Geom::Circle { c, r } => {
            let angs = cut_angles(*c, *r, cutters);
            if angs.len() < 2 {
                return None;
            }
            let a_at = (at.y - c.y).atan2(at.x - c.x).rem_euclid(TAU);
            // a_at を挟む2つの交点の間を消し、残りを円弧にする
            let mut sorted = angs.clone();
            sorted.sort_by(|x, y| x.partial_cmp(y).unwrap());
            let after = sorted.iter().copied().find(|&x| x > a_at).unwrap_or(sorted[0]);
            let before = sorted.iter().copied().rev().find(|&x| x < a_at).unwrap_or(*sorted.last().unwrap());
            // 残すのは after から before まで（反時計回り）
            let sweep = (before - after).rem_euclid(TAU);
            if sweep < 1e-9 {
                return Some(vec![]);
            }
            Some(vec![with(Geom::Arc { c: *c, r: *r, start: after, sweep })])
        }
        Geom::Arc { c, r, start, sweep } => {
            let rel = |ang: f64| (ang - start).rem_euclid(TAU);
            let ts: Vec<f64> = cut_angles(*c, *r, cutters).into_iter().map(rel).filter(|&t| t > 1e-9 && t < sweep - 1e-9).collect();
            let t_at = rel((at.y - c.y).atan2(at.x - c.x)).min(*sweep);
            let (lo, hi) = interval(&ts, t_at, 0.0, *sweep)?;
            let mut out = vec![];
            if lo > 1e-9 {
                out.push(with(Geom::Arc { c: *c, r: *r, start: *start, sweep: lo }));
            }
            if hi < sweep - 1e-9 {
                out.push(with(Geom::Arc { c: *c, r: *r, start: start + hi, sweep: sweep - hi }));
            }
            Some(out)
        }
        _ => None,
    }
}

/// ts（0〜end の区切り）のうち、t を挟む区間。区切りが1つもなければ None
fn interval(ts: &[f64], t: f64, start: f64, end: f64) -> Option<(f64, f64)> {
    let inner: Vec<f64> = ts.iter().copied().filter(|&x| x > start + 1e-9 && x < end - 1e-9).collect();
    if inner.is_empty() {
        return None;
    }
    let lo = inner.iter().copied().filter(|&x| x <= t).fold(start, f64::max);
    let hi = inner.iter().copied().filter(|&x| x > t).fold(end, f64::min);
    Some((lo, hi))
}

fn proj_t(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    (((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0)
}

fn cut_params_seg(a: P, b: P, cutters: &[Prim]) -> Vec<f64> {
    cutters.iter().flat_map(|&q| intersect(Prim::Seg(a, b), q)).map(|x| proj_t(x, a, b)).collect()
}

fn cut_angles(c: P, r: f64, cutters: &[Prim]) -> Vec<f64> {
    let mut v: Vec<f64> = cutters.iter().flat_map(|&q| intersect(Prim::Arc { c, r, start: 0.0, sweep: TAU }, q)).map(|x| (x.y - c.y).atan2(x.x - c.x).rem_euclid(TAU)).collect();
    v.sort_by(|x, y| x.partial_cmp(y).unwrap());
    v.dedup_by(|x, y| (*x - *y).abs() < 1e-9);
    v
}

/// 折れ線・多角形のトリム。長さで位置を表して区切る
fn trim_poly(s: &Shape, pts: &[P], closed: bool, at: P, cutters: &[Prim]) -> Option<Vec<Shape>> {
    let mut v = pts.to_vec();
    if closed {
        v.push(pts[0]);
    }
    let mut acc = vec![0.0];
    for w in v.windows(2) {
        acc.push(acc.last().unwrap() + w[0].dist(w[1]));
    }
    let total = *acc.last().unwrap();
    if total < 1e-9 {
        return None;
    }
    let point_at = |m: f64| -> P {
        let m = m.clamp(0.0, total);
        for i in 0..v.len() - 1 {
            if m <= acc[i + 1] + 1e-12 {
                let l = acc[i + 1] - acc[i];
                let t = if l > 1e-12 { (m - acc[i]) / l } else { 0.0 };
                return P::new(v[i].x + (v[i + 1].x - v[i].x) * t, v[i].y + (v[i + 1].y - v[i].y) * t);
            }
        }
        *v.last().unwrap()
    };
    let mut cuts = vec![];
    for i in 0..v.len() - 1 {
        let l = acc[i + 1] - acc[i];
        for t in cut_params_seg(v[i], v[i + 1], cutters) {
            cuts.push(acc[i] + t * l);
        }
    }
    // 位置 at に一番近い場所
    let (mut m_at, mut best) = (0.0, f64::INFINITY);
    for i in 0..v.len() - 1 {
        let t = if v[i].dist(v[i + 1]) > 1e-12 { proj_t(at, v[i], v[i + 1]) } else { 0.0 };
        let q = P::new(v[i].x + (v[i + 1].x - v[i].x) * t, v[i].y + (v[i + 1].y - v[i].y) * t);
        if q.dist(at) < best {
            best = q.dist(at);
            m_at = acc[i] + t * (acc[i + 1] - acc[i]);
        }
    }
    // m0 から m1 までの折れ線（角の点も入れる）
    let piece = |m0: f64, m1: f64| -> Vec<P> {
        let mut out = vec![point_at(m0)];
        for (i, &a) in acc.iter().enumerate() {
            if a > m0 + 1e-9 && a < m1 - 1e-9 {
                out.push(v[i]);
            }
        }
        out.push(point_at(m1));
        out
    };
    let with = |pts: Vec<P>| Shape { geom: if pts.len() == 2 { Geom::Line { a: pts[0], b: pts[1] } } else { Geom::Poly { pts, closed: false } }, ..s.clone() };
    if closed {
        // 輪なので、交点が2つ以上いる。at を挟む2点の間を消し、残りを1本の折れ線にする
        let mut cs: Vec<f64> = cuts.into_iter().map(|m| m.rem_euclid(total)).collect();
        cs.sort_by(|x, y| x.partial_cmp(y).unwrap());
        cs.dedup_by(|x, y| (*x - *y).abs() < 1e-9);
        if cs.len() < 2 {
            return None;
        }
        let after = cs.iter().copied().find(|&x| x > m_at).unwrap_or(cs[0]);
        let before = cs.iter().copied().rev().find(|&x| x < m_at).unwrap_or(*cs.last().unwrap());
        // 残すのは after から before まで（輪を回って）
        let end = if before > after { before } else { before + total };
        let mut pts = vec![];
        let steps = piece_wrapped(&piece, after, end, total);
        for p in steps {
            if pts.last().is_none_or(|q: &P| q.dist(p) > 1e-9) {
                pts.push(p);
            }
        }
        return Some(if pts.len() >= 2 { vec![with(pts)] } else { vec![] });
    }
    let (lo, hi) = interval(&cuts, m_at, 0.0, total)?;
    let mut out = vec![];
    if lo > 1e-9 {
        out.push(with(piece(0.0, lo)));
    }
    if hi < total - 1e-9 {
        out.push(with(piece(hi, total)));
    }
    Some(out)
}

/// 輪の上で m0 から m1（m1 は total を超えてもよい）までの点
fn piece_wrapped(piece: &dyn Fn(f64, f64) -> Vec<P>, m0: f64, m1: f64, total: f64) -> Vec<P> {
    if m1 <= total + 1e-9 {
        piece(m0, m1.min(total))
    } else {
        let mut v = piece(m0, total);
        v.extend(piece(0.0, m1 - total));
        v
    }
}

// ---------------- 結合（2本の線を角でつなぐ） ----------------

/// 線 s1（ck1 の側を残す）と線 s2（ck2 の側を残す）を、延長した交点で角にする
pub fn join_lines(a1: P, b1: P, ck1: P, a2: P, b2: P, ck2: P) -> Option<((P, P), (P, P))> {
    let r = P::new(b1.x - a1.x, b1.y - a1.y);
    let q = P::new(b2.x - a2.x, b2.y - a2.y);
    let den = r.x * q.y - r.y * q.x;
    if den.abs() < 1e-12 {
        return None; // 平行
    }
    let t = ((a2.x - a1.x) * q.y - (a2.y - a1.y) * q.x) / den;
    let x = P::new(a1.x + r.x * t, a1.y + r.y * t);
    let fix = |a: P, b: P, ck: P| -> (P, P) {
        // 交点から見てクリックした側の端を残し、もう一方の端を交点にする
        let d = P::new(b.x - a.x, b.y - a.y);
        let dot = |p: P| (p.x - x.x) * d.x + (p.y - x.y) * d.y;
        let side = dot(ck);
        if dot(a) * side >= dot(b) * side {
            // a の方がクリック側
            (a, x)
        } else {
            (x, b)
        }
    };
    Some((fix(a1, b1, ck1), fix(a2, b2, ck2)))
}

/// 角の仕上げ方
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corner {
    /// 半径 r の円弧で丸める
    Round(f64),
    /// 角から d の所で斜めに切る
    Cut(f64),
}

/// 2本の線を角でつないでから、その角を丸める・面取りする。
/// 返すのは 線1、線2、角に足す図形（円弧か直線）
pub fn corner_lines(a1: P, b1: P, ck1: P, a2: P, b2: P, ck2: P, how: Corner) -> Result<((P, P), (P, P), Geom), &'static str> {
    let ((p1, q1), (p2, q2)) = join_lines(a1, b1, ck1, a2, b2, ck2).ok_or("平行な線には使えません")?;
    // join_lines は角の側の端を交点にしている。交点 x と、残る遠い端
    let (x, far1, x_first1) = if p1 == q1 { return Err("線が短すぎます") } else if is_corner(p1, p2, q2) { (p1, q1, true) } else { (q1, p1, false) };
    let (far2, x_first2) = if p2.dist(x) < 1e-9 { (q2, true) } else { (p2, false) };
    let unit = |v: P| {
        let l = (v.x * v.x + v.y * v.y).sqrt();
        P::new(v.x / l, v.y / l)
    };
    let (l1, l2) = (x.dist(far1), x.dist(far2));
    if l1 < 1e-9 || l2 < 1e-9 {
        return Err("線が短すぎます");
    }
    let u1 = unit(P::new(far1.x - x.x, far1.y - x.y));
    let u2 = unit(P::new(far2.x - x.x, far2.y - x.y));
    let cos = (u1.x * u2.x + u1.y * u2.y).clamp(-1.0, 1.0);
    let theta = cos.acos(); // 2本の線の間の角
    if theta < 1e-6 || theta > std::f64::consts::PI - 1e-6 {
        return Err("まっすぐ続く線には使えません");
    }
    let (d, extra) = match how {
        Corner::Round(r) => {
            let d = r / (theta / 2.0).tan();
            let t1 = P::new(x.x + u1.x * d, x.y + u1.y * d);
            let t2 = P::new(x.x + u2.x * d, x.y + u2.y * d);
            let bis = unit(P::new(u1.x + u2.x, u1.y + u2.y));
            let k = r / (theta / 2.0).sin();
            let c = P::new(x.x + bis.x * k, x.y + bis.y * k);
            let (s1, s2) = ((t1.y - c.y).atan2(t1.x - c.x), (t2.y - c.y).atan2(t2.x - c.x));
            let mut start = s1;
            let mut sweep = (s2 - s1).rem_euclid(TAU);
            if sweep > std::f64::consts::PI {
                start = s2;
                sweep = TAU - sweep;
            }
            (d, Geom::Arc { c, r, start, sweep })
        }
        Corner::Cut(d) => (d, Geom::Line { a: P::new(x.x + u1.x * d, x.y + u1.y * d), b: P::new(x.x + u2.x * d, x.y + u2.y * d) }),
    };
    if d > l1 + 1e-9 || d > l2 + 1e-9 {
        return Err("半径（距離）が大きすぎて線に収まりません");
    }
    let t1 = P::new(x.x + u1.x * d, x.y + u1.y * d);
    let t2 = P::new(x.x + u2.x * d, x.y + u2.y * d);
    let line1 = if x_first1 { (t1, far1) } else { (far1, t1) };
    let line2 = if x_first2 { (t2, far2) } else { (far2, t2) };
    Ok((line1, line2, extra))
}

/// p が、もう1本の線（p2-q2）の端と同じ点か（= 交点の側の端か）
fn is_corner(p: P, p2: P, q2: P) -> bool {
    p.dist(p2) < 1e-9 || p.dist(q2) < 1e-9
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(g: Geom) -> Shape {
        Shape { geom: g, weight: 0.25, layer: 0, class: 0, style: Style::default() }
    }

    #[test]
    fn offset_line_rect_circle_poly() {
        let l = shape(Geom::Line { a: P::new(0.0, 0.0), b: P::new(100.0, 0.0) });
        let o = offset(&l, 10.0, P::new(50.0, -30.0)).unwrap();
        let Geom::Line { a, .. } = o.geom else { panic!() };
        assert!((a.y + 10.0).abs() < 1e-9);
        let r = shape(Geom::Rect { a: P::new(0.0, 0.0), b: P::new(100.0, 50.0) });
        let o = offset(&r, 10.0, P::new(50.0, 25.0)).unwrap();
        assert!((o.bbox().w() - 80.0).abs() < 1e-9);
        let c = shape(Geom::Circle { c: P::new(0.0, 0.0), r: 50.0 });
        let Geom::Circle { r, .. } = offset(&c, 10.0, P::new(100.0, 0.0)).unwrap().geom else { panic!() };
        assert_eq!(r, 60.0);
        // 時計回りの正方形を外へ
        let sq = shape(Geom::Poly { pts: vec![P::new(0.0, 0.0), P::new(0.0, 100.0), P::new(100.0, 100.0), P::new(100.0, 0.0)], closed: true });
        let o = offset(&sq, 10.0, P::new(200.0, 50.0)).unwrap();
        let bb = o.bbox();
        assert!((bb.w() - 120.0).abs() < 1e-9 && (bb.min.x + 10.0).abs() < 1e-9, "{bb:?}");
        let o = offset(&sq, 10.0, P::new(50.0, 50.0)).unwrap();
        assert!((o.bbox().w() - 80.0).abs() < 1e-9);
    }

    #[test]
    fn trim_line_between_two_cutters() {
        let l = shape(Geom::Line { a: P::new(0.0, 0.0), b: P::new(100.0, 0.0) });
        let cutters = vec![Prim::Seg(P::new(30.0, -10.0), P::new(30.0, 10.0)), Prim::Seg(P::new(60.0, -10.0), P::new(60.0, 10.0))];
        let out = trim(&l, P::new(45.0, 1.0), &cutters).unwrap();
        assert_eq!(out.len(), 2);
        let out = trim(&l, P::new(80.0, 1.0), &cutters).unwrap();
        assert_eq!(out.len(), 1);
        let Geom::Line { b, .. } = out[0].geom else { panic!() };
        assert!((b.x - 60.0).abs() < 1e-9);
        assert!(trim(&l, P::new(45.0, 1.0), &[]).is_none());
    }

    #[test]
    fn trim_circle_and_rect() {
        let c = shape(Geom::Circle { c: P::new(0.0, 0.0), r: 50.0 });
        let cutters = vec![Prim::Seg(P::new(0.0, -100.0), P::new(0.0, 100.0))];
        let out = trim(&c, P::new(50.0, 0.0), &cutters).unwrap();
        let Geom::Arc { start, sweep, .. } = out[0].geom else { panic!() };
        // 右半分を消すと、残りは上(90°)から反時計回りに180°
        assert!((start - std::f64::consts::FRAC_PI_2).abs() < 1e-9 && (sweep - std::f64::consts::PI).abs() < 1e-9);
        // 四角形の右の辺を、縦の線2本で切った間だけ消す
        let r = shape(Geom::Rect { a: P::new(0.0, 0.0), b: P::new(100.0, 100.0) });
        let cutters = vec![Prim::Seg(P::new(-10.0, 30.0), P::new(110.0, 30.0)), Prim::Seg(P::new(-10.0, 70.0), P::new(110.0, 70.0))];
        let out = trim(&r, P::new(100.0, 50.0), &cutters).unwrap();
        assert_eq!(out.len(), 1);
        let Geom::Poly { pts, closed } = &out[0].geom else { panic!() };
        assert!(!closed);
        assert!(pts.first().unwrap().dist(P::new(100.0, 70.0)) < 1e-6 && pts.last().unwrap().dist(P::new(100.0, 30.0)) < 1e-6, "{pts:?}");
        assert_eq!(pts.len(), 6);
    }

    #[test]
    fn join_two_lines_to_corner() {
        let ((p1, q1), (p2, q2)) = join_lines(P::new(0.0, 0.0), P::new(80.0, 0.0), P::new(10.0, 0.0), P::new(100.0, 20.0), P::new(100.0, 90.0), P::new(100.0, 80.0)).unwrap();
        assert_eq!((p1, q1), (P::new(0.0, 0.0), P::new(100.0, 0.0)));
        assert_eq!((p2, q2), (P::new(100.0, 0.0), P::new(100.0, 90.0)));
        // 交点を越えて伸びている線は、クリックした側を残して切る
        let ((p1, q1), _) = join_lines(P::new(0.0, 0.0), P::new(150.0, 0.0), P::new(10.0, 0.0), P::new(100.0, -20.0), P::new(100.0, 90.0), P::new(100.0, 80.0)).unwrap();
        assert_eq!((p1, q1), (P::new(0.0, 0.0), P::new(100.0, 0.0)));
    }

    #[test]
    fn arc_intersections() {
        let pts = intersect(Prim::Seg(P::new(-100.0, 0.0), P::new(100.0, 0.0)), Prim::Arc { c: P::new(0.0, 0.0), r: 50.0, start: 0.0, sweep: std::f64::consts::PI });
        assert_eq!(pts.len(), 2);
        let pts = intersect(Prim::Arc { c: P::new(0.0, 0.0), r: 50.0, start: 0.0, sweep: TAU }, Prim::Arc { c: P::new(60.0, 0.0), r: 50.0, start: 0.0, sweep: TAU });
        assert_eq!(pts.len(), 2);
    }

    #[test]
    fn fillet_and_chamfer() {
        let (l1, l2, arc) = corner_lines(P::new(0.0, 0.0), P::new(100.0, 0.0), P::new(10.0, 0.0), P::new(100.0, 0.0), P::new(100.0, 100.0), P::new(100.0, 90.0), Corner::Round(20.0)).unwrap();
        assert!(l1.0.dist(P::new(0.0, 0.0)) < 1e-9 && l1.1.dist(P::new(80.0, 0.0)) < 1e-9, "{l1:?}");
        assert!(l2.0.dist(P::new(100.0, 20.0)) < 1e-9, "{l2:?}");
        let Geom::Arc { c, r, sweep, .. } = arc else { panic!() };
        assert!(c.dist(P::new(80.0, 20.0)) < 1e-9 && (r - 20.0).abs() < 1e-9 && (sweep - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        let (_, _, cut) = corner_lines(P::new(0.0, 0.0), P::new(90.0, 0.0), P::new(10.0, 0.0), P::new(100.0, 10.0), P::new(100.0, 100.0), P::new(100.0, 90.0), Corner::Cut(10.0)).unwrap();
        let Geom::Line { a, b } = cut else { panic!() };
        assert!(a.dist(P::new(90.0, 0.0)) < 1e-9 && b.dist(P::new(100.0, 10.0)) < 1e-9);
        assert!(corner_lines(P::new(0.0, 0.0), P::new(100.0, 0.0), P::new(10.0, 0.0), P::new(100.0, 0.0), P::new(100.0, 100.0), P::new(100.0, 90.0), Corner::Round(500.0)).is_err());
    }
}
