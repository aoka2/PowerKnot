//! シートレイヤの画面: 用紙と図枠、ビューポートを置く・動かす・大きさを変える、ビューポートの設定

use crate::model::*;
use crate::nav::vis_button;
use crate::sheet::*;
use crate::{App, SCALES};
use eframe::egui;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2};

/// 今どちらの画面を見ているか
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Design,
    Sheet(u32),
}

/// シートレイヤの上でドラッグしているもの
#[derive(Clone, Copy)]
pub enum SheetDrag {
    /// ビューポートを動かす
    Move { from: P },
    /// 角をつまんで大きさを変える（向かいの角は動かない）
    Corner { opp: P },
    /// Ctrl を押しながら: 枠はそのままで中身をずらす
    Pan { from: P },
}

/// シートの図番と図面名を入れる画面
pub struct SheetDialog {
    /// None なら新しく作る
    pub target: Option<u32>,
    pub number: String,
    pub title: String,
    pub focus_once: bool,
}

pub struct DeleteSheet {
    pub id: u32,
}

const BLUE: Color32 = Color32::from_rgb(29, 78, 216);

impl App {
    pub(crate) fn in_sheet(&self) -> Option<u32> {
        match self.view {
            View::Sheet(id) => Some(id),
            View::Design => None,
        }
    }

    pub(crate) fn enter_sheet(&mut self, id: u32) {
        if self.view == View::Design {
            self.saved_design_view = (self.center, self.zoom);
            self.start = None;
            self.second = None;
            self.text_edit = None;
        }
        if self.view != View::Sheet(id) {
            self.sheet_fit = true;
            self.sheet_sel = None;
        }
        self.view = View::Sheet(id);
        self.nav_tab = crate::nav::NavTab::SheetLayer;
    }

    pub(crate) fn leave_sheet(&mut self) {
        if self.view != View::Design {
            (self.center, self.zoom) = self.saved_design_view;
            self.view = View::Design;
            self.sheet_sel = None;
            self.sheet_drag = None;
        }
    }

    fn cur_sheet(&self) -> Option<&Sheet> {
        self.in_sheet().and_then(|id| self.doc.sheet(id))
    }

    fn sel_viewport(&self) -> Option<&Viewport> {
        let s = self.cur_sheet()?;
        s.viewports.iter().find(|v| Some(v.id) == self.sheet_sel)
    }

    fn sel_viewport_mut(&mut self) -> Option<&mut Viewport> {
        let id = self.in_sheet()?;
        let sel = self.sheet_sel?;
        self.doc.sheet_mut(id)?.viewports.iter_mut().find(|v| v.id == sel)
    }

    pub(crate) fn add_viewport(&mut self) {
        let Some(id) = self.in_sheet() else { return };
        let Some(sheet) = self.doc.sheet(id) else { return };
        let vp = self.doc.make_viewport(sheet);
        let vid = vp.id;
        self.checkpoint();
        self.doc.sheet_mut(id).unwrap().viewports.push(vp);
        self.sheet_sel = Some(vid);
        self.in_edit = false;
    }

    pub(crate) fn delete_viewport(&mut self) {
        let (Some(id), Some(sel)) = (self.in_sheet(), self.sheet_sel) else { return };
        self.checkpoint();
        if let Some(s) = self.doc.sheet_mut(id) {
            s.viewports.retain(|v| v.id != sel);
        }
        self.sheet_sel = None;
        self.in_edit = false;
    }

    // ---------------- ナビゲーションパレット ----------------

    pub(crate) fn sheet_list(&mut self, ui: &mut egui::Ui) {
        let mut open: Option<u32> = None;
        let mut rename: Option<u32> = None;
        let mut remove: Option<u32> = None;
        let mut move_by: Option<(usize, isize)> = None;
        let n = self.doc.sheets.len();
        if n == 0 {
            ui.weak("シートレイヤはまだありません");
        }
        for (k, s) in self.doc.sheets.iter().enumerate() {
            ui.horizontal(|ui| {
                let on = self.view == View::Sheet(s.id);
                let r = ui
                    .selectable_label(on, format!("{}  {}", s.number, s.title))
                    .on_hover_text("クリックで開く。ダブルクリックか右クリックで名前の変更・削除");
                ui.weak(format!("{}枚", s.viewports.len())).on_hover_text("ビューポートの数");
                if r.clicked() {
                    open = Some(s.id);
                }
                if r.double_clicked() {
                    rename = Some(s.id);
                }
                r.context_menu(|ui| {
                    if ui.button("名前を変える…").clicked() {
                        rename = Some(s.id);
                        ui.close();
                    }
                    if ui.add_enabled(k > 0, egui::Button::new("上へ")).clicked() {
                        move_by = Some((k, -1));
                        ui.close();
                    }
                    if ui.add_enabled(k + 1 < n, egui::Button::new("下へ")).clicked() {
                        move_by = Some((k, 1));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("削除…").clicked() {
                        remove = Some(s.id);
                        ui.close();
                    }
                });
            });
        }
        if ui.button("＋ 新しいシートレイヤ").clicked() {
            let no = self.doc.sheets.len() + 1;
            self.sheet_dialog = Some(SheetDialog { target: None, number: format!("A-{no:02}"), title: String::new(), focus_once: true });
        }
        if self.view != View::Design && ui.button("デザインレイヤに戻る").clicked() {
            self.leave_sheet();
        }
        if let Some(id) = open {
            self.enter_sheet(id);
        }
        if let Some(id) = rename {
            if let Some(s) = self.doc.sheet(id) {
                self.sheet_dialog = Some(SheetDialog { target: Some(id), number: s.number.clone(), title: s.title.clone(), focus_once: true });
            }
        }
        if let Some(id) = remove {
            self.delete_sheet = Some(DeleteSheet { id });
        }
        if let Some((k, d)) = move_by {
            self.checkpoint();
            let j = (k as isize + d) as usize;
            self.doc.sheets.swap(k, j);
            self.in_edit = false;
        }
    }

    pub(crate) fn viewport_list(&mut self, ui: &mut egui::Ui) {
        let mut pick: Option<(u32, u32)> = None;
        let mut any = false;
        for s in &self.doc.sheets {
            for v in &s.viewports {
                any = true;
                let on = self.view == View::Sheet(s.id) && self.sheet_sel == Some(v.id);
                if ui.selectable_label(on, format!("{}  {}  1:{}", s.number, v.name, v.scale)).on_hover_text("クリックでそのシートを開いて選ぶ").clicked() {
                    pick = Some((s.id, v.id));
                }
            }
        }
        if !any {
            ui.weak("ビューポートはまだありません。シートレイヤを開いて「ビューポートを作成」を押してください");
        }
        if let Some((sid, vid)) = pick {
            self.enter_sheet(sid);
            self.sheet_sel = Some(vid);
        }
    }

    pub(crate) fn sheet_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(d) = self.sheet_dialog.as_mut() {
            let mut ok = false;
            let mut cancel = false;
            egui::Modal::new(egui::Id::unique("sheet_name")).show(ctx, |ui| {
                ui.heading(if d.target.is_some() { "シートレイヤの名前" } else { "新しいシートレイヤ" });
                egui::Grid::new("sheetname").num_columns(2).show(ui, |ui| {
                    ui.label("図番");
                    let r = ui.text_edit_singleline(&mut d.number);
                    if d.focus_once {
                        r.request_focus();
                        d.focus_once = false;
                    }
                    ui.end_row();
                    ui.label("図面名");
                    ui.text_edit_singleline(&mut d.title);
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        ok = true;
                    }
                    if ui.button("やめる").clicked() {
                        cancel = true;
                    }
                });
            });
            ctx.input(|i| {
                if i.key_pressed(egui::Key::Enter) {
                    ok = true;
                }
                if i.key_pressed(egui::Key::Escape) {
                    cancel = true;
                }
            });
            if ok && !d.number.trim().is_empty() {
                let (target, number, title) = (d.target, d.number.trim().to_owned(), d.title.trim().to_owned());
                self.sheet_dialog = None;
                self.checkpoint();
                match target {
                    Some(id) => {
                        if let Some(s) = self.doc.sheet_mut(id) {
                            s.number = number;
                            s.title = title;
                        }
                    }
                    None => {
                        let id = self.doc.new_sheet_id();
                        self.doc.sheets.push(Sheet { id, number, title, ..Default::default() });
                        self.in_edit = false;
                        self.enter_sheet(id);
                    }
                }
                self.in_edit = false;
            } else if cancel {
                self.sheet_dialog = None;
            }
        }
        if let Some(d) = &self.delete_sheet {
            let id = d.id;
            let name = self.doc.sheet(id).map(|s| format!("{} {}", s.number, s.title)).unwrap_or_default();
            let mut yes = false;
            let mut no = false;
            egui::Modal::new(egui::Id::unique("del_sheet")).show(ctx, |ui| {
                ui.label(format!("シートレイヤ「{name}」を削除しますか？ 中のビューポートも消えます（デザインレイヤの図形は消えません）"));
                ui.horizontal(|ui| {
                    if ui.button("削除する").clicked() {
                        yes = true;
                    }
                    if ui.button("やめる").clicked() {
                        no = true;
                    }
                });
            });
            if yes {
                self.checkpoint();
                self.doc.sheets.retain(|s| s.id != id);
                self.in_edit = false;
                if self.view == View::Sheet(id) {
                    self.leave_sheet();
                }
                self.delete_sheet = None;
            } else if no {
                self.delete_sheet = None;
            }
        }
    }

    // ---------------- 表示バー ----------------

    pub(crate) fn sheet_view_bar(&mut self, ui: &mut egui::Ui) {
        let Some(s) = self.cur_sheet() else { return };
        let label = format!("シート  {}  {}", s.number, s.title);
        ui.horizontal(|ui| {
            ui.strong(label);
            if ui.button("デザインレイヤに戻る").clicked() {
                self.leave_sheet();
            }
            ui.separator();
            if ui.button("ビューポートを作成").on_hover_text("今のデザインレイヤの見え方のまま、図形全体を写す枠を作ります").clicked() {
                self.add_viewport();
            }
            if ui.button("PDFで書き出す…").clicked() {
                self.export_sheet_pdf();
            }
            ui.separator();
            ui.label(format!("ズーム  1mm = {:.1} px", self.zoom));
            if ui.button("用紙全体を表示").clicked() {
                self.sheet_fit = true;
            }
        });
    }

    // ---------------- 情報パレット（シートレイヤのとき） ----------------

    pub(crate) fn sheet_palette(&mut self, ui: &mut egui::Ui) {
        let Some(sid) = self.in_sheet() else { return };
        if self.sel_viewport().is_none() {
            self.sheet_settings(ui, sid);
            return;
        }
        ui.strong("ビューポートの設定");
        ui.add_space(4.0);
        let doc = &self.doc;
        let mut vp = self.sel_viewport().unwrap().clone();
        let before = format!("{vp:?}");
        let mut delete = false;
        let mut open_design = false;
        egui::Grid::new("vp").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("名前");
            ui.text_edit_singleline(&mut vp.name);
            ui.end_row();
            ui.label("縮尺");
            egui::ComboBox::from_id_salt("vp_scale").selected_text(format!("1:{}", vp.scale)).show_ui(ui, |ui| {
                for sc in SCALES {
                    ui.selectable_value(&mut vp.scale, sc, format!("1:{sc}"));
                }
            });
            ui.end_row();
            ui.label("タイトル");
            ui.checkbox(&mut vp.show_title, "枠の下に出す");
            ui.end_row();
            ui.label("枠の大きさ");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut vp.w).range(5.0..=2000.0).speed(1.0).prefix("幅 ").suffix(" mm"));
                ui.add(egui::DragValue::new(&mut vp.h).range(5.0..=2000.0).speed(1.0).prefix("高さ ").suffix(" mm"));
            });
            ui.end_row();
            ui.label("枠の位置");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut vp.center.x).speed(1.0).prefix("X ").suffix(" mm"));
                ui.add(egui::DragValue::new(&mut vp.center.y).speed(1.0).prefix("Y ").suffix(" mm"));
            });
            ui.end_row();
            ui.label("写す中心");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut vp.target.x).speed(10.0).prefix("X ").suffix(" mm"));
                ui.add(egui::DragValue::new(&mut vp.target.y).speed(10.0).prefix("Y ").suffix(" mm"));
            });
            ui.end_row();
        });
        ui.weak("枠の角をドラッグで切り取る範囲を変更、Ctrl+ドラッグで中身をずらす");
        ui.separator();
        ui.strong("このビューポートで見せるもの");
        ui.weak("元の図形は1つ。ビューポートごとに見せ方だけ変えます");
        ui.columns(2, |cols| {
            cols[0].label("レイヤ");
            for l in doc.layers.iter().rev() {
                cols[0].horizontal(|ui| {
                    let v = vp.layer_vis(l.id);
                    if vis_button(ui, v) {
                        vp.set_layer_vis(l.id, v.next());
                    }
                    ui.label(&l.name);
                });
            }
            cols[1].label("クラス");
            for c in &doc.classes {
                cols[1].horizontal(|ui| {
                    let v = vp.class_vis(c.id);
                    if vis_button(ui, v) {
                        vp.set_class_vis(c.id, v.next());
                    }
                    ui.label(&c.name);
                });
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("デザインレイヤで見る").on_hover_text("写している場所をデザインレイヤで開きます").clicked() {
                open_design = true;
            }
            if ui.button("削除").clicked() {
                delete = true;
            }
        });
        if format!("{vp:?}") != before {
            self.checkpoint();
            *self.sel_viewport_mut().unwrap() = vp.clone();
        }
        if delete {
            self.delete_viewport();
        } else if open_design {
            self.leave_sheet();
            self.center = vp.target;
            self.zoom = 1.0 / vp.scale * 3.0;
        }
    }

    fn sheet_settings(&mut self, ui: &mut egui::Ui, sid: u32) {
        ui.strong("シートレイヤ");
        ui.add_space(4.0);
        let Some(mut s) = self.doc.sheet(sid).cloned() else { return };
        let mut project = self.doc.project.clone();
        let before = (format!("{:?}{}{}{:?}{}{}", s.paper, s.landscape, s.frame, s.number, s.title, s.viewports.len()), project.clone());
        egui::Grid::new("sheet").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("図番");
            ui.text_edit_singleline(&mut s.number);
            ui.end_row();
            ui.label("図面名");
            ui.text_edit_singleline(&mut s.title);
            ui.end_row();
            ui.label("工事名");
            ui.text_edit_singleline(&mut project).on_hover_text("図枠に書きます（全部のシートで共通）");
            ui.end_row();
            ui.label("用紙");
            ui.horizontal(|ui| {
                for p in Paper::ALL {
                    ui.selectable_value(&mut s.paper, p, p.label());
                }
            });
            ui.end_row();
            ui.label("向き");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut s.landscape, true, "横");
                ui.selectable_value(&mut s.landscape, false, "縦");
            });
            ui.end_row();
            ui.label("図枠");
            ui.checkbox(&mut s.frame, "図枠と表題欄を描く");
            ui.end_row();
        });
        ui.add_space(6.0);
        ui.weak("ビューポートをクリックすると、その設定が出ます");
        let after = (format!("{:?}{}{}{:?}{}{}", s.paper, s.landscape, s.frame, s.number, s.title, s.viewports.len()), project.clone());
        if after != before {
            let paper_changed = self.doc.sheet(sid).is_some_and(|o| o.paper != s.paper || o.landscape != s.landscape);
            self.checkpoint();
            *self.doc.sheet_mut(sid).unwrap() = s;
            self.doc.project = project;
            if paper_changed {
                self.sheet_fit = true;
            }
        }
    }

    // ---------------- 用紙の画面 ----------------

    pub(crate) fn sheet_canvas(&mut self, ui: &mut egui::Ui) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let Some(sheet) = self.cur_sheet().cloned() else {
            // 元に戻すなどでシートが無くなった
            self.leave_sheet();
            return;
        };
        if self.sheet_sel.is_some() && self.sel_viewport().is_none() {
            self.sheet_sel = None;
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(203, 213, 225));
        let (pw, ph) = sheet.paper.size(sheet.landscape);
        if self.sheet_fit {
            self.sheet_fit = false;
            self.center = P::new(pw / 2.0, ph / 2.0);
            self.zoom = ((rect.width() as f64 * 0.9) / pw).min((rect.height() as f64 * 0.9) / ph);
        }
        // 拡大縮小と移動（デザインレイヤと同じ）
        if let Some(hover) = resp.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = (scroll as f64 * 0.0025).exp() * pinch as f64;
            if (factor - 1.0).abs() > 1e-6 {
                let before = self.to_world(rect, hover);
                self.zoom = (self.zoom * factor).clamp(0.2, 200.0);
                let after = self.to_world(rect, hover);
                self.center.x += before.x - after.x;
                self.center.y += before.y - after.y;
            }
        }
        let space = ui.input(|i| i.key_down(egui::Key::Space));
        if resp.dragged_by(egui::PointerButton::Middle) || (space && resp.dragged_by(egui::PointerButton::Primary)) {
            let d = resp.drag_delta();
            self.center.x -= d.x as f64 / self.zoom;
            self.center.y += d.y as f64 / self.zoom;
        }

        // 用紙（影つき）
        let paper = Rect::from_two_pos(self.to_screen(rect, P::new(0.0, 0.0)), self.to_screen(rect, P::new(pw, ph)));
        painter.rect_filled(paper.translate(Vec2::new(4.0, 4.0)), 0.0, Color32::from_rgba_unmultiplied(15, 23, 42, 60));
        painter.rect_filled(paper, 0.0, Color32::WHITE);

        // ビューポートの中身: 図面の点を用紙へ写す。画面の写し方を一時的にビューポート用にして描く
        let (sheet_center, sheet_zoom) = (self.center, self.zoom);
        for vp in &sheet.viewports {
            let bb = vp.rect();
            let clip = Rect::from_two_pos(self.to_screen(rect, bb.min), self.to_screen(rect, bb.max)).intersect(rect);
            let vpainter = painter.with_clip_rect(clip);
            self.center = P::new(vp.target.x + (sheet_center.x - vp.center.x) * vp.scale, vp.target.y + (sheet_center.y - vp.center.y) * vp.scale);
            self.zoom = sheet_zoom / vp.scale;
            self.paint_k = vp.scale;
            for i in self.doc.draw_order() {
                let s = &self.doc.shapes[i];
                let vis = vp.vis_of(s);
                if vis == Vis::Hide {
                    continue;
                }
                let gray = vis == Vis::Gray;
                self.paint_fill(&vpainter, rect, s, gray);
                let [r, g, b] = s.style.color;
                let color = if gray { Color32::from_rgb(176, 184, 196) } else { Color32::from_rgb(r, g, b) };
                // 用紙の上では線の太さも印刷と同じ見え方にする
                let px = ((s.weight * sheet_zoom) as f32).max(0.7);
                self.paint_shape(&vpainter, rect, s, Stroke::new(px, color));
            }
            self.center = sheet_center;
            self.zoom = sheet_zoom;
        }
        self.paint_k = 1.0;
        // ビューポートの枠とタイトル
        for vp in &sheet.viewports {
            let bb = vp.rect();
            let r = Rect::from_two_pos(self.to_screen(rect, bb.min), self.to_screen(rect, bb.max));
            let sel = self.sheet_sel == Some(vp.id);
            painter.rect_stroke(r, 0.0, Stroke::new(if sel { 1.5 } else { 1.0 }, if sel { BLUE } else { Color32::from_rgb(148, 163, 184) }), egui::StrokeKind::Middle);
            if sel {
                for p in rect_corners(bb.min, bb.max) {
                    let h = Rect::from_center_size(self.to_screen(rect, p), Vec2::splat(9.0));
                    painter.rect_filled(h, 0.0, Color32::WHITE);
                    painter.rect_stroke(h, 0.0, Stroke::new(1.5, BLUE), egui::StrokeKind::Middle);
                }
            }
            if vp.show_title {
                let (p, h) = vp.title_pos();
                self.paint_text(&painter, rect, p, &vp.title_text(), h, 0.0, Color32::BLACK, false);
            }
        }
        // 図枠と表題欄
        if sheet.frame {
            let (lines, texts) = sheet.frame_parts(&self.doc.project);
            for (a, b, w) in lines {
                painter.line_segment([self.to_screen(rect, a), self.to_screen(rect, b)], Stroke::new(((w * self.zoom) as f32).max(0.8), Color32::BLACK));
            }
            for (p, t, h) in texts {
                self.paint_text(&painter, rect, p, &t, h, 0.0, Color32::BLACK, false);
            }
        }

        // 操作: ビューポートを選ぶ・動かす・角で大きさを変える・Ctrlで中身をずらす
        let hover = resp.hover_pos();
        let (pressed, down, ctrl) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers.command));
        if let Some(h) = hover {
            let mp = self.to_world(rect, h);
            if pressed && !space {
                self.sheet_drag = None;
                // 選んでいる枠の角
                if let Some(vp) = self.sel_viewport() {
                    let bb = vp.rect();
                    let cs = rect_corners(bb.min, bb.max);
                    if let Some(k) = (0..4).find(|&k| self.to_screen(rect, cs[k]).distance(h) <= 7.0) {
                        self.sheet_drag = Some(SheetDrag::Corner { opp: cs[(k + 2) % 4] });
                    }
                }
                if self.sheet_drag.is_none() {
                    let hit = sheet.viewports.iter().rev().find(|v| v.rect().contains(mp)).map(|v| v.id);
                    self.sheet_sel = hit;
                    if hit.is_some() {
                        self.sheet_drag = Some(if ctrl { SheetDrag::Pan { from: mp } } else { SheetDrag::Move { from: mp } });
                    }
                }
            }
            if down {
                match self.sheet_drag {
                    Some(SheetDrag::Move { from }) if from.dist(mp) > 1e-9 => {
                        self.checkpoint();
                        if let Some(vp) = self.sel_viewport_mut() {
                            vp.center = P::new(vp.center.x + mp.x - from.x, vp.center.y + mp.y - from.y);
                        }
                        self.sheet_drag = Some(SheetDrag::Move { from: mp });
                    }
                    Some(SheetDrag::Pan { from }) if from.dist(mp) > 1e-9 => {
                        self.checkpoint();
                        if let Some(vp) = self.sel_viewport_mut() {
                            vp.target = P::new(vp.target.x - (mp.x - from.x) * vp.scale, vp.target.y - (mp.y - from.y) * vp.scale);
                        }
                        self.sheet_drag = Some(SheetDrag::Pan { from: mp });
                    }
                    Some(SheetDrag::Corner { opp }) => {
                        let bb = BBox::from_points(opp, mp);
                        if bb.w() > 2.0 && bb.h() > 2.0 {
                            let changed = self.sel_viewport().is_some_and(|v| {
                                let o = v.rect();
                                o.min.dist(bb.min) > 1e-9 || o.max.dist(bb.max) > 1e-9
                            });
                            if changed {
                                self.checkpoint();
                                if let Some(vp) = self.sel_viewport_mut() {
                                    vp.set_rect_keep_content(bb);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            let over_vp = sheet.viewports.iter().any(|v| v.rect().contains(mp));
            ui.ctx().set_cursor_icon(if space {
                egui::CursorIcon::Grab
            } else if over_vp {
                egui::CursorIcon::Move
            } else {
                egui::CursorIcon::Default
            });
            painter.text(
                rect.right_bottom() + Vec2::new(-10.0, -8.0),
                Align2::RIGHT_BOTTOM,
                format!("用紙の上  X {:.1}  Y {:.1} mm", mp.x, mp.y),
                FontId::monospace(12.0),
                Color32::from_rgb(71, 85, 105),
            );
        }
        if !down {
            self.sheet_drag = None;
        }
        let hint = "ビューポートをクリックで選択、ドラッグで移動。角のつまみで切り取る範囲、Ctrl+ドラッグで中身をずらす。Deleteで削除";
        painter.text(rect.left_top() + Vec2::new(10.0, 8.0), Align2::LEFT_TOP, hint, FontId::proportional(13.0), Color32::from_rgb(51, 65, 85));
    }

    pub(crate) fn export_sheet_pdf(&mut self) {
        let Some(sheet) = self.cur_sheet().cloned() else { return };
        let name = format!("{} {}.pdf", sheet.number, sheet.title);
        let mut fd = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(name.trim());
        if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
            fd = fd.set_directory(dir);
        }
        let Some(path) = fd.save_file() else { return };
        let font = crate::jp_font_bytes();
        let no_font = font.is_none();
        let result = crate::pdf::export_sheet(&self.doc, &sheet, font).and_then(|b| std::fs::write(&path, b).map_err(|e| format!("保存できませんでした: {e}")));
        self.message = Some(match result {
            Ok(()) if no_font => format!("PDFを書き出しました（日本語フォントが見つからないため文字は入っていません）\n{}", path.display()),
            Ok(()) => format!("PDFを書き出しました\n{}", path.display()),
            Err(e) => e,
        });
    }
}
