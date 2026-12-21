//! シートレイヤ（印刷する用紙）とビューポート（デザインレイヤの一部を縮尺つきで用紙に貼る枠）。
//! 用紙の座標は mm、左下が原点、Y は上向きがプラス。

use crate::model::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Paper {
    A4,
    #[default]
    A3,
    A2,
    A1,
}

impl Paper {
    pub const ALL: [Paper; 4] = [Paper::A4, Paper::A3, Paper::A2, Paper::A1];
    pub fn label(self) -> &'static str {
        match self {
            Paper::A4 => "A4",
            Paper::A3 => "A3",
            Paper::A2 => "A2",
            Paper::A1 => "A1",
        }
    }
    /// 幅と高さ（mm）
    pub fn size(self, landscape: bool) -> (f64, f64) {
        let (w, h) = match self {
            Paper::A4 => (297.0, 210.0),
            Paper::A3 => (420.0, 297.0),
            Paper::A2 => (594.0, 420.0),
            Paper::A1 => (841.0, 594.0),
        };
        if landscape { (w, h) } else { (h, w) }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Sheet {
    pub id: u32,
    /// 図番（A-01 など）
    pub number: String,
    /// 図面名（平面図 など）
    pub title: String,
    pub paper: Paper,
    pub landscape: bool,
    /// 図枠を描くか
    pub frame: bool,
    pub viewports: Vec<Viewport>,
}

impl Default for Sheet {
    fn default() -> Self {
        Sheet { id: 0, number: "A-01".into(), title: "平面図".into(), paper: Paper::A3, landscape: true, frame: true, viewports: vec![] }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Viewport {
    pub id: u32,
    pub name: String,
    /// 用紙の上の枠の中心と大きさ（mm）
    pub center: P,
    pub w: f64,
    pub h: f64,
    /// 縮尺の分母
    pub scale: f64,
    /// 枠の真ん中に写す、デザインレイヤの点（図面の mm）
    pub target: P,
    /// このビューポートでのレイヤ・クラスの見せ方。書いていないレイヤは見せない、クラスは見せる
    pub layers: Vec<(u32, Vis)>,
    pub classes: Vec<(u32, Vis)>,
    pub show_title: bool,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport {
            id: 0,
            name: "ビューポート".into(),
            center: P::new(150.0, 150.0),
            w: 100.0,
            h: 80.0,
            scale: 100.0,
            target: P::new(0.0, 0.0),
            layers: vec![],
            classes: vec![],
            show_title: true,
        }
    }
}

/// 図枠の線の余白（mm）
pub const FRAME_MARGIN: f64 = 10.0;
/// 表題欄の大きさ（mm）
const BLOCK_W: f64 = 120.0;
const ROW_H: f64 = 8.0;
const LABEL_W: f64 = 22.0;

impl Viewport {
    pub fn rect(&self) -> BBox {
        BBox::from_points(P::new(self.center.x - self.w / 2.0, self.center.y - self.h / 2.0), P::new(self.center.x + self.w / 2.0, self.center.y + self.h / 2.0))
    }
    /// 図面の点 → 用紙の点
    #[allow(dead_code)] // 今はテストと、これから作る用紙の上の吸い付きで使う
    pub fn to_paper(&self, p: P) -> P {
        P::new(self.center.x + (p.x - self.target.x) / self.scale, self.center.y + (p.y - self.target.y) / self.scale)
    }
    pub fn layer_vis(&self, id: u32) -> Vis {
        self.layers.iter().find(|(l, _)| *l == id).map_or(Vis::Hide, |(_, v)| *v)
    }
    pub fn class_vis(&self, id: u32) -> Vis {
        self.classes.iter().find(|(c, _)| *c == id).map_or(Vis::Show, |(_, v)| *v)
    }
    pub fn set_layer_vis(&mut self, id: u32, v: Vis) {
        match self.layers.iter_mut().find(|(l, _)| *l == id) {
            Some(e) => e.1 = v,
            None => self.layers.push((id, v)),
        }
    }
    pub fn set_class_vis(&mut self, id: u32, v: Vis) {
        match self.classes.iter_mut().find(|(c, _)| *c == id) {
            Some(e) => e.1 = v,
            None => self.classes.push((id, v)),
        }
    }
    pub fn vis_of(&self, s: &Shape) -> Vis {
        self.layer_vis(s.layer).combine(self.class_vis(s.class))
    }
    /// 枠の大きさを変える。中の図面は用紙の上で動かさない（切り取る範囲だけが変わる）
    pub fn set_rect_keep_content(&mut self, bb: BBox) {
        let c = bb.min.mid(bb.max);
        self.target = P::new(self.target.x + (c.x - self.center.x) * self.scale, self.target.y + (c.y - self.center.y) * self.scale);
        self.center = c;
        self.w = bb.w().max(1.0);
        self.h = bb.h().max(1.0);
    }
    /// 縮尺を変える。枠の真ん中に写る点はそのまま
    pub fn title_text(&self) -> String {
        format!("{}　S=1:{}", self.name, self.scale)
    }
    /// タイトルの左上の位置（用紙の mm）と文字の高さ
    pub fn title_pos(&self) -> (P, f64) {
        let bb = self.rect();
        (P::new(bb.min.x, bb.min.y - 2.0), 3.5)
    }
}

impl Sheet {
    /// 表題欄に書く縮尺（ビューポートの縮尺を重ならないように並べる）
    pub fn scales_label(&self) -> String {
        let mut v: Vec<f64> = Vec::new();
        for vp in &self.viewports {
            if !v.contains(&vp.scale) {
                v.push(vp.scale);
            }
        }
        if v.is_empty() {
            return "-".into();
        }
        v.iter().map(|s| format!("1:{s}")).collect::<Vec<_>>().join(" / ")
    }

    /// 図枠と表題欄。線（始点、終点、太さ mm）と文字（左上、文字、高さ mm）
    #[allow(clippy::type_complexity)]
    pub fn frame_parts(&self, project: &str) -> (Vec<(P, P, f64)>, Vec<(P, String, f64)>) {
        let (pw, ph) = self.paper.size(self.landscape);
        let m = FRAME_MARGIN;
        let mut lines = Vec::new();
        let mut texts = Vec::new();
        let c = rect_corners(P::new(m, m), P::new(pw - m, ph - m));
        for k in 0..4 {
            lines.push((c[k], c[(k + 1) % 4], 0.5));
        }
        // 表題欄（右下）
        let rows = [("工事名", if project.is_empty() { "（工事名）".to_owned() } else { project.to_owned() }), ("図面名", self.title.clone()), ("縮尺", self.scales_label()), ("図番", self.number.clone())];
        let (x0, x1) = (pw - m - BLOCK_W, pw - m);
        let y0 = m;
        let y1 = m + ROW_H * rows.len() as f64;
        lines.push((P::new(x0, y0), P::new(x0, y1), 0.35));
        lines.push((P::new(x0, y1), P::new(x1, y1), 0.35));
        lines.push((P::new(x0 + LABEL_W, y0), P::new(x0 + LABEL_W, y1), 0.18));
        for (i, (label, value)) in rows.iter().enumerate() {
            let top = y1 - ROW_H * i as f64;
            if i > 0 {
                lines.push((P::new(x0, top), P::new(x1, top), 0.18));
            }
            texts.push((P::new(x0 + 2.0, top - 2.75), (*label).to_owned(), 2.5));
            texts.push((P::new(x0 + LABEL_W + 3.0, top - 2.25), value.clone(), 3.5));
        }
        (lines, texts)
    }

    /// 図枠の内側で、表題欄を除いた広さ（新しいビューポートを置く場所）
    pub fn work_area(&self) -> BBox {
        let (pw, ph) = self.paper.size(self.landscape);
        let m = FRAME_MARGIN;
        if self.frame {
            BBox::from_points(P::new(m + 5.0, m + ROW_H * 4.0 + 5.0), P::new(pw - m - 5.0, ph - m - 5.0))
        } else {
            BBox::from_points(P::new(5.0, 5.0), P::new(pw - 5.0, ph - 5.0))
        }
    }
}

impl Doc {
    pub fn new_sheet_id(&self) -> u32 {
        self.sheets.iter().map(|s| s.id + 1).max().unwrap_or(0)
    }
    pub fn new_viewport_id(&self) -> u32 {
        self.sheets.iter().flat_map(|s| s.viewports.iter().map(|v| v.id + 1)).max().unwrap_or(0)
    }
    pub fn sheet(&self, id: u32) -> Option<&Sheet> {
        self.sheets.iter().find(|s| s.id == id)
    }
    pub fn sheet_mut(&mut self, id: u32) -> Option<&mut Sheet> {
        self.sheets.iter_mut().find(|s| s.id == id)
    }

    /// 今のデザインレイヤの見え方のまま、見えている図形全体を写すビューポートを作る
    pub fn make_viewport(&self, sheet: &Sheet) -> Viewport {
        let bb = self.shapes.iter().filter(|s| self.vis_of(s) != Vis::Hide).map(|s| s.bbox()).reduce(|a, b| a.union(b));
        let area = sheet.work_area();
        let scale = self.scale;
        let (target, w, h) = match bb {
            Some(bb) => (bb.min.mid(bb.max), (bb.w() / scale + 20.0).min(area.w()), (bb.h() / scale + 20.0).min(area.h())),
            None => (P::new(0.0, 0.0), area.w() * 0.6, area.h() * 0.6),
        };
        let layers = self.layers.iter().map(|l| (l.id, if l.id == self.active_layer { Vis::Show } else { l.vis })).collect();
        let classes = self.classes.iter().map(|c| (c.id, c.vis)).collect();
        let n = sheet.viewports.len() + 1;
        Viewport {
            id: self.new_viewport_id(),
            name: format!("ビューポート{n}"),
            center: area.min.mid(area.max),
            w,
            h,
            scale,
            target,
            layers,
            classes,
            show_title: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_maps_and_crops() {
        let doc = Doc::sample();
        let sheet = Sheet::default();
        let vp = doc.make_viewport(&sheet);
        // 写す中心が枠の中心に来る
        let c = vp.to_paper(vp.target);
        assert!(c.dist(vp.center) < 1e-9);
        // 1:100 なら 1000mm は用紙の上で 10mm
        let a = vp.to_paper(P::new(vp.target.x + 1000.0, vp.target.y));
        assert!((a.x - vp.center.x - 10.0).abs() < 1e-9);
        // 枠の大きさを変えても、図面の点は用紙の同じ場所に写る
        let mut v2 = vp.clone();
        let p = P::new(100.0, 200.0);
        let before = v2.to_paper(p);
        let bb = v2.rect();
        v2.set_rect_keep_content(BBox::from_points(bb.min, P::new(bb.max.x - 30.0, bb.max.y - 10.0)));
        assert!(v2.to_paper(p).dist(before) < 1e-9);
        // 作業中のレイヤは見せる、グレーの敷地はグレー
        assert_eq!(vp.layer_vis(0), Vis::Show);
        assert_eq!(vp.layer_vis(1), Vis::Gray);
        assert_eq!(vp.layer_vis(99), Vis::Hide);
    }

    #[test]
    fn title_block_and_file() {
        let mut doc = Doc::sample();
        let mut sheet = Sheet::default();
        sheet.viewports.push(doc.make_viewport(&sheet));
        let mut v = doc.make_viewport(&sheet);
        v.scale = 20.0;
        sheet.viewports.push(v);
        assert_eq!(sheet.scales_label(), "1:100 / 1:20");
        let (lines, texts) = sheet.frame_parts("テスト邸");
        assert!(lines.len() >= 8);
        assert!(texts.iter().any(|t| t.1 == "テスト邸"));
        doc.sheets.push(sheet);
        let back = Doc::from_file_str(&doc.to_file_string()).unwrap();
        let last = back.sheets.last().unwrap();
        assert_eq!(last.viewports.len(), 2);
        assert_eq!(last.viewports[1].scale, 20.0);
    }
}
