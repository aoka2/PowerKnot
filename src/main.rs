// 製図ソフト 試作1: 線と四角を描く、スナップ、拡大と移動、情報パレット
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod model;

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use model::*;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PowerKnot（試作1）")
            .with_inner_size([1400.0, 860.0]),
        ..Default::default()
    };
    eframe::run_native(
        "powerknot",
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_theme(egui::Theme::Light);
            Ok(Box::new(App::new()))
        }),
    )
}

/// 日本語を表示するため、PCに入っている日本語フォントを読み込む
fn setup_fonts(ctx: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\YuGothM.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("jp".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts.families.entry(fam).or_default().push("jp".to_owned());
            }
            ctx.set_fonts(fonts);
            return;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Line,
    Rect,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditMode {
    Together,
    Each,
}

struct Snap {
    p: P,
    kind: Option<SnapKind>,
}

struct App {
    doc: Doc,
    tool: Tool,
    selected: Vec<usize>,
    // 表示
    center: P, // 画面中央にある図面上の点(mm)
    zoom: f64, // 1mm が何px か
    // スナップ
    snap_end: bool,
    snap_mid: bool,
    snap_grid: bool,
    grid_mm: f64,
    snap_px: f32,
    // 作図中
    start: Option<P>,
    press_screen: Option<Pos2>,
    press_started_shape: bool,
    moving_from: Option<P>,
    // 情報パレット
    ref_point: RefPoint,
    edit_mode: EditMode,
    new_weight: f64,
    // 表示用
    last_snap: Option<SnapKind>,
    cursor_mm: Option<P>,
    fit_all: bool,
}

impl App {
    fn new() -> Self {
        Self {
            doc: Doc::sample(),
            tool: Tool::Line,
            selected: vec![],
            center: P::new(3640.0, 2275.0),
            zoom: 0.12,
            snap_end: true,
            snap_mid: true,
            snap_grid: false,
            grid_mm: 455.0,
            snap_px: 12.0,
            start: None,
            press_screen: None,
            press_started_shape: false,
            moving_from: None,
            ref_point: RefPoint::default(),
            edit_mode: EditMode::Together,
            new_weight: 0.25,
            last_snap: None,
            cursor_mm: None,
            fit_all: true,
        }
    }

    fn to_screen(&self, rect: Rect, p: P) -> Pos2 {
        let c = rect.center();
        Pos2::new(
            c.x + ((p.x - self.center.x) * self.zoom) as f32,
            c.y - ((p.y - self.center.y) * self.zoom) as f32,
        )
    }

    fn to_world(&self, rect: Rect, s: Pos2) -> P {
        let c = rect.center();
        P::new(
            self.center.x + (s.x - c.x) as f64 / self.zoom,
            self.center.y - (s.y - c.y) as f64 / self.zoom,
        )
    }

    /// カーソル位置から吸い付く点を探す
    fn snap(&self, rect: Rect, screen: Pos2) -> Snap {
        let raw = self.to_world(rect, screen);
        let tol_mm = self.snap_px as f64 / self.zoom;
        let mut best: Option<(P, SnapKind, f64)> = None;
        let mut consider = |p: P, k: SnapKind| {
            let d = p.dist(raw);
            if d <= tol_mm {
                // 同じくらいの距離なら 端点 > 中点 > グリッド を優先
                let rank = match k {
                    SnapKind::End => 0.0,
                    SnapKind::Mid => 0.3,
                    SnapKind::Grid => 0.6,
                };
                let score = d + rank * tol_mm;
                if best.map_or(true, |(_, _, s)| score < s) {
                    best = Some((p, k, score));
                }
            }
        };
        for (i, s) in self.doc.shapes.iter().enumerate() {
            if self.moving_from.is_some() && self.selected.contains(&i) {
                continue; // 動かしている図形自身には吸い付かない
            }
            for (p, k) in s.snap_points() {
                if (k == SnapKind::End && self.snap_end) || (k == SnapKind::Mid && self.snap_mid) {
                    consider(p, k);
                }
            }
        }
        if self.snap_grid {
            let g = self.grid_mm;
            consider(P::new((raw.x / g).round() * g, (raw.y / g).round() * g), SnapKind::Grid);
        }
        match best {
            Some((p, k, _)) => Snap { p, kind: Some(k) },
            None => Snap { p: raw, kind: None },
        }
    }

    fn finish_shape(&mut self, a: P, b: P) {
        if a.dist(b) < 1e-6 {
            return;
        }
        let geom = match self.tool {
            Tool::Line => Geom::Line { a, b },
            Tool::Rect => Geom::Rect { a, b },
            Tool::Select => return,
        };
        self.doc.shapes.push(Shape { geom, weight: self.new_weight });
        self.selected = vec![self.doc.shapes.len() - 1];
        self.start = None;
    }

    fn delete_selected(&mut self) {
        let mut sel = self.selected.clone();
        sel.sort_unstable();
        for i in sel.into_iter().rev() {
            if i < self.doc.shapes.len() {
                self.doc.shapes.remove(i);
            }
        }
        self.selected.clear();
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return; // 数値入力中はショートカットを効かせない
        }
        ctx.input(|i| {
            if i.key_pressed(egui::Key::X) {
                self.tool = Tool::Select;
                self.start = None;
            }
            if i.key_pressed(egui::Key::Num2) {
                self.tool = Tool::Line;
            }
            if i.key_pressed(egui::Key::Num4) {
                self.tool = Tool::Rect;
            }
        });
        let (esc, del, all) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                i.modifiers.command && i.key_pressed(egui::Key::A),
            )
        });
        if esc {
            if self.start.is_some() {
                self.start = None;
            } else {
                self.selected.clear();
            }
        }
        if del {
            self.delete_selected();
        }
        if all {
            self.selected = (0..self.doc.shapes.len()).collect();
        }
    }

    // ---------------- 画面の各部分 ----------------

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("ファイル", |ui| {
                if ui.button("新規").clicked() {
                    self.doc = Doc::default();
                    self.selected.clear();
                }
                if ui.button("見本の図面に戻す").clicked() {
                    self.doc = Doc::sample();
                    self.selected.clear();
                }
                ui.label("保存・PDF出力は次の段階で作ります");
            });
            ui.menu_button("編集", |ui| {
                if ui.button("すべて選択  Ctrl+A").clicked() {
                    self.selected = (0..self.doc.shapes.len()).collect();
                }
                if ui.button("削除  Delete").clicked() {
                    self.delete_selected();
                }
            });
            ui.menu_button("表示", |ui| {
                if ui.button("図面全体を表示").clicked() {
                    self.fit_all = true;
                }
            });
            for name in ["加工", "建築", "文字", "ツール", "ウインドウ", "ヘルプ"] {
                ui.add_enabled(false, egui::Button::new(name));
            }
        });
    }

    fn view_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("レイヤ");
            ui.add_enabled(false, egui::Button::new("1F 平面"));
            ui.label("クラス");
            ui.add_enabled(false, egui::Button::new("一般"));
            ui.separator();
            ui.label("縮尺  1:100");
            ui.label("単位  mm");
            ui.separator();
            ui.label(format!("ズーム  1px = {:.1} mm", 1.0 / self.zoom));
            if ui.button("全体を表示").clicked() {
                self.fit_all = true;
            }
        });
    }

    fn tool_palette(&mut self, ui: &mut egui::Ui) {
        ui.strong("基本");
        ui.add_space(4.0);
        let before = self.tool;
        ui.selectable_value(&mut self.tool, Tool::Select, "選択          X");
        ui.selectable_value(&mut self.tool, Tool::Line, "直線          2");
        ui.selectable_value(&mut self.tool, Tool::Rect, "四角形        4");
        if before != self.tool {
            self.start = None;
        }
        ui.add_space(12.0);
        ui.weak("円・円弧・寸法は\n次の段階で追加");
    }

    fn info_palette(&mut self, ui: &mut egui::Ui) {
        ui.strong("情報パレット");
        ui.add_space(4.0);
        self.selected.retain(|&i| i < self.doc.shapes.len());
        if self.selected.is_empty() {
            ui.weak("図形が選ばれていません");
            return;
        }
        let first = &self.doc.shapes[self.selected[0]];
        let label = if self.selected.len() == 1 {
            format!("{}  選択中", first.kind_name())
        } else {
            format!("{}個 選択中", self.selected.len())
        };
        ui.horizontal(|ui| {
            ui.label(label);
            if self.selected.len() > 1 {
                ui.selectable_value(&mut self.edit_mode, EditMode::Together, "まとめて");
                ui.selectable_value(&mut self.edit_mode, EditMode::Each, "1つずつ");
            }
        });
        ui.horizontal(|ui| {
            ui.label("クラス");
            ui.add_enabled(false, egui::Button::new("一般"));
            ui.label("レイヤ");
            ui.add_enabled(false, egui::Button::new("1F 平面"));
        });

        // 表示する値: まとめて＝全体の外枠、1つずつ＝最初の図形
        let together = self.edit_mode == EditMode::Together || self.selected.len() == 1;
        let bb = if together {
            self.selected
                .iter()
                .map(|&i| self.doc.shapes[i].bbox())
                .reduce(|a, b| a.union(b))
                .unwrap()
        } else {
            first.bbox()
        };
        let anchor = bb.ref_point(self.ref_point);
        let (mut w, mut h, mut x, mut y) = (bb.w(), bb.h(), anchor.x, anchor.y);

        ui.separator();
        ui.strong("大きさ");
        let mut size_changed = false;
        egui::Grid::new("size").num_columns(2).show(ui, |ui| {
            ui.label("幅");
            size_changed |= ui.add(egui::DragValue::new(&mut w).speed(5.0).range(0.0..=1e7).suffix(" mm")).changed();
            ui.end_row();
            ui.label("高さ");
            size_changed |= ui.add(egui::DragValue::new(&mut h).speed(5.0).range(0.0..=1e7).suffix(" mm")).changed();
            ui.end_row();
        });

        ui.separator();
        ui.strong("位置");
        let mut pos_changed = false;
        ui.horizontal(|ui| {
            // 9つの基準点
            egui::Grid::new("refpt").spacing([2.0, 2.0]).show(ui, |ui| {
                for row in 0..3u8 {
                    for col in 0..3u8 {
                        let r = RefPoint { row, col };
                        let on = self.ref_point == r;
                        let btn = egui::Button::new(if on { "■" } else { "□" }).min_size(Vec2::splat(18.0));
                        if ui.add(btn).on_hover_text("基準点").clicked() {
                            self.ref_point = r;
                        }
                    }
                    ui.end_row();
                }
            });
            egui::Grid::new("pos").num_columns(2).show(ui, |ui| {
                ui.label("X");
                pos_changed |= ui.add(egui::DragValue::new(&mut x).speed(5.0).suffix(" mm")).changed();
                ui.end_row();
                ui.label("Y");
                pos_changed |= ui.add(egui::DragValue::new(&mut y).speed(5.0).suffix(" mm")).changed();
                ui.end_row();
            });
        });
        ui.add_enabled(false, egui::Label::new("回転  0°（次の段階）"));

        if size_changed || pos_changed {
            let sel = self.selected.clone();
            if together {
                let sx = if bb.w() > 1e-9 { w / bb.w() } else { 1.0 };
                let sy = if bb.h() > 1e-9 { h / bb.h() } else { 1.0 };
                let (dx, dy) = (x - anchor.x, y - anchor.y);
                for i in sel {
                    for p in self.doc.shapes[i].points_mut() {
                        p.x = anchor.x + (p.x - anchor.x) * sx + dx;
                        p.y = anchor.y + (p.y - anchor.y) * sy + dy;
                    }
                }
            } else {
                // 1つずつ: それぞれの図形の外枠に同じ値を当てる
                for i in sel {
                    let s = &mut self.doc.shapes[i];
                    if size_changed {
                        s.resize(w, h, self.ref_point);
                    }
                    if pos_changed {
                        let a = s.bbox().ref_point(self.ref_point);
                        s.translate(x - a.x, y - a.y);
                    }
                }
            }
        }
    }

    fn attr_palette(&mut self, ui: &mut egui::Ui) {
        ui.strong("属性パレット");
        ui.add_space(4.0);
        let weights = [0.13, 0.18, 0.25, 0.35, 0.5, 0.7];
        let mut cur = if let Some(&i) = self.selected.first() {
            self.doc.shapes[i].weight
        } else {
            self.new_weight
        };
        let before = cur;
        ui.horizontal(|ui| {
            ui.label("線の太さ");
            egui::ComboBox::from_id_salt("weight")
                .selected_text(format!("{cur:.2} mm"))
                .show_ui(ui, |ui| {
                    for w in weights {
                        ui.selectable_value(&mut cur, w, format!("{w:.2} mm"));
                    }
                });
        });
        if cur != before {
            if self.selected.is_empty() {
                self.new_weight = cur;
            } else {
                for &i in &self.selected {
                    self.doc.shapes[i].weight = cur;
                }
            }
        }
        ui.weak("線種・塗りは次の段階で追加します");
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("スナップ");
            ui.toggle_value(&mut self.snap_end, "端点");
            ui.toggle_value(&mut self.snap_mid, "中点");
            ui.toggle_value(&mut self.snap_grid, "グリッド");
            ui.add(egui::DragValue::new(&mut self.grid_mm).range(1.0..=100000.0).speed(5.0).prefix("間隔 ").suffix(" mm"));
            ui.separator();
            ui.label("吸い付く距離");
            ui.add(egui::Slider::new(&mut self.snap_px, 2.0..=40.0).suffix(" px"));
            ui.separator();
            let snap = self.last_snap.map_or("なし", |k| k.label());
            ui.label(format!("吸い付き: {snap}"));
            ui.separator();
            match self.cursor_mm {
                Some(p) => ui.monospace(format!("X {:>9.1}  Y {:>9.1} mm", p.x, p.y)),
                None => ui.monospace("X ---  Y --- mm"),
            };
            ui.separator();
            let dt = ui.input(|i| i.unstable_dt) * 1000.0;
            ui.weak(format!("描画 {dt:.1} ms  図形 {}個", self.doc.shapes.len()));
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::WHITE);

        if self.fit_all {
            self.fit_all = false;
            if let Some(bb) = self.doc.shapes.iter().map(|s| s.bbox()).reduce(|a, b| a.union(b)) {
                self.center = bb.min.mid(bb.max);
                let zx = rect.width() as f64 * 0.8 / bb.w().max(1.0);
                let zy = rect.height() as f64 * 0.8 / bb.h().max(1.0);
                self.zoom = zx.min(zy);
            }
        }

        // 拡大縮小（ホイール、カーソルの位置を中心に）
        if let Some(hover) = resp.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = (scroll as f64 * 0.0025).exp() * pinch as f64;
            if (factor - 1.0).abs() > 1e-6 {
                let before = self.to_world(rect, hover);
                self.zoom = (self.zoom * factor).clamp(0.001, 50.0);
                let after = self.to_world(rect, hover);
                self.center.x += before.x - after.x;
                self.center.y += before.y - after.y;
            }
        }
        // 移動（中ボタンのドラッグ、またはスペースを押しながらドラッグ）
        let space = ui.input(|i| i.key_down(egui::Key::Space));
        if resp.dragged_by(egui::PointerButton::Middle) || (space && resp.dragged_by(egui::PointerButton::Primary)) {
            let d = resp.drag_delta();
            self.center.x -= d.x as f64 / self.zoom;
            self.center.y += d.y as f64 / self.zoom;
        }

        self.draw_grid(&painter, rect);

        // 図形を描く
        for (i, s) in self.doc.shapes.iter().enumerate() {
            let sel = self.selected.contains(&i);
            let color = if sel { Color32::from_rgb(29, 78, 216) } else { Color32::from_rgb(15, 23, 42) };
            let px = ((s.weight * 4.0) as f32).max(1.0);
            for (a, b) in s.segments() {
                painter.line_segment([self.to_screen(rect, a), self.to_screen(rect, b)], Stroke::new(px, color));
            }
            if sel {
                let bb = s.bbox();
                for p in [bb.min, bb.max, P::new(bb.min.x, bb.max.y), P::new(bb.max.x, bb.min.y)] {
                    painter.rect_filled(Rect::from_center_size(self.to_screen(rect, p), Vec2::splat(7.0)), 0.0, color);
                }
            }
        }

        // カーソルとスナップ
        let hover = resp.hover_pos();
        let snap = hover.map(|h| self.snap(rect, h));
        self.last_snap = snap.as_ref().and_then(|s| s.kind);
        self.cursor_mm = snap.as_ref().map(|s| s.p);

        let (pressed, released) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released()));
        let pan_mode = space;

        if let (Some(h), Some(sn)) = (hover, snap.as_ref()) {
            if !pan_mode {
                match self.tool {
                    Tool::Line | Tool::Rect => {
                        if pressed {
                            match self.start {
                                None => {
                                    self.start = Some(sn.p);
                                    self.press_screen = Some(h);
                                    self.press_started_shape = true;
                                }
                                Some(a) => {
                                    self.finish_shape(a, sn.p);
                                    self.press_started_shape = false;
                                }
                            }
                        } else if released {
                            // 押したままドラッグして離した場合も、そこで確定
                            if let (Some(a), Some(ps)) = (self.start, self.press_screen) {
                                if self.press_started_shape && ps.distance(h) > 6.0 {
                                    self.finish_shape(a, sn.p);
                                }
                            }
                            self.press_started_shape = false;
                        }
                    }
                    Tool::Select => {
                        if pressed {
                            let raw = self.to_world(rect, h);
                            let shift = ui.input(|i| i.modifiers.shift);
                            match self.doc.hit(raw, 6.0 / self.zoom) {
                                Some(i) => {
                                    if shift {
                                        if let Some(pos) = self.selected.iter().position(|&s| s == i) {
                                            self.selected.remove(pos);
                                        } else {
                                            self.selected.push(i);
                                        }
                                    } else if !self.selected.contains(&i) {
                                        self.selected = vec![i];
                                    }
                                    if self.selected.contains(&i) {
                                        self.moving_from = Some(sn.p);
                                    }
                                }
                                None => {
                                    if !shift {
                                        self.selected.clear();
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // 選んだ図形をドラッグで動かす（スナップ付き）
            if let Some(from) = self.moving_from {
                if ui.input(|i| i.pointer.primary_down()) {
                    let (dx, dy) = (sn.p.x - from.x, sn.p.y - from.y);
                    if dx != 0.0 || dy != 0.0 {
                        for &i in &self.selected {
                            self.doc.shapes[i].translate(dx, dy);
                        }
                        self.moving_from = Some(sn.p);
                    }
                }
            }

            // 作図中の仮の線と長さ
            if let Some(a) = self.start {
                let stroke = Stroke::new(1.0, Color32::from_rgb(29, 78, 216));
                let preview = Shape {
                    geom: if self.tool == Tool::Rect { Geom::Rect { a, b: sn.p } } else { Geom::Line { a, b: sn.p } },
                    weight: 0.25,
                };
                for (p, q) in preview.segments() {
                    painter.line_segment([self.to_screen(rect, p), self.to_screen(rect, q)], stroke);
                }
                let txt = if self.tool == Tool::Rect {
                    format!("幅 {:.0}  高さ {:.0}", (sn.p.x - a.x).abs(), (sn.p.y - a.y).abs())
                } else {
                    let ang = (sn.p.y - a.y).atan2(sn.p.x - a.x).to_degrees();
                    format!("長さ {:.0}  角度 {:.1}°", a.dist(sn.p), ang)
                };
                painter.text(h + Vec2::new(16.0, 16.0), Align2::LEFT_TOP, txt, FontId::proportional(13.0), Color32::from_rgb(194, 65, 12));
            }

            // スナップの印
            if let Some(k) = sn.kind {
                let sp = self.to_screen(rect, sn.p);
                let green = Color32::from_rgb(22, 163, 74);
                painter.circle_stroke(sp, 7.0, Stroke::new(2.0, green));
                painter.text(sp + Vec2::new(10.0, -10.0), Align2::LEFT_BOTTOM, k.label(), FontId::proportional(12.0), green);
            }
            // 十字カーソル
            let cross = Color32::from_rgba_unmultiplied(100, 116, 139, 160);
            painter.line_segment([Pos2::new(rect.left(), h.y), Pos2::new(rect.right(), h.y)], Stroke::new(0.5, cross));
            painter.line_segment([Pos2::new(h.x, rect.top()), Pos2::new(h.x, rect.bottom())], Stroke::new(0.5, cross));
        }
        if released || !ui.input(|i| i.pointer.primary_down()) {
            self.moving_from = None;
        }

        let hint = match (self.tool, self.start.is_some()) {
            (Tool::Select, _) => "クリックで選択（Shiftで追加）、ドラッグで移動。Deleteで削除",
            (_, false) => "クリックで始点。ホイールで拡大縮小、中ボタンかスペース＋ドラッグで移動",
            (_, true) => "クリックで終点。Escで取り消し",
        };
        painter.text(rect.left_top() + Vec2::new(10.0, 8.0), Align2::LEFT_TOP, hint, FontId::proportional(13.0), Color32::from_rgb(71, 85, 105));
        if hover.is_some() {
            ui.ctx().set_cursor_icon(if pan_mode { egui::CursorIcon::Grab } else { egui::CursorIcon::Crosshair });
        }
    }

    fn draw_grid(&self, painter: &egui::Painter, rect: Rect) {
        let mut g = self.grid_mm;
        while g * self.zoom < 8.0 {
            g *= 10.0;
        }
        let tl = self.to_world(rect, rect.left_top());
        let br = self.to_world(rect, rect.right_bottom());
        let light = Stroke::new(1.0, Color32::from_rgb(238, 242, 246));
        let mut x = (tl.x / g).floor() * g;
        while x <= br.x {
            let sx = self.to_screen(rect, P::new(x, 0.0)).x;
            painter.line_segment([Pos2::new(sx, rect.top()), Pos2::new(sx, rect.bottom())], light);
            x += g;
        }
        let mut y = (br.y / g).floor() * g;
        while y <= tl.y {
            let sy = self.to_screen(rect, P::new(0.0, y)).y;
            painter.line_segment([Pos2::new(rect.left(), sy), Pos2::new(rect.right(), sy)], light);
            y += g;
        }
        // 原点
        let o = self.to_screen(rect, P::new(0.0, 0.0));
        let c = Stroke::new(1.0, Color32::from_rgb(203, 213, 225));
        painter.line_segment([o - Vec2::new(12.0, 0.0), o + Vec2::new(12.0, 0.0)], c);
        painter.line_segment([o - Vec2::new(0.0, 12.0), o + Vec2::new(0.0, 12.0)], c);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_keys(&ctx);

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("viewbar").show(ui, |ui| self.view_bar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("tools").exact_size(140.0).show(ui, |ui| self.tool_palette(ui));
        egui::Panel::right("palettes").exact_size(300.0).show(ui, |ui| {
            self.info_palette(ui);
            ui.add_space(10.0);
            ui.separator();
            self.attr_palette(ui);
        });
        egui::CentralPanel::no_frame().show(ui, |ui| self.canvas(ui));
    }
}
