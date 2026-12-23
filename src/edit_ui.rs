//! 多角形・折れ線、オフセット・トリム・結合の道具

use crate::edit::*;
use crate::model::*;
use crate::{App, Tool};
use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, Vec2};

impl App {
    /// 多角形・折れ線を確定する
    pub(crate) fn finish_poly(&mut self, closed: bool) {
        let pts = std::mem::take(&mut self.poly_pts);
        let need = if closed { 3 } else { 2 };
        if pts.len() < need {
            return;
        }
        let geom = if !closed && pts.len() == 2 { Geom::Line { a: pts[0], b: pts[1] } } else { Geom::Poly { pts, closed } };
        self.checkpoint();
        self.doc.shapes.push(Shape { geom, weight: self.new_weight, layer: self.doc.active_layer, class: self.doc.active_class, style: self.new_style });
        self.selected = vec![self.doc.shapes.len() - 1];
    }

    fn pick_tol(&self) -> f64 {
        6.0 / self.zoom
    }

    /// トリムで切るのに使う、ほかの図形の部品
    fn cutters_except(&self, i: usize) -> Vec<Prim> {
        self.doc
            .shapes
            .iter()
            .enumerate()
            .filter(|&(j, s)| j != i && self.doc.vis_of(s) != Vis::Hide)
            .flat_map(|(_, s)| prims(s))
            .collect()
    }

    /// オフセット・トリム・結合のクリック
    pub(crate) fn edit_click(&mut self, raw: P) {
        let Some(i) = self.doc.hit(raw, self.pick_tol()) else {
            self.join_first = None;
            return;
        };
        match self.tool {
            Tool::Offset => match offset(&self.doc.shapes[i], self.offset_d, raw) {
                Some(s) => {
                    self.checkpoint();
                    self.doc.shapes.push(s);
                    self.selected = vec![self.doc.shapes.len() - 1];
                }
                None => self.message = Some("この図形はオフセットできません（線・四角形・多角形・折れ線・円・円弧に使えます。内側へは距離が大きすぎると作れません）".into()),
            },
            Tool::Trim => {
                let cutters = self.cutters_except(i);
                match trim(&self.doc.shapes[i], raw, &cutters) {
                    Some(parts) => {
                        self.checkpoint();
                        self.doc.shapes.remove(i);
                        for (k, p) in parts.into_iter().enumerate() {
                            self.doc.shapes.insert(i + k, p);
                        }
                        self.selected.clear();
                    }
                    None => {
                        if !matches!(self.doc.shapes[i].geom, Geom::Line { .. } | Geom::Rect { .. } | Geom::Poly { .. } | Geom::Circle { .. } | Geom::Arc { .. }) {
                            self.message = Some("トリムできるのは線・四角形・多角形・折れ線・円・円弧です".into());
                        }
                    }
                }
            }
            Tool::Join | Tool::Fillet | Tool::Chamfer => {
                let Geom::Line { a, b } = self.doc.shapes[i].geom else {
                    self.message = Some("結合・隅の丸め・面取りは直線どうしに使えます".into());
                    return;
                };
                match self.join_first {
                    None => self.join_first = Some((i, raw)),
                    Some((j, ck)) if j == i => self.join_first = Some((i, ck)),
                    Some((j, ck)) => {
                        self.join_first = None;
                        let Some(Geom::Line { a: a1, b: b1 }) = self.doc.shapes.get(j).map(|s| s.geom.clone()) else { return };
                        if self.tool != Tool::Join {
                            let how = if self.tool == Tool::Fillet { Corner::Round(self.fillet_r) } else { Corner::Cut(self.chamfer_d) };
                            match corner_lines(a1, b1, ck, a, b, raw, how) {
                                Ok(((p1, q1), (p2, q2), extra)) => {
                                    self.checkpoint();
                                    self.doc.shapes[j].geom = Geom::Line { a: p1, b: q1 };
                                    self.doc.shapes[i].geom = Geom::Line { a: p2, b: q2 };
                                    // 角の円弧・斜めの線は1本目の線と同じ線の設定で
                                    let mut s = self.doc.shapes[j].clone();
                                    s.geom = extra;
                                    self.doc.shapes.push(s);
                                    self.selected = vec![j, i, self.doc.shapes.len() - 1];
                                }
                                Err(e) => self.message = Some(e.into()),
                            }
                            return;
                        }
                        match join_lines(a1, b1, ck, a, b, raw) {
                            Some(((p1, q1), (p2, q2))) => {
                                self.checkpoint();
                                self.doc.shapes[j].geom = Geom::Line { a: p1, b: q1 };
                                self.doc.shapes[i].geom = Geom::Line { a: p2, b: q2 };
                                self.selected = vec![j, i];
                            }
                            None => self.message = Some("平行な線はつなげません".into()),
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// 作っている途中の形と、オフセット・トリム・結合の手前の見せ方
    pub(crate) fn edit_preview(&self, painter: &egui::Painter, rect: Rect, h: Pos2, cur: P) {
        let blue = Color32::from_rgb(29, 78, 216);
        let ghost = Stroke::new(1.0, Color32::from_rgba_unmultiplied(29, 78, 216, 170));
        let orange = Color32::from_rgb(234, 88, 12);
        let label = |t: String| {
            painter.text(h + Vec2::new(16.0, 16.0), Align2::LEFT_TOP, t, FontId::proportional(13.0), Color32::from_rgb(194, 65, 12));
        };
        match self.tool {
            Tool::Polygon | Tool::Polyline if !self.poly_pts.is_empty() => {
                let mut pts: Vec<Pos2> = self.poly_pts.iter().map(|&p| self.to_screen(rect, p)).collect();
                pts.push(self.to_screen(rect, cur));
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.0, blue)));
                if self.tool == Tool::Polygon && pts.len() >= 3 {
                    painter.line_segment([*pts.last().unwrap(), pts[0]], ghost);
                    // 始点に戻れば閉じる印
                    painter.circle_stroke(pts[0], 6.0, Stroke::new(1.5, blue));
                }
                let last = *self.poly_pts.last().unwrap();
                label(format!("長さ {:.0}  角度 {:.1}°  点 {}", last.dist(cur), (cur.y - last.y).atan2(cur.x - last.x).to_degrees(), self.poly_pts.len()));
            }
            Tool::Offset | Tool::Trim | Tool::Join | Tool::Fillet | Tool::Chamfer => {
                let raw = self.to_world(rect, h);
                if let Some((j, _)) = self.join_first {
                    if let Some(s) = self.doc.shapes.get(j) {
                        self.paint_shape(painter, rect, s, Stroke::new(3.0, orange));
                    }
                }
                let Some(i) = self.doc.hit(raw, self.pick_tol()) else { return };
                let s = &self.doc.shapes[i];
                match self.tool {
                    Tool::Offset => {
                        if let Some(o) = offset(s, self.offset_d, raw) {
                            self.paint_shape(painter, rect, &o, ghost);
                        }
                        label(format!("オフセット {:.0} mm", self.offset_d));
                    }
                    Tool::Trim => {
                        // 消える部分を赤で見せる（残る部分との差）
                        if let Some(parts) = trim(s, raw, &self.cutters_except(i)) {
                            self.paint_shape(painter, rect, s, Stroke::new(3.0, Color32::from_rgba_unmultiplied(220, 38, 38, 200)));
                            for p in &parts {
                                self.paint_shape(painter, rect, p, Stroke::new(3.0, Color32::WHITE));
                                self.paint_shape(painter, rect, p, Stroke::new(1.0, Color32::from_rgb(15, 23, 42)));
                            }
                            label("クリックで赤い部分を消す".into());
                        } else {
                            label("交わる線がないので区切れません".into());
                        }
                    }
                    _ => {
                        // 隅の丸め・面取りは、できあがりを薄く見せる
                        if let (Some((j, ck)), Geom::Line { a, b }, true) = (self.join_first, &s.geom, self.tool != Tool::Join) {
                            if let Some(Geom::Line { a: a1, b: b1 }) = self.doc.shapes.get(j).map(|s| s.geom.clone()) {
                                let how = if self.tool == Tool::Fillet { Corner::Round(self.fillet_r) } else { Corner::Cut(self.chamfer_d) };
                                if j != i {
                                    if let Ok(((p1, q1), (p2, q2), extra)) = corner_lines(a1, b1, ck, *a, *b, raw, how) {
                                        for g in [Geom::Line { a: p1, b: q1 }, Geom::Line { a: p2, b: q2 }, extra] {
                                            self.paint_shape(painter, rect, &Shape { geom: g, ..s.clone() }, Stroke::new(2.0, Color32::from_rgb(22, 163, 74)));
                                        }
                                    }
                                }
                            }
                        }
                        self.paint_shape(painter, rect, s, Stroke::new(2.0, blue));
                        label(if self.join_first.is_some() { "2本目の線をクリック".into() } else { "1本目の線をクリック（残す側）".into() });
                    }
                }
            }
            _ => {}
        }
    }
}
