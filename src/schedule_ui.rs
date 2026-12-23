//! 建具表・面積表のウインドウ

use crate::model::*;
use crate::schedule::*;
use crate::App;
use eframe::egui;

impl App {
    pub(crate) fn current_table(&self, kind: Kind) -> Table {
        match kind {
            Kind::Openings => opening_table(&self.doc),
            Kind::Areas => area_table(&self.doc, self.area_class),
        }
    }

    pub(crate) fn schedule_window(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.schedule else { return };
        let table = self.current_table(kind);
        let mut open = true;
        let mut csv = false;
        let mut place = false;
        egui::Window::new(kind.title()).open(&mut open).default_width(460.0).resizable(true).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.schedule, Some(Kind::Openings), "建具表");
                ui.selectable_value(&mut self.schedule, Some(Kind::Areas), "面積表");
            });
            if kind == Kind::Areas {
                ui.horizontal(|ui| {
                    ui.label("クラス");
                    let label = self.area_class.map_or("すべて".to_owned(), |c| self.doc.class_name(c).to_owned());
                    egui::ComboBox::from_id_salt("area_class").selected_text(label).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.area_class, None, "すべて");
                        for c in &self.doc.classes {
                            ui.selectable_value(&mut self.area_class, Some(c.id), c.name.clone());
                        }
                    });
                });
                ui.weak("四角形・多角形・円の面積です。図形の中に置いた文字が室名になります");
            } else {
                ui.weak("記号が空のドア・窓には、種類・幅・高さごとに D1、W1… を付けます。記号は情報パレットで変えられます");
            }
            ui.separator();
            if table.rows.is_empty() {
                ui.label(if kind == Kind::Openings { "ドア・窓がありません" } else { "閉じた図形がありません" });
            } else {
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    egui::Grid::new("schedule_grid").striped(true).num_columns(table.head.len()).show(ui, |ui| {
                        for h in &table.head {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for row in table.rows.iter().chain(table.foot.iter()) {
                            for cell in row {
                                ui.label(cell);
                            }
                            ui.end_row();
                        }
                    });
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                csv = ui.add_enabled(!table.rows.is_empty(), egui::Button::new("CSVで書き出す…")).clicked();
                place = ui.add_enabled(!table.rows.is_empty(), egui::Button::new("図面に置く")).on_hover_text("画面の真ん中に、線と文字の表として置きます（あとから図形を変えても表は変わりません）").clicked();
            });
        });
        if !open {
            self.schedule = None;
        }
        if csv {
            let mut fd = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(format!("{}.csv", table.title));
            if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
                fd = fd.set_directory(dir);
            }
            if let Some(path) = fd.save_file() {
                if let Err(e) = std::fs::write(&path, to_csv(&table)) {
                    self.message = Some(format!("保存できませんでした: {e}"));
                }
            }
        }
        if place {
            let h = self.text_pt * crate::PT_MM * self.doc.scale;
            let mut shapes = table_shapes(&table, P::new(0.0, 0.0), h, self.doc.active_layer, self.doc.active_class);
            // 図面の右どなりに、上をそろえて置く（部屋の中に置くと室名と混ざるため）。図形がなければ画面の真ん中
            let drawing = self.doc.shapes.iter().filter(|s| self.doc.vis_of(s) != Vis::Hide).map(|s| s.bbox()).reduce(|a, b| a.union(b));
            if let Some(bb) = shapes.iter().map(|s| s.bbox()).reduce(|a, b| a.union(b)) {
                let (dx, dy) = match drawing {
                    Some(d) => (d.max.x + h * 4.0 - bb.min.x, d.max.y - bb.max.y),
                    None => (self.center.x - (bb.min.x + bb.max.x) / 2.0, self.center.y - (bb.min.y + bb.max.y) / 2.0),
                };
                shapes.iter_mut().for_each(|s| s.translate(dx, dy));
            }
            self.checkpoint();
            let first = self.doc.shapes.len();
            self.doc.shapes.extend(shapes);
            self.selected = (first..self.doc.shapes.len()).collect();
            self.tool = crate::Tool::Select;
            self.fit_all = true;
        }
    }
}
