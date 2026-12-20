//! 図形データと計算（画面とは切り離した土台）。
//! 座標の単位は mm、Y は上向きがプラス。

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
    Rect { a: P, b: P }, // 対角の2点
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
}

impl Shape {
    pub fn kind_name(&self) -> &'static str {
        match self.geom {
            Geom::Line { .. } => "直線",
            Geom::Rect { .. } => "四角形",
        }
    }

    pub fn points_mut(&mut self) -> [&mut P; 2] {
        match &mut self.geom {
            Geom::Line { a, b } | Geom::Rect { a, b } => [a, b],
        }
    }

    pub fn bbox(&self) -> BBox {
        let (a, b) = match self.geom {
            Geom::Line { a, b } | Geom::Rect { a, b } => (a, b),
        };
        BBox::from_points(a, b)
    }

    /// 描くための線分の一覧
    pub fn segments(&self) -> Vec<(P, P)> {
        match self.geom {
            Geom::Line { a, b } => vec![(a, b)],
            Geom::Rect { a, b } => {
                let c = rect_corners(a, b);
                vec![(c[0], c[1]), (c[1], c[2]), (c[2], c[3]), (c[3], c[0])]
            }
        }
    }

    /// 吸い付く点（端点、中点）
    pub fn snap_points(&self) -> Vec<(P, SnapKind)> {
        let mut v = Vec::new();
        match self.geom {
            Geom::Line { a, b } => {
                v.push((a, SnapKind::End));
                v.push((b, SnapKind::End));
                v.push((a.mid(b), SnapKind::Mid));
            }
            Geom::Rect { a, b } => {
                let c = rect_corners(a, b);
                for i in 0..4 {
                    v.push((c[i], SnapKind::End));
                    v.push((c[i].mid(c[(i + 1) % 4]), SnapKind::Mid));
                }
            }
        }
        v
    }

    pub fn translate(&mut self, dx: f64, dy: f64) {
        for p in self.points_mut() {
            p.x += dx;
            p.y += dy;
        }
    }

    /// 基準点 `r` を固定して、幅と高さを変える
    pub fn resize(&mut self, new_w: f64, new_h: f64, r: RefPoint) {
        let bb = self.bbox();
        let anchor = bb.ref_point(r);
        let sx = if bb.w() > 1e-9 { new_w / bb.w() } else { 1.0 };
        let sy = if bb.h() > 1e-9 { new_h / bb.h() } else { 1.0 };
        for p in self.points_mut() {
            p.x = anchor.x + (p.x - anchor.x) * sx;
            p.y = anchor.y + (p.y - anchor.y) * sy;
        }
    }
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
    Grid,
}

impl SnapKind {
    pub fn label(self) -> &'static str {
        match self {
            SnapKind::End => "端点",
            SnapKind::Mid => "中点",
            SnapKind::Grid => "グリッド",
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
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-12 {
        return p.dist(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    p.dist(P::new(a.x + t * dx, a.y + t * dy))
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
}

impl Default for Doc {
    fn default() -> Self {
        Doc {
            shapes: vec![],
            layers: vec![Layer { id: 0, name: "デザインレイヤ-1".into(), vis: Vis::Show }],
            classes: vec![Class { id: 0, name: "一般".into(), vis: Vis::Show }],
            active_layer: 0,
            active_class: 0,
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
        let f = FileV1 { format: "PowerKnot".into(), version: 2, doc: self.clone() };
        serde_json::to_string_pretty(&f).expect("serialize")
    }

    pub fn from_file_str(s: &str) -> Result<Doc, String> {
        let f: FileV1 = serde_json::from_str(s).map_err(|e| format!("ファイルを読めませんでした: {e}"))?;
        if f.format != "PowerKnot" {
            return Err("PowerKnot のファイルではありません".into());
        }
        if f.version > 2 {
            return Err(format!("新しい版（{}）のファイルです。アプリを更新してください", f.version));
        }
        let mut d = f.doc;
        d.normalize();
        Ok(d)
    }

    pub fn sample() -> Self {
        let s = |g, weight, layer, class| Shape { geom: g, weight, layer, class };
        Doc {
            shapes: vec![
                s(Geom::Rect { a: P::new(-2000.0, -2000.0), b: P::new(9280.0, 6550.0) }, 0.18, 1, 0),
                s(Geom::Rect { a: P::new(0.0, 0.0), b: P::new(7280.0, 4550.0) }, 0.35, 0, 1),
                s(Geom::Line { a: P::new(3640.0, 0.0), b: P::new(3640.0, 2730.0) }, 0.35, 0, 1),
                s(Geom::Rect { a: P::new(600.0, 600.0), b: P::new(1600.0, 2600.0) }, 0.18, 0, 2),
            ],
            layers: vec![
                Layer { id: 1, name: "敷地".into(), vis: Vis::Gray },
                Layer { id: 0, name: "1F 平面".into(), vis: Vis::Show },
            ],
            classes: vec![
                Class { id: 0, name: "一般".into(), vis: Vis::Show },
                Class { id: 1, name: "壁".into(), vis: Vis::Show },
                Class { id: 2, name: "家具".into(), vis: Vis::Show },
            ],
            active_layer: 0,
            active_class: 1,
        }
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

    /// 一番近い図形（距離 tol mm 以内）
    pub fn hit(&self, p: P, tol: f64) -> Option<usize> {
        let mut best: Option<(usize, f64)> = None;
        for (i, s) in self.shapes.iter().enumerate() {
            if !self.editable(i) {
                continue;
            }
            for (a, b) in s.segments() {
                let d = dist_to_segment(p, a, b);
                if d <= tol && best.map_or(true, |(_, bd)| d < bd) {
                    best = Some((i, d));
                }
            }
        }
        best.map(|(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_keeps_reference_point() {
        let mut s = Shape { geom: Geom::Rect { a: P::new(0.0, 0.0), b: P::new(100.0, 50.0) }, weight: 0.25, layer: 0, class: 0 };
        let r = RefPoint { row: 0, col: 2 }; // 右上
        let before = s.bbox().ref_point(r);
        s.resize(200.0, 80.0, r);
        let bb = s.bbox();
        assert!((bb.w() - 200.0).abs() < 1e-9 && (bb.h() - 80.0).abs() < 1e-9);
        assert!(bb.ref_point(r).dist(before) < 1e-9);
    }

    #[test]
    fn rect_has_8_snap_points() {
        let s = Shape { geom: Geom::Rect { a: P::new(0.0, 0.0), b: P::new(10.0, 10.0) }, weight: 0.25, layer: 0, class: 0 };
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
        let line = |ax, ay, bx, by| Shape { geom: Geom::Line { a: P::new(ax, ay), b: P::new(bx, by) }, weight: 0.25, layer: 0, class: 0 };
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
    fn hit_line() {
        let d = Doc { shapes: vec![Shape { geom: Geom::Line { a: P::new(0.0, 0.0), b: P::new(100.0, 0.0) }, weight: 0.25, layer: 0, class: 0 }], ..Default::default() };
        assert_eq!(d.hit(P::new(50.0, 3.0), 5.0), Some(0));
        assert_eq!(d.hit(P::new(50.0, 30.0), 5.0), None);
    }
}
