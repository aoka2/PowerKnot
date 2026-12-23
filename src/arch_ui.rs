//! 壁・ドア・窓の画面: 置く道具と情報パレット

use crate::arch::*;
use crate::model::*;
use crate::{App, Tool};
use eframe::egui;

impl App {
    /// ドア（window=false）か窓の道具にする
    pub(crate) fn pick_opening_tool(&mut self, window: bool) {
        if self.in_sheet().is_some() {
            self.leave_sheet();
        }
        if self.open_kind.is_window() != window {
            self.open_kind = if window { OpeningKind::Window } else { OpeningKind::Door };
            self.open_w = self.open_kind.default_width();
        }
        self.tool = Tool::Opening;
        self.start = None;
        self.second = None;
    }

    /// カーソルの位置に置くドア・窓。近くに壁があれば、その中心線の上に壁の向きで置く
    pub(crate) fn opening_at(&self, q: P) -> Shape {
        let tol = 8.0 / self.zoom;
        let (p, angle, t, swing) = match nearest_wall(&self.doc, q, tol) {
            Some((foot, ang, t)) => {
                // カーソルのある側に開く
                let n = P::new(-ang.sin(), ang.cos());
                let side = (q.x - foot.x) * n.x + (q.y - foot.y) * n.y;
                (foot, ang, t, side < 0.0)
            }
            None => (q, 0.0, self.wall_t, false),
        };
        let style = Style { fill: FillKind::None, ..self.new_style };
        Shape {
            geom: Geom::Opening { p, angle, w: self.open_w, t, kind: self.open_kind, hinge: self.open_hinge && !self.open_kind.is_window(), swing, h: self.open_kind.default_height(), mark: String::new() },
            weight: self.new_weight.min(0.18),
            layer: self.doc.active_layer,
            class: self.doc.active_class,
            style,
        }
    }

    /// 動かしたドア・窓を、乗っている壁の中心線の上にそろえる
    pub(crate) fn settle_openings(&mut self, idx: &[usize]) {
        let tol = 8.0 / self.zoom;
        for &i in idx {
            let Some(Geom::Opening { p, angle, .. }) = self.doc.shapes.get(i).map(|s| s.geom.clone()) else { continue };
            if let Some((foot, ang, _)) = nearest_wall(&self.doc, p, tol) {
                // 向きが同じ（か逆向き）の壁にだけ吸い付ける
                if (ang - angle).sin().abs() < 1e-3 {
                    if let Geom::Opening { p, .. } = &mut self.doc.shapes[i].geom {
                        *p = foot;
                    }
                }
            }
        }
    }

    /// 情報パレット: 壁の厚さと長さ、ドア・窓の種類と幅
    pub(crate) fn arch_info(&mut self, ui: &mut egui::Ui) {
        if self.selected.len() != 1 {
            ui.separator();
            ui.weak("壁・ドア・窓の寸法は、1つずつ選ぶと変えられます");
            return;
        }
        let i = self.selected[0];
        ui.separator();
        match self.doc.shapes[i].geom.clone() {
            Geom::Wall { a, b, t, .. } => {
                ui.strong("壁");
                let (mut tt, mut len) = (t, a.dist(b));
                let mut changed = (false, false);
                egui::Grid::new("wall").num_columns(2).show(ui, |ui| {
                    ui.label("厚さ");
                    changed.0 = ui.add(egui::DragValue::new(&mut tt).speed(5.0).range(10.0..=2000.0).suffix(" mm")).changed();
                    ui.end_row();
                    ui.label("長さ");
                    changed.1 = ui.add(egui::DragValue::new(&mut len).speed(5.0).range(1.0..=1e7).suffix(" mm")).on_hover_text("始点を動かさずに長さを変えます").changed();
                    ui.end_row();
                });
                if changed.0 || changed.1 {
                    self.checkpoint();
                    if let Geom::Wall { t, b: bb, .. } = &mut self.doc.shapes[i].geom {
                        *t = tt;
                        if changed.1 {
                            if let Some((u, _)) = wall_axis(a, b) {
                                *bb = P::new(a.x + u.x * len, a.y + u.y * len);
                            }
                        }
                    }
                }
                ui.weak("端どうしをつなげると角がそろいます。白いつまみで端を動かせます");
            }
            Geom::Opening { w, kind, h, mark, .. } => {
                ui.strong(if kind.is_window() { "窓" } else { "ドア" });
                let (mut ww, mut kk, mut hh, mut mm) = (w, kind, h, mark.clone());
                let mut changed = false;
                let mut flip: (bool, bool) = (false, false);
                egui::Grid::new("opening").num_columns(2).show(ui, |ui| {
                    ui.label("種類");
                    egui::ComboBox::from_id_salt("open_kind").selected_text(kk.label()).show_ui(ui, |ui| {
                        for k in OpeningKind::ALL {
                            changed |= ui.selectable_value(&mut kk, k, k.label()).changed();
                        }
                    });
                    ui.end_row();
                    ui.label("幅");
                    changed |= ui.add(egui::DragValue::new(&mut ww).speed(10.0).range(100.0..=10000.0).suffix(" mm")).changed();
                    ui.end_row();
                    ui.label("高さ");
                    changed |= ui.add(egui::DragValue::new(&mut hh).speed(10.0).range(100.0..=10000.0).suffix(" mm")).changed();
                    ui.end_row();
                    ui.label("記号");
                    changed |= ui.add(egui::TextEdit::singleline(&mut mm).desired_width(80.0).hint_text("自動")).on_hover_text("空のままなら建具表で D1、W1… と自動で付きます").changed();
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    if !kk.is_window() && ui.button("吊元を反転").clicked() {
                        flip.0 = true;
                    }
                    if ui.button(if kk.is_window() { "内外を反転" } else { "開く側を反転" }).clicked() {
                        flip.1 = true;
                    }
                });
                if changed || flip.0 || flip.1 {
                    self.checkpoint();
                    if let Geom::Opening { w, kind, hinge, swing, h, mark, .. } = &mut self.doc.shapes[i].geom {
                        *w = ww;
                        if *kind != kk && hh == kind.default_height() {
                            hh = kk.default_height(); // ドアと窓を替えたら高さもそれらしく
                        }
                        *kind = kk;
                        *h = hh;
                        *mark = mm.trim().to_owned();
                        *hinge ^= flip.0;
                        *swing ^= flip.1;
                    }
                }
                ui.weak("つまみ（真ん中）をドラッグすると壁に沿って動かせます。壁から離すと切り欠きも消えます");
            }
            _ => {}
        }
    }
}
