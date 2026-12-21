//! DXF の読み書き。
//! 書き出しは多くのCAD（Vectorworks、AutoCAD、Jw_cad など）が読める R12（AC1009）形式で、
//! 文字は Shift_JIS（ANSI_932）。寸法と引出線は線と文字にばらして書く。
//! 読み込みは R12 と新しい形式（UTF-8）の両方。ブロック（INSERT）と寸法はばらして読む。
//! DXF の画層は、Vectorworks と同じくクラスとして読む。

use crate::model::*;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

// ---------------- 色（AutoCAD の色番号 ACI） ----------------

const ACI: [(u8, [u8; 3]); 12] = [
    (7, [0, 0, 0]),
    (1, [255, 0, 0]),
    (2, [255, 255, 0]),
    (3, [0, 255, 0]),
    (4, [0, 255, 255]),
    (5, [0, 0, 255]),
    (6, [255, 0, 255]),
    (8, [128, 128, 128]),
    (9, [192, 192, 192]),
    (30, [255, 127, 0]),
    (34, [127, 63, 0]),
    (250, [51, 51, 51]),
];

fn aci_of(c: [u8; 3]) -> u8 {
    let d = |a: [u8; 3]| (0..3).map(|i| (a[i] as i32 - c[i] as i32).pow(2)).sum::<i32>();
    ACI.iter().min_by_key(|(_, rgb)| d(*rgb)).map_or(7, |(n, _)| *n)
}

fn rgb_of(n: i64) -> [u8; 3] {
    ACI.iter().find(|(k, _)| *k as i64 == n).map_or([0, 0, 0], |(_, rgb)| *rgb)
}

fn ltype_name(d: Dash) -> &'static str {
    match d {
        Dash::Solid => "CONTINUOUS",
        Dash::Dashed => "DASHED",
        Dash::Dotted => "DOT",
        Dash::Chain => "CENTER",
        Dash::Chain2 => "PHANTOM",
    }
}

fn dash_of(name: &str) -> Dash {
    let n = name.to_ascii_uppercase();
    if n.starts_with("DASHED") || n.starts_with("HIDDEN") {
        Dash::Dashed
    } else if n.starts_with("DOT") {
        Dash::Dotted
    } else if n.starts_with("CENTER") || n.starts_with("DASHDOT") {
        Dash::Chain
    } else if n.starts_with("PHANTOM") || n.starts_with("DIVIDE") {
        Dash::Chain2
    } else {
        Dash::Solid
    }
}

// ---------------- 書き出し ----------------

struct W {
    out: String,
}

impl W {
    fn g(&mut self, code: i32, v: impl std::fmt::Display) {
        self.out.push_str(&format!("{code:>3}\r\n{v}\r\n"));
    }
    fn f(&mut self, code: i32, v: f64) {
        // 小数は6桁まで（-0 は 0 に）
        let v = if v.abs() < 1e-9 { 0.0 } else { v };
        self.g(code, format!("{v:.6}"));
    }
    fn pt(&mut self, base: i32, p: P) {
        self.f(base, p.x);
        self.f(base + 10, p.y);
        self.f(base + 20, 0.0);
    }
    fn ent(&mut self, kind: &str, layer: &str, color: u8, lt: &str) {
        self.g(0, kind);
        self.g(8, layer);
        if lt != "CONTINUOUS" {
            self.g(6, lt);
        }
        self.g(62, color);
    }
    fn line(&mut self, layer: &str, color: u8, lt: &str, a: P, b: P) {
        self.ent("LINE", layer, color, lt);
        self.pt(10, a);
        self.pt(11, b);
    }
    fn poly(&mut self, layer: &str, color: u8, lt: &str, pts: &[P], closed: bool) {
        self.ent("POLYLINE", layer, color, lt);
        self.g(66, 1);
        self.pt(10, P::new(0.0, 0.0));
        self.g(70, if closed { 1 } else { 0 });
        for &p in pts {
            self.g(0, "VERTEX");
            self.g(8, layer);
            self.pt(10, p);
        }
        self.g(0, "SEQEND");
        self.g(8, layer);
    }
    /// 文字。top は左上。DXF は左下（文字の並ぶ線）で置く
    fn text(&mut self, layer: &str, color: u8, top: P, text: &str, h: f64, angle: f64) {
        for (i, line) in text.split('\n').enumerate() {
            if line.is_empty() {
                continue;
            }
            let down = h * (1.0 + LINE_GAP * i as f64);
            let base = rot(P::new(top.x, top.y - down), top, angle);
            self.ent("TEXT", layer, color, "CONTINUOUS");
            self.pt(10, base);
            self.f(40, h);
            self.g(1, line);
            if angle.abs() > 1e-12 {
                self.f(50, angle.to_degrees());
            }
        }
    }
    fn solid(&mut self, layer: &str, color: u8, q: [P; 4]) {
        // SOLID の点の順は 1,2,4,3 の「Z」の形
        self.ent("SOLID", layer, color, "CONTINUOUS");
        self.pt(10, q[0]);
        self.pt(11, q[1]);
        self.pt(12, q[3]);
        self.pt(13, q[2]);
    }
    fn arrow(&mut self, layer: &str, color: u8, tip: P, from: P, h: f64) {
        let l = tip.dist(from);
        if l < 1e-9 {
            return;
        }
        let (ux, uy) = ((from.x - tip.x) / l, (from.y - tip.y) / l);
        let (len, wid) = (h * 0.8, h * 0.22);
        let base = P::new(tip.x + ux * len, tip.y + uy * len);
        let a = P::new(base.x - uy * wid, base.y + ux * wid);
        let b = P::new(base.x + uy * wid, base.y - ux * wid);
        self.solid(layer, color, [tip, a, b, b]);
    }
}

/// 図面全体（デザインレイヤの図形）を DXF にする。画層名はデザインレイヤの名前
pub fn export(doc: &Doc) -> Vec<u8> {
    let mut w = W { out: String::new() };
    // ヘッダ
    w.g(0, "SECTION");
    w.g(2, "HEADER");
    w.g(9, "$ACADVER");
    w.g(1, "AC1009");
    w.g(9, "$DWGCODEPAGE");
    w.g(3, "ANSI_932");
    w.g(9, "$INSUNITS");
    w.g(70, 4);
    w.g(0, "ENDSEC");
    // 線種と画層
    w.g(0, "SECTION");
    w.g(2, "TABLES");
    w.g(0, "TABLE");
    w.g(2, "LTYPE");
    w.g(70, Dash::ALL.len());
    for d in Dash::ALL {
        let pat: Vec<f64> = d.pattern().iter().map(|v| v * doc.scale).collect();
        w.g(0, "LTYPE");
        w.g(2, ltype_name(d));
        w.g(70, 0);
        w.g(3, d.label());
        w.g(72, 65);
        w.g(73, pat.len());
        w.f(40, pat.iter().sum());
        for (i, v) in pat.iter().enumerate() {
            w.f(49, if i % 2 == 0 { *v } else { -*v });
        }
    }
    w.g(0, "ENDTAB");
    w.g(0, "TABLE");
    w.g(2, "LAYER");
    w.g(70, doc.layers.len());
    for l in &doc.layers {
        w.g(0, "LAYER");
        w.g(2, layer_name(&l.name));
        w.g(70, 0);
        w.g(62, 7);
        w.g(6, "CONTINUOUS");
    }
    w.g(0, "ENDTAB");
    w.g(0, "ENDSEC");
    // 図形
    w.g(0, "SECTION");
    w.g(2, "ENTITIES");
    // シンボルは中身の図形にばらして書き出す
    let flat: Vec<Shape> = doc.draw_order().into_iter().flat_map(|i| crate::symbol::flatten(std::slice::from_ref(&doc.shapes[i]))).collect();
    for s in &flat {
        let layer = layer_name(doc.layer_name(s.layer));
        let c = aci_of(s.style.color);
        let lt = ltype_name(s.style.dash);
        // 塗りつぶし（四角形と多角形は SOLID、円は細かい三角形）
        if s.style.fill == FillKind::Solid {
            if let Some(o) = s.outline() {
                let fc = aci_of(s.style.fill_color);
                for t in triangulate(&o) {
                    w.solid(&layer, fc, [o[t[0]], o[t[1]], o[t[2]], o[t[2]]]);
                }
            }
        } else if matches!(s.style.fill, FillKind::Hatch | FillKind::Cross) {
            if let Some(o) = s.outline() {
                let fc = aci_of(s.style.fill_color);
                let mut angles = vec![PI / 4.0];
                if s.style.fill == FillKind::Cross {
                    angles.push(-PI / 4.0);
                }
                for a in angles {
                    for (p, q) in hatch_lines(&o, a, HATCH_GAP * doc.scale, 20000) {
                        w.line(&layer, fc, "CONTINUOUS", p, q);
                    }
                }
            }
        }
        match &s.geom {
            Geom::Line { a, b } => w.line(&layer, c, lt, *a, *b),
            Geom::Rect { a, b } => w.poly(&layer, c, lt, &rect_corners(*a, *b), true),
            Geom::Poly { pts, closed } => w.poly(&layer, c, lt, pts, *closed),
            Geom::Circle { c: ctr, r } => {
                w.ent("CIRCLE", &layer, c, lt);
                w.pt(10, *ctr);
                w.f(40, *r);
            }
            Geom::Arc { c: ctr, r, start, sweep } => {
                w.ent("ARC", &layer, c, lt);
                w.pt(10, *ctr);
                w.f(40, *r);
                w.f(50, start.to_degrees().rem_euclid(360.0));
                w.f(51, (start + sweep).to_degrees().rem_euclid(360.0));
            }
            Geom::Text { p, text, h, angle } => w.text(&layer, c, *p, text, *h, *angle),
            Geom::Dim { a, b, p, dir, h } => {
                let d = dim_parts(*a, *b, *p, *dir, *h);
                w.line(&layer, c, "CONTINUOUS", d.d1, d.d2);
                w.line(&layer, c, "CONTINUOUS", d.ext[0].0, d.ext[0].1);
                w.line(&layer, c, "CONTINUOUS", d.ext[1].0, d.ext[1].1);
                w.arrow(&layer, c, d.d1, d.d2, *h);
                w.arrow(&layer, c, d.d2, d.d1, *h);
                let label = dim_label(d.value);
                let half = text_width(&label, *h) / 2.0;
                // text_at は数字の下の真ん中。回した向きで左上を求める
                let top = rot(P::new(d.text_at.x - half, d.text_at.y + h), d.text_at, d.text_angle);
                w.text(&layer, c, top, &label, *h, d.text_angle);
            }
            Geom::Leader { a, b, text, h } => {
                let (e, tl) = leader_parts(*a, *b, text, *h);
                w.line(&layer, c, "CONTINUOUS", *a, *b);
                w.line(&layer, c, "CONTINUOUS", *b, e);
                w.arrow(&layer, c, *a, *b, *h);
                w.text(&layer, c, tl, text, *h, 0.0);
            }
            Geom::Symbol { .. } | Geom::Wall { .. } | Geom::Opening { .. } => {} // flatten でばらしてある
        }
    }
    w.g(0, "ENDSEC");
    w.g(0, "EOF");
    let (bytes, _, _) = encoding_rs::SHIFT_JIS.encode(&w.out);
    bytes.into_owned()
}

/// 画層名に使えない文字を置き換える
fn layer_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if "<>/\\\":;?*|=,`".contains(c) { '_' } else { c }).collect();
    if t.trim().is_empty() { "0".into() } else { t }
}

// ---------------- 読み込み ----------------

pub struct Imported {
    /// 図形と、その画層名（クラスにする）
    pub shapes: Vec<(Shape, String)>,
    /// 読めなかった図形の種類と数
    pub skipped: Vec<(String, usize)>,
}

/// 1つの図形の組（グループコードと値）
type Ent = Vec<(i32, String)>;

fn decode(bytes: &[u8]) -> String {
    // 新しい形式（AC1021 以降）は UTF-8。古い形式で日本語なら Shift_JIS
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4000)]).to_string();
    let newer = head.find("$ACADVER").and_then(|i| head[i..].split_whitespace().nth(2)).is_some_and(|v| v >= "AC1021");
    if newer {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::SHIFT_JIS.decode(bytes).0.into_owned(),
    }
}

/// DXF の文字の書き方（\U+30A2 や %%c など）をふつうの文字に直す
fn clean_text(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' && matches!(it.peek(), Some('U') | Some('u')) {
            let rest: String = it.clone().take(6).collect();
            if rest.len() == 6 && rest[1..2] == *"+" {
                if let Some(ch) = u32::from_str_radix(&rest[2..6], 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                    for _ in 0..6 {
                        it.next();
                    }
                    continue;
                }
            }
        }
        out.push(c);
    }
    out.replace("%%c", "φ").replace("%%C", "φ").replace("%%d", "°").replace("%%D", "°").replace("%%p", "±").replace("%%P", "±")
}

/// MTEXT の書式（\P は改行、{\fArial;...} などは消す）
fn clean_mtext(s: &str) -> String {
    let s = s.replace("\\P", "\n").replace("\\p", "\n");
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' => {}
            '\\' => match chars.peek().copied() {
                Some('\\') | Some('{') | Some('}') => out.push(chars.next().unwrap()),
                Some('U') | Some('u') => {
                    out.push('\\');
                }
                Some(_) => {
                    // \f...; \H...; などの書式は ; まで飛ばす。1文字だけの書式（\L など）はその文字を飛ばす
                    let code = chars.next().unwrap();
                    if "fFHhCcTtQqWwAaSs".contains(code) {
                        for d in chars.by_ref() {
                            if d == ';' {
                                break;
                            }
                        }
                    }
                }
                None => {}
            },
            _ => out.push(c),
        }
    }
    clean_text(&out)
}

fn pairs(text: &str) -> Vec<(i32, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut v = Vec::with_capacity(lines.len() / 2);
    let mut i = 0;
    while i + 1 < lines.len() {
        if let Ok(code) = lines[i].trim().parse::<i32>() {
            v.push((code, lines[i + 1].trim_end_matches('\r').trim_start().to_owned()));
            i += 2;
        } else {
            i += 1;
        }
    }
    v
}

fn get(e: &Ent, code: i32) -> Option<&str> {
    e.iter().find(|(c, _)| *c == code).map(|(_, v)| v.as_str())
}
fn num(e: &Ent, code: i32) -> f64 {
    get(e, code).and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
}
fn num_or(e: &Ent, code: i32, d: f64) -> f64 {
    get(e, code).and_then(|v| v.trim().parse().ok()).unwrap_or(d)
}
fn pt(e: &Ent, base: i32) -> P {
    P::new(num(e, base), num(e, base + 10))
}

/// 図形を写す決まり（ブロックの挿入）: 拡大 → 回転 → 移動
#[derive(Clone, Copy)]
struct Tf {
    sx: f64,
    sy: f64,
    rot: f64,
    dx: f64,
    dy: f64,
}

impl Tf {
    const ID: Tf = Tf { sx: 1.0, sy: 1.0, rot: 0.0, dx: 0.0, dy: 0.0 };
    fn apply(&self, p: P) -> P {
        let q = rot(P::new(p.x * self.sx, p.y * self.sy), P::new(0.0, 0.0), self.rot);
        P::new(q.x + self.dx, q.y + self.dy)
    }
    /// self のあとに outer を当てる
    fn then(&self, outer: &Tf) -> Tf {
        // 近似: 拡大は掛け算、回転は足し算、移動は外側で写す（ブロックの中のずれ）
        let o = outer.apply(P::new(self.dx, self.dy));
        Tf { sx: self.sx * outer.sx, sy: self.sy * outer.sy, rot: self.rot + outer.rot, dx: o.x, dy: o.y }
    }
    fn k(&self) -> f64 {
        (self.sx.abs() * self.sy.abs()).sqrt()
    }
    fn mirrored(&self) -> bool {
        self.sx * self.sy < 0.0
    }
}

struct Reader {
    blocks: HashMap<String, (P, Vec<Ent>)>,
    layer_color: HashMap<String, i64>,
    layer_ltype: HashMap<String, String>,
    unit: f64,
    out: Vec<(Shape, String)>,
    skipped: HashMap<String, usize>,
}

impl Reader {
    fn style(&self, e: &Ent, layer: &str) -> Style {
        let mut st = Style::default();
        let c = get(e, 62).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(256);
        let c = if c == 256 || c == 0 { *self.layer_color.get(layer).unwrap_or(&7) } else { c };
        st.color = rgb_of(c.abs());
        let lt = get(e, 6).map(|s| s.to_owned()).unwrap_or_else(|| "BYLAYER".into());
        let lt = if lt.eq_ignore_ascii_case("BYLAYER") || lt.eq_ignore_ascii_case("BYBLOCK") { self.layer_ltype.get(layer).cloned().unwrap_or_default() } else { lt };
        st.dash = dash_of(&lt);
        st
    }

    fn push(&mut self, geom: Geom, st: Style, layer: &str) {
        self.out.push((Shape { geom, weight: 0.18, layer: 0, class: 0, style: st }, layer.to_owned()));
    }

    fn entity(&mut self, kind: &str, e: &Ent, sub: &[Ent], tf: Tf, parent_layer: &str, depth: usize) {
        let mut layer = get(e, 8).unwrap_or("0").to_owned();
        if layer == "0" && !parent_layer.is_empty() {
            layer = parent_layer.to_owned(); // ブロックの中の「0」画層は挿入した側の画層
        }
        let st = self.style(e, &layer);
        let u = self.unit;
        let map = |p: P| {
            let q = tf.apply(p);
            P::new(q.x * u, q.y * u)
        };
        let k = tf.k() * u;
        match kind {
            "LINE" => self.push(Geom::Line { a: map(pt(e, 10)), b: map(pt(e, 11)) }, st, &layer),
            "CIRCLE" => self.push(Geom::Circle { c: map(pt(e, 10)), r: num(e, 40) * k }, st, &layer),
            "ARC" => {
                let (mut s0, mut s1) = (num(e, 50).to_radians() + tf.rot, num(e, 51).to_radians() + tf.rot);
                if tf.mirrored() {
                    (s0, s1) = (PI - s1, PI - s0);
                }
                let sweep = (s1 - s0).rem_euclid(TAU);
                let sweep = if sweep < 1e-9 { TAU } else { sweep };
                self.push(Geom::Arc { c: map(pt(e, 10)), r: num(e, 40) * k, start: s0, sweep }, st, &layer);
            }
            "LWPOLYLINE" => {
                let xs: Vec<f64> = e.iter().filter(|(c, _)| *c == 10).filter_map(|(_, v)| v.trim().parse().ok()).collect();
                let ys: Vec<f64> = e.iter().filter(|(c, _)| *c == 20).filter_map(|(_, v)| v.trim().parse().ok()).collect();
                let pts: Vec<P> = xs.iter().zip(ys.iter()).map(|(&x, &y)| map(P::new(x, y))).collect();
                let closed = (num(e, 70) as i64) & 1 == 1;
                if pts.len() >= 2 {
                    self.push(Geom::Poly { pts, closed }, st, &layer);
                }
            }
            "POLYLINE" => {
                let pts: Vec<P> = sub.iter().map(|v| map(pt(v, 10))).collect();
                let closed = (num(e, 70) as i64) & 1 == 1;
                if pts.len() >= 2 {
                    self.push(Geom::Poly { pts, closed }, st, &layer);
                }
            }
            "TEXT" | "MTEXT" | "ATTRIB" => {
                let raw: String = if kind == "MTEXT" {
                    // 長い MTEXT は 3 に分かれて、最後が 1
                    let mut t: String = e.iter().filter(|(c, _)| *c == 3).map(|(_, v)| v.as_str()).collect();
                    t.push_str(get(e, 1).unwrap_or(""));
                    clean_mtext(&t)
                } else {
                    clean_text(get(e, 1).unwrap_or(""))
                };
                if raw.trim().is_empty() {
                    return;
                }
                let h = num_or(e, 40, 2.5) * k;
                let ang = if kind == "MTEXT" {
                    match (get(e, 11), get(e, 50)) {
                        (Some(_), _) => num(e, 21).atan2(num(e, 11)),
                        (None, Some(_)) => num(e, 50).to_radians(),
                        _ => 0.0,
                    }
                } else {
                    num(e, 50).to_radians()
                } + tf.rot;
                let ins = map(pt(e, 10));
                // TEXT は左下、MTEXT は左上（多くの場合）で置かれている
                let top = if kind == "MTEXT" { ins } else { rot(P::new(ins.x, ins.y + h), ins, ang) };
                self.push(Geom::Text { p: top, text: raw, h, angle: ang }, st, &layer);
            }
            "SOLID" | "TRACE" => {
                let (a, b, c, d) = (map(pt(e, 10)), map(pt(e, 11)), map(pt(e, 12)), map(pt(e, 13)));
                let mut pts = vec![a, b, d, c];
                pts.dedup_by(|x, y| x.dist(*y) < 1e-9);
                if pts.len() >= 3 {
                    let st = Style { fill: FillKind::Solid, fill_color: st.color, ..st };
                    self.push(Geom::Poly { pts, closed: true }, st, &layer);
                }
            }
            "INSERT" | "DIMENSION" => {
                let Some(name) = get(e, 2).map(|s| s.to_owned()) else { return };
                let Some((base, ents)) = self.blocks.get(&name).cloned() else {
                    *self.skipped.entry(kind.to_owned()).or_default() += 1;
                    return;
                };
                if depth > 8 {
                    return;
                }
                let inner = if kind == "DIMENSION" {
                    // 寸法のブロックは、もう図面の位置で描かれている
                    Tf { sx: 1.0, sy: 1.0, rot: 0.0, dx: -base.x, dy: -base.y }
                } else {
                    let ins = pt(e, 10);
                    let (sx, sy) = (num_or(e, 41, 1.0), num_or(e, 42, 1.0));
                    let r = num(e, 50).to_radians();
                    let off = rot(P::new(-base.x * sx, -base.y * sy), P::new(0.0, 0.0), r);
                    Tf { sx, sy, rot: r, dx: ins.x + off.x, dy: ins.y + off.y }
                };
                let tf2 = inner.then(&tf);
                self.walk(&ents, tf2, &layer, depth + 1);
            }
            "HATCH" => {
                let solid = num(e, 70) as i64 == 1;
                let fill = if solid { FillKind::Solid } else { FillKind::Hatch };
                for path in hatch_paths(e) {
                    let pts: Vec<P> = path.into_iter().map(map).collect();
                    if pts.len() >= 3 {
                        // 塗りだけの図形にする（線は見えないよう塗りと同じ色）
                        let st = Style { fill, fill_color: st.color, ..st };
                        self.push(Geom::Poly { pts, closed: true }, st, &layer);
                    }
                }
            }
            "POINT" | "VIEWPORT" | "ATTDEF" | "SEQEND" | "VERTEX" => {}
            other => *self.skipped.entry(other.to_owned()).or_default() += 1,
        }
    }

    /// 図形の並びを順に読む（POLYLINE は続く VERTEX をまとめる）
    fn walk(&mut self, ents: &[Ent], tf: Tf, parent_layer: &str, depth: usize) {
        let mut i = 0;
        while i < ents.len() {
            let e = &ents[i];
            let kind = e.first().map(|(_, v)| v.clone()).unwrap_or_default();
            if kind == "POLYLINE" {
                let mut j = i + 1;
                while j < ents.len() && ents[j].first().is_some_and(|(_, v)| v == "VERTEX") {
                    j += 1;
                }
                let verts: Vec<Ent> = ents[i + 1..j].to_vec();
                self.entity("POLYLINE", e, &verts, tf, parent_layer, depth);
                i = j + 1; // SEQEND
                continue;
            }
            if kind == "INSERT" {
                // 属性（ATTRIB）は INSERT のあとに続く。文字として読む
                let mut j = i + 1;
                while j < ents.len() && ents[j].first().is_some_and(|(_, v)| v == "ATTRIB") {
                    self.entity("ATTRIB", &ents[j], &[], tf, parent_layer, depth);
                    j += 1;
                }
                self.entity("INSERT", e, &[], tf, parent_layer, depth);
                i = if j < ents.len() && ents[j].first().is_some_and(|(_, v)| v == "SEQEND") { j + 1 } else { j };
                continue;
            }
            self.entity(&kind, e, &[], tf, parent_layer, depth);
            i += 1;
        }
    }
}

/// HATCH の境界（折れ線の境界と、線・円弧でできた境界）を点の並びにする
fn hatch_paths(e: &Ent) -> Vec<Vec<P>> {
    let mut out = Vec::new();
    let Some(start) = e.iter().position(|(c, _)| *c == 91) else { return out };
    let items = &e[start + 1..];
    let f = |k: usize| items.get(k).and_then(|(_, v)| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
    let mut k = 0;
    while k < items.len() {
        let (c, v) = &items[k];
        if *c == 97 || *c == 75 {
            // 境界の終わり（このあとは模様の設定）
            if *c == 75 {
                break;
            }
            k += 1;
            continue;
        }
        if *c != 92 {
            k += 1;
            continue;
        }
        let flag: i64 = v.trim().parse().unwrap_or(0);
        k += 1;
        let mut pts = Vec::new();
        if flag & 2 != 0 {
            // 折れ線の境界: 72 ふくらみの有無, 73 閉じる, 93 点の数, 10/20(/42)
            while k < items.len() && items[k].0 != 93 {
                k += 1;
            }
            let n = f(k) as usize;
            k += 1;
            while pts.len() < n && k < items.len() {
                if items[k].0 == 10 {
                    let x = f(k);
                    let y = if items.get(k + 1).is_some_and(|i| i.0 == 20) { f(k + 1) } else { 0.0 };
                    pts.push(P::new(x, y));
                    k += 2;
                } else {
                    k += 1;
                }
            }
        } else {
            // 線と円弧の境界: 93 辺の数、それぞれ 72 種類
            while k < items.len() && items[k].0 != 93 {
                k += 1;
            }
            let n = f(k) as usize;
            k += 1;
            let mut done = 0;
            while done < n && k < items.len() {
                if items[k].0 != 72 {
                    k += 1;
                    continue;
                }
                let kind = f(k) as i64;
                k += 1;
                let mut vals: HashMap<i32, f64> = HashMap::new();
                while k < items.len() && ![72, 92, 97, 75].contains(&items[k].0) {
                    vals.entry(items[k].0).or_insert(f(k));
                    k += 1;
                }
                let g = |c: i32| *vals.get(&c).unwrap_or(&0.0);
                match kind {
                    1 => pts.push(P::new(g(10), g(20))),
                    2 => {
                        let (c, r) = (P::new(g(10), g(20)), g(40));
                        let (mut a0, mut a1) = (g(50).to_radians(), g(51).to_radians());
                        if g(73) == 0.0 {
                            (a0, a1) = (-a0, -a1); // 時計回り
                        }
                        let sweep = a1 - a0;
                        let n = ((sweep.abs() / TAU) * 64.0).ceil().max(4.0) as usize;
                        pts.extend(arc_points(c, r, a0, sweep, n).into_iter().take(n));
                    }
                    _ => {}
                }
                done += 1;
            }
        }
        pts.dedup_by(|a, b| a.dist(*b) < 1e-9);
        if pts.len() >= 3 {
            out.push(pts);
        }
    }
    out
}

/// 組の並びを、0 で始まる図形ごとに分ける
fn split(ps: &[(i32, String)]) -> Vec<Ent> {
    let mut v: Vec<Ent> = Vec::new();
    for (c, val) in ps {
        if *c == 0 {
            v.push(vec![(0, val.clone())]);
        } else if let Some(last) = v.last_mut() {
            last.push((*c, val.clone()));
        }
    }
    v
}

pub fn import(bytes: &[u8]) -> Result<Imported, String> {
    let text = decode(bytes);
    let ps = pairs(&text);
    if !ps.iter().any(|(c, v)| *c == 0 && v == "SECTION") {
        return Err("DXF のファイルではないようです（バイナリ形式の DXF には未対応）".into());
    }
    // セクションごとに分ける
    let mut sections: HashMap<String, Vec<(i32, String)>> = HashMap::new();
    let mut i = 0;
    while i < ps.len() {
        if ps[i].0 == 0 && ps[i].1 == "SECTION" && i + 1 < ps.len() && ps[i + 1].0 == 2 {
            let name = ps[i + 1].1.clone();
            let mut j = i + 2;
            while j < ps.len() && !(ps[j].0 == 0 && ps[j].1 == "ENDSEC") {
                j += 1;
            }
            sections.insert(name, ps[i + 2..j].to_vec());
            i = j + 1;
        } else {
            i += 1;
        }
    }
    let mut r = Reader { blocks: HashMap::new(), layer_color: HashMap::new(), layer_ltype: HashMap::new(), unit: 1.0, out: vec![], skipped: HashMap::new() };
    // 単位
    if let Some(h) = sections.get("HEADER") {
        if let Some(k) = h.iter().position(|(c, v)| *c == 9 && v == "$INSUNITS") {
            if let Some((_, v)) = h.get(k + 1) {
                r.unit = match v.trim() {
                    "1" => 25.4,
                    "2" => 304.8,
                    "5" => 10.0,
                    "6" => 1000.0,
                    _ => 1.0,
                };
            }
        }
    }
    // 画層の色と線種
    if let Some(t) = sections.get("TABLES") {
        for e in split(t) {
            if e[0].1 == "LAYER" {
                if let Some(name) = get(&e, 2) {
                    r.layer_color.insert(name.to_owned(), get(&e, 62).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(7).abs());
                    r.layer_ltype.insert(name.to_owned(), get(&e, 6).unwrap_or("CONTINUOUS").to_owned());
                }
            }
        }
    }
    // ブロック
    if let Some(b) = sections.get("BLOCKS") {
        let ents = split(b);
        let mut k = 0;
        while k < ents.len() {
            if ents[k][0].1 == "BLOCK" {
                let name = get(&ents[k], 2).unwrap_or("").to_owned();
                let base = pt(&ents[k], 10);
                let mut j = k + 1;
                while j < ents.len() && ents[j][0].1 != "ENDBLK" {
                    j += 1;
                }
                r.blocks.insert(name, (base, ents[k + 1..j].to_vec()));
                k = j + 1;
            } else {
                k += 1;
            }
        }
    }
    let ents = split(sections.get("ENTITIES").map(|v| v.as_slice()).unwrap_or(&[]));
    r.walk(&ents, Tf::ID, "", 0);
    let mut skipped: Vec<(String, usize)> = r.skipped.into_iter().collect();
    skipped.sort();
    Ok(Imported { shapes: r.out, skipped })
}

impl Doc {
    /// 読み込んだ図形を、新しいデザインレイヤに入れる。DXF の画層はクラスにする（同じ名前があればそれを使う）
    pub fn add_imported(&mut self, imp: Imported, layer_name: &str) -> (u32, usize) {
        let lid = self.new_layer_id();
        let mut name = layer_name.to_owned();
        let mut n = 2;
        while self.layers.iter().any(|l| l.name == name) {
            name = format!("{layer_name} ({n})");
            n += 1;
        }
        self.layers.push(Layer { id: lid, name, vis: Vis::Show });
        let count = imp.shapes.len();
        for (mut s, cls) in imp.shapes {
            let cname = if cls == "0" { "一般".to_owned() } else { cls };
            let cid = match self.classes.iter().find(|c| c.name == cname) {
                Some(c) => c.id,
                None => {
                    let id = self.new_class_id();
                    self.classes.push(Class { id, name: cname, vis: Vis::Show });
                    id
                }
            };
            s.layer = lid;
            s.class = cid;
            self.shapes.push(s);
        }
        (lid, count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let doc = Doc::sample();
        let bytes = export(&doc);
        assert!(bytes.starts_with(b"  0\r\nSECTION"));
        let _ = std::fs::write(std::env::temp_dir().join("powerknot_sample.dxf"), &bytes);
        let imp = import(&bytes).unwrap();
        // 四角形3つ、直線1つ、文字（寸法の数字2つ＋1F平面図）などが戻る
        let texts: Vec<String> = imp.shapes.iter().filter_map(|(s, _)| if let Geom::Text { text, .. } = &s.geom { Some(text.clone()) } else { None }).collect();
        assert!(texts.contains(&"1F 平面図".to_owned()), "{texts:?}");
        assert!(texts.contains(&"7,280".to_owned()));
        let polys = imp.shapes.iter().filter(|(s, _)| matches!(s.geom, Geom::Poly { closed: true, .. }) && s.style.fill == FillKind::None).count();
        assert!(polys >= 3);
        // 線種と画層名
        assert!(imp.shapes.iter().any(|(s, l)| s.style.dash == Dash::Chain2 && l == "敷地"));
        // 図面に足す
        let mut d2 = Doc::default();
        let (_, n) = d2.add_imported(imp, "読み込み");
        assert_eq!(d2.shapes.len(), n);
        assert!(d2.classes.iter().any(|c| c.name == "1F 平面"));
    }

    #[test]
    fn reads_newer_dxf_with_blocks() {
        // AutoCAD 2018 形式（UTF-8）、LWPOLYLINE、MTEXT、ブロックの挿入（2倍・90度）
        let s = "  0\nSECTION\n  2\nHEADER\n  9\n$ACADVER\n  1\nAC1032\n  9\n$INSUNITS\n 70\n4\n  0\nENDSEC\n\
  0\nSECTION\n  2\nBLOCKS\n  0\nBLOCK\n  8\n0\n  2\nDOOR\n 10\n0\n 20\n0\n  0\nLINE\n  8\n0\n 10\n0\n 20\n0\n 11\n100\n 21\n0\n  0\nENDBLK\n  0\nENDSEC\n\
  0\nSECTION\n  2\nENTITIES\n  0\nLWPOLYLINE\n  8\n壁\n 90\n4\n 70\n1\n 10\n0\n 20\n0\n 10\n1000\n 20\n0\n 10\n1000\n 20\n500\n 10\n0\n 20\n500\n\
  0\nMTEXT\n  8\n文字\n 10\n0\n 20\n0\n 40\n250\n  1\n{\\fArial;居間}\\P\\U+30AD\\U+30C3\\U+30C1\\U+30F3\n\
  0\nINSERT\n  8\n建具\n  2\nDOOR\n 10\n500\n 20\n500\n 41\n2\n 42\n2\n 50\n90\n  0\nENDSEC\n  0\nEOF\n";
        let imp = import(s.as_bytes()).unwrap();
        assert_eq!(imp.shapes.len(), 3);
        let Geom::Text { text, .. } = &imp.shapes[1].0.geom else { panic!() };
        assert_eq!(text, "居間\nキッチン");
        let Geom::Line { a, b } = imp.shapes[2].0.geom else { panic!() };
        assert!(a.dist(P::new(500.0, 500.0)) < 1e-9 && b.dist(P::new(500.0, 700.0)) < 1e-9, "{a:?} {b:?}");
        assert_eq!(imp.shapes[2].1, "建具");
    }

    /// PK_DXF に DXF ファイルのパスを入れると、読んだ結果を表示する（手で確かめる用）
    #[test]
    fn read_file_from_env() {
        let Ok(path) = std::env::var("PK_DXF") else { return };
        let imp = import(&std::fs::read(path).unwrap()).unwrap();
        for (s, l) in &imp.shapes {
            println!("{l}: {} {:?}", s.kind_name(), s.geom);
        }
        println!("skipped {:?}", imp.skipped);
    }
}
