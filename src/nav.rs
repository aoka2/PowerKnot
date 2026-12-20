//! レイヤとクラスの画面（表示バーの切り替え、情報パレットの割り当て、ナビゲーションパレット）

use crate::model::*;
use crate::App;
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum NavTab {
    #[default]
    Class,
    DesignLayer,
    SheetLayer,
    Viewport,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Layer,
    Class,
}

/// 名前を入れる小さな画面
pub struct NameDialog {
    pub kind: Kind,
    /// None なら新しく作る、Some なら名前を変える
    pub target: Option<u32>,
    pub text: String,
    /// 新しく作ったら、選んでいる図形をそこへ移す（情報パレットから作ったとき）
    pub assign_selected: bool,
    pub focus_once: bool,
}

pub struct DeleteLayer {
    pub id: u32,
    pub count: usize,
}

fn vis_button(ui: &mut egui::Ui, vis: Vis) -> bool {
    let (txt, tip) = match vis {
        Vis::Show => ("◉", "表示（クリックでグレー）"),
        Vis::Gray => ("◐", "グレー表示（クリックで非表示）"),
        Vis::Hide => ("○", "非表示（クリックで表示）"),
    };
    ui.add(egui::Button::new(txt).min_size(egui::vec2(24.0, 20.0))).on_hover_text(tip).clicked()
}

impl App {
    /// 選んでいる図形のうち、もう触れないもの（別レイヤ、非表示クラスなど）を外す
    pub(crate) fn prune_selection(&mut self) {
        let doc = &self.doc;
        self.selected.retain(|&i| i < doc.shapes.len() && doc.editable(i));
    }

    /// 表示バー: 作業中のレイヤとクラス
    pub(crate) fn active_combos(&mut self, ui: &mut egui::Ui) {
        ui.label("レイヤ");
        let mut al = self.doc.active_layer;
        egui::ComboBox::from_id_salt("active_layer")
            .selected_text(self.doc.layer_name(al).to_owned())
            .show_ui(ui, |ui| {
                for l in self.doc.layers.iter().rev() {
                    ui.selectable_value(&mut al, l.id, &l.name);
                }
            });
        if al != self.doc.active_layer {
            self.doc.active_layer = al;
            self.prune_selection();
        }
        ui.label("クラス");
        let mut ac = self.doc.active_class;
        egui::ComboBox::from_id_salt("active_class")
            .selected_text(self.doc.class_name(ac).to_owned())
            .show_ui(ui, |ui| {
                for c in &self.doc.classes {
                    ui.selectable_value(&mut ac, c.id, &c.name);
                }
            })
            .response
            .on_hover_text("これから描く図形のクラス");
        self.doc.active_class = ac;
    }

    /// 情報パレット: 選んだ図形のクラスとレイヤを変える
    pub(crate) fn assign_combos(&mut self, ui: &mut egui::Ui) {
        let sel = self.selected.clone();
        let first = &self.doc.shapes[sel[0]];
        let same_class = sel.iter().all(|&i| self.doc.shapes[i].class == first.class);
        let same_layer = sel.iter().all(|&i| self.doc.shapes[i].layer == first.layer);
        let class_txt = if same_class { self.doc.class_name(first.class).to_owned() } else { "（いろいろ）".into() };
        let layer_txt = if same_layer { self.doc.layer_name(first.layer).to_owned() } else { "（いろいろ）".into() };
        let mut new_class: Option<u32> = None;
        let mut new_layer: Option<u32> = None;
        let mut make: Option<Kind> = None;
        egui::Grid::new("assign").num_columns(2).show(ui, |ui| {
            ui.label("クラス");
            egui::ComboBox::from_id_salt("assign_class").width(170.0).selected_text(class_txt).show_ui(ui, |ui| {
                for c in &self.doc.classes {
                    if ui.selectable_label(same_class && c.id == first.class, &c.name).clicked() {
                        new_class = Some(c.id);
                    }
                }
                ui.separator();
                if ui.button("新しいクラス…").clicked() {
                    make = Some(Kind::Class);
                }
            });
            ui.end_row();
            ui.label("レイヤ");
            egui::ComboBox::from_id_salt("assign_layer").width(170.0).selected_text(layer_txt).show_ui(ui, |ui| {
                for l in self.doc.layers.iter().rev() {
                    if ui.selectable_label(same_layer && l.id == first.layer, &l.name).clicked() {
                        new_layer = Some(l.id);
                    }
                }
                ui.separator();
                if ui.button("新しいレイヤ…").clicked() {
                    make = Some(Kind::Layer);
                }
            });
            ui.end_row();
        });
        if let Some(c) = new_class {
            self.checkpoint();
            for &i in &sel {
                self.doc.shapes[i].class = c;
            }
            self.prune_selection();
        }
        if let Some(l) = new_layer {
            self.checkpoint();
            for &i in &sel {
                self.doc.shapes[i].layer = l;
            }
            // 別のレイヤへ移した図形は、作業中のレイヤでないので選択から外れる
            self.prune_selection();
        }
        if let Some(kind) = make {
            self.open_name_dialog(kind, None, true);
        }
    }

    pub(crate) fn open_name_dialog(&mut self, kind: Kind, target: Option<u32>, assign_selected: bool) {
        let text = match (kind, target) {
            (Kind::Layer, Some(id)) => self.doc.layer_name(id).to_owned(),
            (Kind::Class, Some(id)) => self.doc.class_name(id).to_owned(),
            (Kind::Layer, None) => format!("デザインレイヤ-{}", self.doc.layers.len() + 1),
            (Kind::Class, None) => format!("クラス-{}", self.doc.classes.len()),
        };
        self.name_dialog = Some(NameDialog { kind, target, text, assign_selected, focus_once: true });
    }

    fn name_taken(&self, kind: Kind, name: &str, except: Option<u32>) -> bool {
        match kind {
            Kind::Layer => self.doc.layers.iter().any(|l| l.name == name && Some(l.id) != except),
            Kind::Class => self.doc.classes.iter().any(|c| c.name == name && Some(c.id) != except),
        }
    }

    /// 名前の入力画面とレイヤ削除の確認（毎フレーム呼ぶ）
    pub(crate) fn nav_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(mut d) = self.name_dialog.take() {
            let mut done: Option<bool> = None;
            let name = d.text.trim().to_owned();
            let taken = self.name_taken(d.kind, &name, d.target);
            egui::Modal::new(egui::Id::unique("name_dialog")).show(ctx, |ui| {
                let what = if d.kind == Kind::Layer { "レイヤ" } else { "クラス" };
                ui.label(if d.target.is_some() { format!("{what}の名前を変える") } else { format!("新しい{what}") });
                let r = ui.add(egui::TextEdit::singleline(&mut d.text).desired_width(240.0));
                if d.focus_once {
                    r.request_focus();
                    d.focus_once = false;
                }
                if taken {
                    ui.colored_label(egui::Color32::from_rgb(194, 65, 12), "同じ名前がすでにあります");
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    let ok_enabled = !name.is_empty() && !taken;
                    if ui.add_enabled(ok_enabled, egui::Button::new("OK")).clicked() || (enter && ok_enabled) {
                        done = Some(true);
                    }
                    if ui.button("キャンセル").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        done = Some(false);
                    }
                });
            });
            match done {
                Some(true) => self.apply_name(d.kind, d.target, name, d.assign_selected),
                Some(false) => {}
                None => self.name_dialog = Some(d),
            }
        }
        if let Some(del) = self.delete_layer.take() {
            let mut done: Option<bool> = None;
            let name = self.doc.layer_name(del.id).to_owned();
            egui::Modal::new(egui::Id::unique("delete_layer")).show(ctx, |ui| {
                ui.label(format!("レイヤ「{name}」を削除すると、上にある図形 {} 個も消えます。", del.count));
                ui.horizontal(|ui| {
                    if ui.button("削除する").clicked() {
                        done = Some(true);
                    }
                    if ui.button("キャンセル").clicked() {
                        done = Some(false);
                    }
                });
            });
            match done {
                Some(true) => self.remove_layer(del.id),
                Some(false) => {}
                None => self.delete_layer = Some(del),
            }
        }
    }

    fn apply_name(&mut self, kind: Kind, target: Option<u32>, name: String, assign: bool) {
        self.checkpoint();
        match (kind, target) {
            (Kind::Layer, Some(id)) => {
                if let Some(l) = self.doc.layers.iter_mut().find(|l| l.id == id) {
                    l.name = name;
                }
            }
            (Kind::Class, Some(id)) => {
                if let Some(c) = self.doc.classes.iter_mut().find(|c| c.id == id) {
                    c.name = name;
                }
            }
            (Kind::Layer, None) => {
                let id = self.doc.new_layer_id();
                self.doc.layers.push(Layer { id, name, vis: Vis::Show });
                if assign {
                    // 情報パレットから作ったときは図形を移すだけで、作業中のレイヤは変えない（Vectorworks と同じ）
                    for &i in &self.selected {
                        self.doc.shapes[i].layer = id;
                    }
                    self.prune_selection();
                } else {
                    self.doc.active_layer = id;
                    self.selected.clear();
                }
            }
            (Kind::Class, None) => {
                let id = self.doc.new_class_id();
                self.doc.classes.push(Class { id, name, vis: Vis::Show });
                if assign {
                    for &i in &self.selected {
                        self.doc.shapes[i].class = id;
                    }
                } else {
                    self.doc.active_class = id;
                }
            }
        }
    }

    fn remove_layer(&mut self, id: u32) {
        if self.doc.layers.len() <= 1 {
            return;
        }
        self.checkpoint();
        self.selected.clear();
        self.doc.shapes.retain(|s| s.layer != id);
        self.doc.layers.retain(|l| l.id != id);
        if self.doc.active_layer == id {
            self.doc.active_layer = self.doc.layers.last().unwrap().id;
        }
    }

    fn remove_class(&mut self, id: u32) {
        if id == 0 {
            return;
        }
        self.checkpoint();
        // クラスを消しても図形は残し、「一般」に戻す
        for s in &mut self.doc.shapes {
            if s.class == id {
                s.class = 0;
            }
        }
        self.doc.classes.retain(|c| c.id != id);
        if self.doc.active_class == id {
            self.doc.active_class = 0;
        }
    }

    /// ナビゲーションパレット
    pub(crate) fn nav_palette(&mut self, ui: &mut egui::Ui) {
        ui.strong("ナビゲーション");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().button_padding.x = 4.0;
            ui.selectable_value(&mut self.nav_tab, NavTab::Class, "クラス");
            ui.selectable_value(&mut self.nav_tab, NavTab::DesignLayer, "デザインレイヤ");
            ui.selectable_value(&mut self.nav_tab, NavTab::SheetLayer, "シートレイヤ");
            ui.selectable_value(&mut self.nav_tab, NavTab::Viewport, "ビューポート");
        });
        ui.add_space(4.0);
        match self.nav_tab {
            NavTab::Class => self.class_list(ui),
            NavTab::DesignLayer => self.layer_list(ui),
            NavTab::SheetLayer | NavTab::Viewport => {
                ui.weak("シートレイヤとビューポートは、ステップ3で作ります");
            }
        }
    }

    fn class_list(&mut self, ui: &mut egui::Ui) {
        let mut set_vis: Option<(u32, Vis)> = None;
        let mut set_active: Option<u32> = None;
        let mut rename: Option<u32> = None;
        let mut remove: Option<u32> = None;
        egui::ScrollArea::vertical().id_salt("classes").max_height(220.0).show(ui, |ui| {
            for c in &self.doc.classes {
                let count = self.doc.shapes.iter().filter(|s| s.class == c.id).count();
                ui.horizontal(|ui| {
                    if vis_button(ui, c.vis) {
                        set_vis = Some((c.id, c.vis.next()));
                    }
                    let active = c.id == self.doc.active_class;
                    let r = ui.selectable_label(active, &c.name).on_hover_text("クリックで作業中のクラスにする。右クリックで名前の変更・削除");
                    if r.clicked() {
                        set_active = Some(c.id);
                    }
                    if r.double_clicked() {
                        rename = Some(c.id);
                    }
                    r.context_menu(|ui| {
                        if ui.button("名前を変える…").clicked() {
                            rename = Some(c.id);
                        }
                        if ui.add_enabled(c.id != 0, egui::Button::new("削除（図形は「一般」に戻す）")).clicked() {
                            remove = Some(c.id);
                        }
                    });
                    ui.weak(format!("{count}"));
                });
            }
        });
        if ui.button("＋ 新しいクラス").clicked() {
            self.open_name_dialog(Kind::Class, None, false);
        }
        if let Some((id, v)) = set_vis {
            self.checkpoint();
            if let Some(c) = self.doc.classes.iter_mut().find(|c| c.id == id) {
                c.vis = v;
            }
            self.prune_selection();
        }
        if let Some(id) = set_active {
            self.doc.active_class = id;
        }
        if let Some(id) = rename {
            self.open_name_dialog(Kind::Class, Some(id), false);
        }
        if let Some(id) = remove {
            self.remove_class(id);
        }
    }

    fn layer_list(&mut self, ui: &mut egui::Ui) {
        let mut set_vis: Option<(u32, Vis)> = None;
        let mut set_active: Option<u32> = None;
        let mut rename: Option<u32> = None;
        let mut remove: Option<u32> = None;
        let mut mv: Option<(usize, isize)> = None;
        let n = self.doc.layers.len();
        egui::ScrollArea::vertical().id_salt("layers").max_height(220.0).show(ui, |ui| {
            // 上にあるレイヤほど手前
            for (idx, l) in self.doc.layers.iter().enumerate().rev() {
                let count = self.doc.shapes.iter().filter(|s| s.layer == l.id).count();
                let active = l.id == self.doc.active_layer;
                ui.horizontal(|ui| {
                    // 作業中のレイヤはいつも見える
                    if active {
                        ui.add_enabled(false, egui::Button::new("◉").min_size(egui::vec2(24.0, 20.0)))
                            .on_disabled_hover_text("作業中のレイヤはいつも表示されます");
                    } else if vis_button(ui, l.vis) {
                        set_vis = Some((l.id, l.vis.next()));
                    }
                    let label = if active { format!("{}（作業中）", l.name) } else { l.name.clone() };
                    let r = ui.selectable_label(active, label).on_hover_text("クリックで作業中のレイヤにする。右クリックで並べ替え・名前の変更・削除");
                    if r.clicked() {
                        set_active = Some(l.id);
                    }
                    if r.double_clicked() {
                        rename = Some(l.id);
                    }
                    r.context_menu(|ui| {
                        if ui.add_enabled(idx + 1 < n, egui::Button::new("ひとつ上へ")).clicked() {
                            mv = Some((idx, 1));
                        }
                        if ui.add_enabled(idx > 0, egui::Button::new("ひとつ下へ")).clicked() {
                            mv = Some((idx, -1));
                        }
                        ui.separator();
                        if ui.button("名前を変える…").clicked() {
                            rename = Some(l.id);
                        }
                        if ui.add_enabled(n > 1, egui::Button::new("削除…")).clicked() {
                            remove = Some(l.id);
                        }
                    });
                    ui.weak(format!("{count}"));
                });
            }
        });
        if ui.button("＋ 新しいデザインレイヤ").clicked() {
            self.open_name_dialog(Kind::Layer, None, false);
        }
        if let Some((id, v)) = set_vis {
            self.checkpoint();
            if let Some(l) = self.doc.layers.iter_mut().find(|l| l.id == id) {
                l.vis = v;
            }
        }
        if let Some(id) = set_active {
            self.doc.active_layer = id;
            self.prune_selection();
        }
        if let Some(id) = rename {
            self.open_name_dialog(Kind::Layer, Some(id), false);
        }
        if let Some((idx, dir)) = mv {
            let j = (idx as isize + dir) as usize;
            self.checkpoint();
            self.doc.layers.swap(idx, j);
        }
        if let Some(id) = remove {
            let count = self.doc.shapes.iter().filter(|s| s.layer == id).count();
            if count == 0 {
                self.remove_layer(id);
            } else {
                self.delete_layer = Some(DeleteLayer { id, count });
            }
        }
    }
}
