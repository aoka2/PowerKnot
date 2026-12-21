//! シンボルの画面: リソース（シンボルの一覧）、登録、置く、編集

use crate::model::*;
use crate::symbol::*;
use crate::{App, Tool};
use eframe::egui;
use egui::{Color32, Rect, Sense, Stroke, Vec2};

/// シンボルの登録・名前の変更
pub struct SymDialog {
    /// None なら選んだ図形から新しく作る
    pub target: Option<u32>,
    pub name: String,
    /// 登録した図形を、そのシンボル1つに置き換える
    pub replace: bool,
    pub focus: bool,
}

/// シンボルの中身を編集しているあいだ、裏にしまっておく図面
pub struct SymEdit {
    pub id: u32,
    shapes: Vec<Shape>,
    undo: Vec<Doc>,
    redo: Vec<Doc>,
    before: Doc,
    view: (P, f64),
    selected: Vec<usize>,
}

impl App {
    /// 編集中のシンボルの名前
    pub(crate) fn editing_symbol(&self) -> Option<(u32, String)> {
        let id = self.sym_edit.as_ref()?.id;
        Some((id, self.doc.symbol(id).map_or("?".into(), |d| d.name.clone())))
    }

    pub(crate) fn open_symbol_dialog(&mut self) {
        if self.selected.is_empty() {
            self.message = Some("先にシンボルにする図形を選んでください（選択ツール X）".into());
            return;
        }
        let mut n = self.doc.symbols.len() + 1;
        let name = loop {
            let c = format!("シンボル-{n}");
            if !self.doc.symbols.iter().any(|d| d.name == c) {
                break c;
            }
            n += 1;
        };
        self.sym_dialog = Some(SymDialog { target: None, name, replace: true, focus: true });
    }

    fn register_symbol(&mut self, name: &str, replace: bool) {
        let mut sel = self.selected.clone();
        sel.sort_unstable();
        sel.dedup();
        self.checkpoint();
        let Some(id) = self.doc.make_symbol(name, &sel) else { return };
        if replace {
            let bb = sel.iter().map(|&i| self.doc.shapes[i].bbox()).reduce(|a, b| a.union(b)).unwrap();
            for &i in sel.iter().rev() {
                self.doc.shapes.remove(i);
            }
            self.doc.shapes.push(self.doc.symbol_instance(id, bb.min.mid(bb.max), 0.0));
            self.selected = vec![self.doc.shapes.len() - 1];
        }
        self.sym_tool = Some(id);
    }

    /// 選んだシンボルを中身の図形にばらす（ばらした図形を選んだ状態にする）
    pub(crate) fn explode_selected(&mut self) {
        let syms: Vec<usize> = self.selected.iter().copied().filter(|&i| matches!(self.doc.shapes.get(i).map(|s| &s.geom), Some(Geom::Symbol { .. }))).collect();
        if syms.is_empty() {
            return;
        }
        self.checkpoint();
        let mut keep = Vec::with_capacity(self.doc.shapes.len());
        let mut added = vec![];
        for (i, s) in std::mem::take(&mut self.doc.shapes).into_iter().enumerate() {
            if syms.contains(&i) {
                added.extend(explode_one(&s));
            } else {
                keep.push(s);
            }
        }
        let base = keep.len();
        keep.extend(added);
        self.doc.shapes = keep;
        self.selected = (base..self.doc.shapes.len()).collect();
    }

    pub(crate) fn enter_symbol_edit(&mut self, id: u32) {
        if self.sym_edit.as_ref().is_some_and(|e| e.id == id) {
            return;
        }
        self.finish_symbol_edit();
        let Some(def) = self.doc.symbol(id).cloned() else { return };
        if self.in_sheet().is_some() {
            self.leave_sheet();
        }
        self.text_edit = None;
        self.start = None;
        self.second = None;
        self.moving_from = None;
        self.drag_handle = None;
        let before = self.doc.clone();
        let layer = self.doc.active_layer;
        let shapes = def
            .shapes
            .into_iter()
            .map(|mut s| {
                s.layer = layer;
                s
            })
            .collect();
        let real = std::mem::replace(&mut self.doc.shapes, shapes);
        self.sym_edit = Some(SymEdit {
            id,
            shapes: real,
            undo: std::mem::take(&mut self.undo),
            redo: std::mem::take(&mut self.redo),
            before,
            view: (self.center, self.zoom),
            selected: std::mem::take(&mut self.selected),
        });
        self.in_edit = false;
        self.fit_all = true;
        if self.tool == Tool::Symbol {
            self.tool = Tool::Select;
        }
    }

    /// シンボルの編集を終えて図面に戻る。直した中身は置いたもの全部に効く
    pub(crate) fn finish_symbol_edit(&mut self) {
        let Some(ed) = self.sym_edit.take() else { return };
        let changed = !self.undo.is_empty();
        self.text_edit = None;
        self.start = None;
        self.second = None;
        let new_shapes = std::mem::replace(&mut self.doc.shapes, ed.shapes);
        if changed {
            if let Some(d) = self.doc.symbols.iter_mut().find(|d| d.id == ed.id) {
                d.shapes = new_shapes;
            }
        }
        self.doc.refresh_symbols();
        self.undo = ed.undo;
        self.redo = ed.redo;
        if changed {
            // シンボルの編集全体を1回の「元に戻す」にする
            self.undo.push(ed.before);
            self.redo.clear();
            self.dirty = true;
        }
        self.selected = ed.selected;
        self.prune_selection();
        (self.center, self.zoom) = ed.view;
        self.in_edit = false;
    }

    /// シンボルを置く
    pub(crate) fn place_symbol(&mut self, p: P) {
        let Some(id) = self.sym_tool.filter(|&id| self.doc.symbol(id).is_some()) else {
            self.message = Some("置くシンボルをリソースの一覧から選んでください".into());
            return;
        };
        if let Some(e) = &self.sym_edit {
            if self.doc.symbol_contains(id, e.id) {
                self.message = Some("編集中のシンボルを、そのシンボルの中には置けません".into());
                return;
            }
        }
        self.checkpoint();
        let s = self.doc.symbol_instance(id, p, self.sym_angle.to_radians());
        self.doc.shapes.push(s);
        self.selected = vec![self.doc.shapes.len() - 1];
    }

    /// 置く前の薄い形
    pub(crate) fn symbol_ghost(&self, p: P) -> Option<Shape> {
        let id = self.sym_tool?;
        self.doc.symbol(id)?;
        Some(self.doc.symbol_instance(id, p, self.sym_angle.to_radians()))
    }

    /// リソース（シンボルの一覧）
    pub(crate) fn resource_palette(&mut self, ui: &mut egui::Ui) {
        ui.strong("リソース（シンボル）");
        ui.add_space(4.0);
        let mut place: Option<u32> = None;
        let mut edit: Option<u32> = None;
        let mut rename: Option<u32> = None;
        let mut remove: Option<u32> = None;
        let editing = self.sym_edit.as_ref().map(|e| e.id);
        if self.doc.symbols.is_empty() {
            ui.weak("まだシンボルはありません。図形を選んで「選んだ図形を登録」を押すと、部品として何度でも置けます");
        }
        let defs: Vec<(u32, String, BBox, Vec<Shape>)> = self
            .doc
            .symbols
            .iter()
            .map(|d| {
                let bb = d.shapes.iter().map(|s| s.bbox()).reduce(|a, b| a.union(b)).unwrap_or(BBox::from_points(P::new(0.0, 0.0), P::new(0.0, 0.0)));
                (d.id, d.name.clone(), bb, d.shapes.clone())
            })
            .collect();
        egui::ScrollArea::vertical().id_salt("symbols").max_height(260.0).show(ui, |ui| {
            for (id, name, bb, shapes) in &defs {
                let id = *id;
                let uses = if editing.is_some() { 0 } else { self.doc.symbol_uses(id) };
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                    self.paint_thumb(ui, r, *bb, shapes);
                    let on = self.tool == Tool::Symbol && self.sym_tool == Some(id);
                    let label = if editing == Some(id) { format!("{name}（編集中）") } else { name.clone() };
                    let resp = ui.selectable_label(on, label).on_hover_text("クリックで置く道具にする。ダブルクリックで中身を編集。右クリックで名前の変更・削除");
                    if resp.clicked() {
                        place = Some(id);
                    }
                    if resp.double_clicked() {
                        edit = Some(id);
                    }
                    resp.context_menu(|ui| {
                        if ui.button("置く").clicked() {
                            place = Some(id);
                        }
                        if ui.button("中身を編集").clicked() {
                            edit = Some(id);
                        }
                        if ui.button("名前を変える…").clicked() {
                            rename = Some(id);
                        }
                        if ui.add_enabled(editing.is_none(), egui::Button::new("削除")).on_hover_text("置いてあるものは、ばらした図形として残ります").clicked() {
                            remove = Some(id);
                        }
                    });
                    if editing.is_none() {
                        ui.weak(format!("{uses}個"));
                    }
                });
            }
        });
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.selected.is_empty(), egui::Button::new("＋ 選んだ図形を登録…")).clicked() {
                self.open_symbol_dialog();
            }
        });
        if self.tool == Tool::Symbol {
            ui.horizontal(|ui| {
                ui.label("置く角度");
                ui.add(egui::DragValue::new(&mut self.sym_angle).speed(1.0).suffix("°"));
                for a in [0.0, 90.0, 180.0, 270.0] {
                    if ui.small_button(format!("{a}")).clicked() {
                        self.sym_angle = a;
                    }
                }
            });
        }
        if let Some(id) = place {
            if self.in_sheet().is_some() {
                self.leave_sheet();
            }
            self.sym_tool = Some(id);
            self.tool = Tool::Symbol;
            self.start = None;
            self.second = None;
        }
        if let Some(id) = edit {
            self.enter_symbol_edit(id);
        }
        if let Some(id) = rename {
            let name = self.doc.symbol(id).map(|d| d.name.clone()).unwrap_or_default();
            self.sym_dialog = Some(SymDialog { target: Some(id), name, replace: false, focus: true });
        }
        if let Some(id) = remove {
            self.checkpoint();
            self.doc.delete_symbol(id);
            if self.sym_tool == Some(id) {
                self.sym_tool = None;
                if self.tool == Tool::Symbol {
                    self.tool = Tool::Select;
                }
            }
            self.selected.clear();
        }
    }

    /// 一覧の小さな絵
    fn paint_thumb(&mut self, ui: &egui::Ui, r: Rect, bb: BBox, shapes: &[Shape]) {
        let painter = ui.painter_at(r);
        painter.rect_filled(r, 3.0, Color32::WHITE);
        painter.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_rgb(203, 213, 225)), egui::StrokeKind::Inside);
        let saved = (self.center, self.zoom, self.paint_k);
        self.center = bb.min.mid(bb.max);
        self.zoom = (r.width() as f64 - 8.0) / bb.w().max(bb.h()).max(1.0);
        self.paint_k = self.doc.scale;
        for s in shapes {
            self.paint_full(&painter, r, s, Vis::Show, None, &|_| 1.0, &|_| Vis::Show);
        }
        (self.center, self.zoom, self.paint_k) = saved;
    }

    pub(crate) fn symbol_dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.sym_dialog.take() else { return };
        let mut done: Option<bool> = None;
        let name = d.name.trim().to_owned();
        let taken = self.doc.symbols.iter().any(|s| s.name == name && Some(s.id) != d.target);
        egui::Modal::new(egui::Id::unique("symbol_dialog")).show(ctx, |ui| {
            ui.label(if d.target.is_some() { "シンボルの名前を変える" } else { "選んだ図形をシンボルに登録" });
            let r = ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(240.0));
            if d.focus {
                r.request_focus();
                d.focus = false;
            }
            if taken {
                ui.colored_label(Color32::from_rgb(194, 65, 12), "同じ名前がすでにあります");
            }
            if d.target.is_none() {
                ui.checkbox(&mut d.replace, "選んだ図形をこのシンボルに置き換える");
                ui.weak("挿入点は選んだ図形の外枠の中心になります");
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                let ok = !name.is_empty() && !taken;
                if ui.add_enabled(ok, egui::Button::new("OK")).clicked() || (enter && ok) {
                    done = Some(true);
                }
                if ui.button("キャンセル").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    done = Some(false);
                }
            });
        });
        match done {
            Some(true) => match d.target {
                Some(id) => {
                    self.checkpoint();
                    if let Some(s) = self.doc.symbols.iter_mut().find(|s| s.id == id) {
                        s.name = name;
                    }
                }
                None => self.register_symbol(&name, d.replace),
            },
            Some(false) => {}
            None => self.sym_dialog = Some(d),
        }
    }

    /// 編集中の表示（表示バーの代わり）
    pub(crate) fn symbol_edit_bar(&mut self, ui: &mut egui::Ui) {
        let Some((_, name)) = self.editing_symbol() else { return };
        ui.horizontal(|ui| {
            ui.colored_label(Color32::from_rgb(194, 65, 12), format!("シンボル「{name}」の中身を編集中"));
            ui.weak("＋印が挿入点です。直した形は、置いてあるもの全部に反映されます");
            if ui.button("編集を終える").clicked() {
                self.finish_symbol_edit();
            }
        });
    }
}
