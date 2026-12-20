// PowerKnot 試作3: 線と四角を描く、スナップ、拡大と移動、情報パレット
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod model;
mod nav;

const CLIP_MARK: &str = "PowerKnot図形:";

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use model::*;
use nav::*;
use std::path::{Path, PathBuf};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PowerKnot")
            .with_inner_size([1400.0, 860.0]),
        ..Default::default()
    };
    eframe::run_native(
        "powerknot",
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_theme(egui::Theme::Light);
            let mut app = App::new();
            // ファイルをダブルクリックして起動したときなど、渡されたファイルを開く
            for a in std::env::args().skip(1) {
                app.open_path(Path::new(&a));
            }
            Ok(Box::new(app))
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
    Circle,
    Arc,
    Rotate,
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
    marquee: Option<Pos2>, // 範囲選択の始点（画面座標）
    second: Option<P>,     // 3回クリックする道具（円弧、回転）の2点目
    snap_center: bool,
    rotate_by: f64,
    marquee_mods: (bool, bool), // ドラッグ中に見えた Shift, Alt
    moving_from: Option<P>,
    // 情報パレット
    ref_point: RefPoint,
    edit_mode: EditMode,
    new_weight: f64,
    // 表示用
    last_snap: Option<SnapKind>,
    cursor_mm: Option<P>,
    fit_all: bool,
    // 元に戻す・やり直し
    undo: Vec<Doc>,
    redo: Vec<Doc>,
    in_edit: bool,
    clipboard: Vec<Shape>,
    // Shift で描く角度の刻み
    angle_step: f64,
    move_origin: Option<P>,
    // 開いている図面（タブ）。active 番目の中身は App 本体が持っている
    path: Option<PathBuf>,
    title: String,
    dirty: bool,
    tabs: Vec<TabState>,
    active: usize,
    untitled_no: u32,
    pending_close: Option<usize>,
    confirm_quit: bool,
    quit_now: bool,
    message: Option<String>,
    shown_title: String,
    // レイヤ・クラス
    nav_tab: NavTab,
    name_dialog: Option<NameDialog>,
    delete_layer: Option<DeleteLayer>,
}

/// 裏に回っているタブの中身
#[derive(Default)]
struct TabState {
    doc: Doc,
    selected: Vec<usize>,
    center: P,
    zoom: f64,
    undo: Vec<Doc>,
    redo: Vec<Doc>,
    fit_all: bool,
    path: Option<PathBuf>,
    title: String,
    dirty: bool,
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
            marquee: None,
            second: None,
            snap_center: true,
            rotate_by: 90.0,
            marquee_mods: (false, false),
            moving_from: None,
            ref_point: RefPoint::default(),
            edit_mode: EditMode::Together,
            new_weight: 0.25,
            last_snap: None,
            cursor_mm: None,
            fit_all: true,
            undo: vec![],
            redo: vec![],
            in_edit: false,
            clipboard: vec![],
            angle_step: 45.0,
            move_origin: None,
            path: None,
            title: "見本".into(),
            dirty: false,
            tabs: vec![TabState::default()],
            active: 0,
            untitled_no: 1,
            pending_close: None,
            confirm_quit: false,
            quit_now: false,
            message: None,
            shown_title: String::new(),
            nav_tab: NavTab::default(),
            name_dialog: None,
            delete_layer: None,
        }
    }

    // ---------------- タブ ----------------

    fn take_state(&mut self) -> TabState {
        TabState {
            doc: std::mem::take(&mut self.doc),
            selected: std::mem::take(&mut self.selected),
            center: self.center,
            zoom: self.zoom,
            undo: std::mem::take(&mut self.undo),
            redo: std::mem::take(&mut self.redo),
            fit_all: self.fit_all,
            path: self.path.take(),
            title: std::mem::take(&mut self.title),
            dirty: self.dirty,
        }
    }

    fn put_state(&mut self, t: TabState) {
        self.doc = t.doc;
        self.selected = t.selected;
        self.center = t.center;
        self.zoom = if t.zoom > 0.0 { t.zoom } else { 0.12 };
        self.undo = t.undo;
        self.redo = t.redo;
        self.fit_all = t.fit_all;
        self.path = t.path;
        self.title = t.title;
        self.dirty = t.dirty;
        self.start = None;
        self.moving_from = None;
        self.move_origin = None;
        self.marquee = None;
        self.in_edit = false;
    }

    fn switch_to(&mut self, j: usize) {
        if j == self.active || j >= self.tabs.len() {
            return;
        }
        let cur = self.take_state();
        self.tabs[self.active] = cur;
        self.active = j;
        let t = std::mem::take(&mut self.tabs[j]);
        self.put_state(t);
    }

    fn new_tab(&mut self, doc: Doc, path: Option<PathBuf>, title: String) {
        let cur = self.take_state();
        self.tabs[self.active] = cur;
        self.tabs.push(TabState::default());
        self.active = self.tabs.len() - 1;
        self.put_state(TabState { doc, path, title, fit_all: true, zoom: 0.12, ..Default::default() });
    }

    fn new_untitled(&mut self) {
        self.untitled_no += 1;
        let t = format!("無題{}", self.untitled_no);
        self.new_tab(Doc::default(), None, t);
    }

    fn tab_title(&self, i: usize) -> (&str, bool) {
        if i == self.active {
            (&self.title, self.dirty)
        } else {
            (&self.tabs[i].title, self.tabs[i].dirty)
        }
    }

    /// 未保存なら確認を出し、そうでなければすぐ閉じる
    fn request_close(&mut self, i: usize) {
        if self.tab_title(i).1 {
            self.pending_close = Some(i);
        } else {
            self.close_tab(i);
        }
    }

    fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            // 最後の1枚は、空の無題に置き換える
            self.untitled_no += 1;
            let t = format!("無題{}", self.untitled_no);
            self.put_state(TabState { title: t, zoom: 0.12, fit_all: true, ..Default::default() });
            return;
        }
        if i == self.active {
            self.tabs.remove(i);
            self.active = i.min(self.tabs.len() - 1);
            let t = std::mem::take(&mut self.tabs[self.active]);
            self.put_state(t);
        } else {
            self.tabs.remove(i);
            if i < self.active {
                self.active -= 1;
            }
        }
    }

    // ---------------- 保存・開く ----------------

    /// 保存できたら true
    fn save(&mut self, save_as: bool) -> bool {
        let path = match (&self.path, save_as) {
            (Some(p), false) => p.clone(),
            _ => {
                let mut dlg = rfd::FileDialog::new()
                    .add_filter("PowerKnot 図面", &[FILE_EXT])
                    .set_file_name(format!("{}.{FILE_EXT}", self.title));
                if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
                    dlg = dlg.set_directory(dir);
                }
                match dlg.save_file() {
                    Some(mut p) => {
                        if p.extension().is_none() {
                            p.set_extension(FILE_EXT);
                        }
                        p
                    }
                    None => return false,
                }
            }
        };
        match std::fs::write(&path, self.doc.to_file_string()) {
            Ok(()) => {
                self.title = file_title(&path);
                self.path = Some(path);
                self.dirty = false;
                true
            }
            Err(e) => {
                self.message = Some(format!("保存できませんでした: {e}"));
                false
            }
        }
    }

    fn open_dialog(&mut self) {
        let dlg = rfd::FileDialog::new().add_filter("PowerKnot 図面", &[FILE_EXT]);
        if let Some(paths) = dlg.pick_files() {
            for p in paths {
                self.open_path(&p);
            }
        }
    }

    fn open_path(&mut self, p: &Path) {
        // すでに開いていれば、そのタブに切り替えるだけ
        let same = |q: &Option<PathBuf>| q.as_deref() == Some(p);
        if same(&self.path) {
            return;
        }
        if let Some(j) = self.tabs.iter().position(|t| same(&t.path)) {
            self.switch_to(j);
            return;
        }
        let text = match std::fs::read_to_string(p) {
            Ok(t) => t,
            Err(e) => {
                self.message = Some(format!("開けませんでした: {e}"));
                return;
            }
        };
        match Doc::from_file_str(&text) {
            Ok(doc) => {
                let title = file_title(p);
                // 今のタブが手を付けていない無題なら、そこに開く
                if self.path.is_none() && !self.dirty && self.doc.shapes.is_empty() {
                    self.put_state(TabState { doc, path: Some(p.to_path_buf()), title, fit_all: true, zoom: 0.12, ..Default::default() });
                } else {
                    self.new_tab(doc, Some(p.to_path_buf()), title);
                }
            }
            Err(e) => self.message = Some(format!("{}: {e}", p.display())),
        }
    }

    fn any_dirty(&self) -> bool {
        self.dirty || self.tabs.iter().enumerate().any(|(i, t)| i != self.active && t.dirty)
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let mut switch = None;
        let mut close = None;
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                for i in 0..self.tabs.len() {
                    let (t, dirty) = self.tab_title(i);
                    let label = if dirty { format!("● {t}") } else { t.to_owned() };
                    let hover = if i == self.active {
                        self.path.as_ref().map(|p| p.display().to_string())
                    } else {
                        self.tabs[i].path.as_ref().map(|p| p.display().to_string())
                    }
                    .unwrap_or_else(|| "まだ保存していません".into());
                    let r = ui.selectable_label(i == self.active, label).on_hover_text(hover);
                    if r.clicked() {
                        switch = Some(i);
                    }
                    if r.middle_clicked() {
                        close = Some(i);
                    }
                    if ui.small_button("×").on_hover_text("閉じる  Ctrl+W").clicked() {
                        close = Some(i);
                    }
                    ui.separator();
                }
                if ui.button("＋").on_hover_text("新規  Ctrl+N").clicked() {
                    self.new_untitled();
                }
            });
        });
        if let Some(i) = switch {
            self.switch_to(i);
        }
        if let Some(i) = close {
            self.request_close(i);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(i) = self.pending_close {
            let name = self.tab_title(i).0.to_owned();
            let mut choice = None;
            egui::Modal::new(egui::Id::unique("close_tab")).show(ctx, |ui| {
                ui.label(format!("「{name}」は保存されていません。保存しますか？"));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("保存する").clicked() {
                        choice = Some(0);
                    }
                    if ui.button("保存しない").clicked() {
                        choice = Some(1);
                    }
                    if ui.button("キャンセル").clicked() {
                        choice = Some(2);
                    }
                });
            });
            match choice {
                Some(0) => {
                    self.switch_to(i);
                    let i = self.active;
                    if self.save(false) {
                        self.close_tab(i);
                    }
                    self.pending_close = None;
                }
                Some(1) => {
                    self.close_tab(i);
                    self.pending_close = None;
                }
                Some(_) => self.pending_close = None,
                None => {}
            }
        }
        if self.confirm_quit {
            let mut choice = None;
            egui::Modal::new(egui::Id::unique("quit")).show(ctx, |ui| {
                ui.label("保存していない図面があります。保存せずに終了しますか？");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("保存せずに終了").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("キャンセル").clicked() {
                        choice = Some(false);
                    }
                });
            });
            match choice {
                Some(true) => {
                    self.quit_now = true;
                    self.confirm_quit = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Some(false) => self.confirm_quit = false,
                None => {}
            }
        }
        if let Some(msg) = self.message.clone() {
            let mut ok = false;
            egui::Modal::new(egui::Id::unique("msg")).show(ctx, |ui| {
                ui.label(msg);
                ui.add_space(8.0);
                ok = ui.button("OK").clicked();
            });
            if ok {
                self.message = None;
            }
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
                    SnapKind::End | SnapKind::Center | SnapKind::Quad => 0.0,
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
            if self.doc.vis_of(s) == Vis::Hide {
                continue; // 見えない図形には吸い付かない
            }
            for (p, k) in s.snap_points() {
                let on = match k {
                    SnapKind::End | SnapKind::Quad => self.snap_end,
                    SnapKind::Mid => self.snap_mid,
                    SnapKind::Center => self.snap_center,
                    SnapKind::Grid => false,
                };
                if on {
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

    /// クリックした点から作る図形（確定前の仮表示にも使う）
    fn make_geom(&self, a: P, second: Option<P>, b: P) -> Option<Geom> {
        match self.tool {
            Tool::Line => Some(Geom::Line { a, b }),
            Tool::Rect => Some(Geom::Rect { a, b }),
            Tool::Circle => Some(Geom::Circle { c: a, r: a.dist(b) }),
            Tool::Arc => {
                let s2 = second?;
                let r = a.dist(s2);
                let start = (s2.y - a.y).atan2(s2.x - a.x);
                let end = (b.y - a.y).atan2(b.x - a.x);
                let mut sweep = (end - start).rem_euclid(std::f64::consts::TAU);
                if sweep < 1e-9 {
                    sweep = std::f64::consts::TAU;
                }
                Some(Geom::Arc { c: a, r, start, sweep })
            }
            Tool::Select | Tool::Rotate => None,
        }
    }

    /// 道具ごとに必要なクリックの数
    fn clicks_needed(&self) -> usize {
        match self.tool {
            Tool::Arc | Tool::Rotate => 3,
            _ => 2,
        }
    }

    fn finish_shape(&mut self, a: P, b: P) {
        let second = self.second;
        self.start = None;
        self.second = None;
        if self.tool == Tool::Rotate {
            if let Some(r) = second {
                let ang = (b.y - a.y).atan2(b.x - a.x) - (r.y - a.y).atan2(r.x - a.x);
                self.rotate_selected(a, ang);
            }
            return;
        }
        if a.dist(b) < 1e-6 {
            return;
        }
        let Some(geom) = self.make_geom(a, second, b) else { return };
        self.checkpoint();
        self.doc.shapes.push(Shape { geom, weight: self.new_weight, layer: self.doc.active_layer, class: self.doc.active_class });
        self.selected = vec![self.doc.shapes.len() - 1];
    }

    fn selection_bbox(&self) -> Option<BBox> {
        self.selected.iter().map(|&i| self.doc.shapes[i].bbox()).reduce(|a, b| a.union(b))
    }

    fn rotate_selected(&mut self, c: P, ang: f64) {
        if self.selected.is_empty() || ang.abs() < 1e-12 {
            return;
        }
        self.checkpoint();
        for &i in &self.selected.clone() {
            self.doc.shapes[i].rotate_about(c, ang);
        }
    }

    /// 選んだ図形の外枠の中心で回す・反転する（加工メニュー）
    fn rotate_selected_center(&mut self, deg: f64) {
        if let Some(bb) = self.selection_bbox() {
            self.rotate_selected(bb.min.mid(bb.max), deg.to_radians());
        }
    }

    fn flip_selected(&mut self, horizontal: bool) {
        if let Some(bb) = self.selection_bbox() {
            self.checkpoint();
            let c = bb.min.mid(bb.max);
            for &i in &self.selected.clone() {
                let (sx, sy) = if horizontal { (-1.0, 1.0) } else { (1.0, -1.0) };
                self.doc.shapes[i].scale_about(c, sx, sy);
            }
        }
    }

    fn delete_selected(&mut self) {
        if self.selected.is_empty() {
            return;
        }
        self.checkpoint();
        let mut sel = self.selected.clone();
        sel.sort_unstable();
        for i in sel.into_iter().rev() {
            if i < self.doc.shapes.len() {
                self.doc.shapes.remove(i);
            }
        }
        self.selected.clear();
    }

    /// 図形を変える直前に呼ぶ。1回の操作（ドラッグや数値の入力）は1つの「元に戻す」にまとめる
    fn checkpoint(&mut self) {
        if !self.in_edit {
            self.undo.push(self.doc.clone());
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.in_edit = true;
        }
        self.dirty = true;
    }

    fn do_undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.doc, prev));
            self.after_history();
        }
    }

    fn do_redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.doc, next));
            self.after_history();
        }
    }

    fn after_history(&mut self) {
        self.dirty = true;
        self.prune_selection();
        self.start = None;
        self.moving_from = None;
        self.in_edit = false;
    }

    fn copy(&mut self, ctx: &egui::Context) {
        if self.selected.is_empty() {
            return;
        }
        self.clipboard = self.selected.iter().map(|&i| self.doc.shapes[i].clone()).collect();
        // 貼り付けの合図を受け取るため、OSのクリップボードにも目印を入れておく
        ctx.copy_text(format!("{CLIP_MARK}{}個", self.clipboard.len()));
    }

    fn cut(&mut self, ctx: &egui::Context) {
        self.copy(ctx);
        self.delete_selected();
    }

    /// 同じ位置に貼り付ける（Vectorworks と同じ）。offset は複製用
    fn paste(&mut self, offset: f64) {
        if self.clipboard.is_empty() {
            return;
        }
        self.checkpoint();
        let first = self.doc.shapes.len();
        for s in self.clipboard.clone() {
            let mut s = s;
            s.translate(offset, -offset);
            s.layer = self.doc.active_layer; // 貼り付けは作業中のレイヤへ
            self.doc.shapes.push(s);
        }
        self.selected = (first..self.doc.shapes.len()).collect();
    }

    fn duplicate(&mut self) {
        if self.selected.is_empty() {
            return;
        }
        let keep = std::mem::take(&mut self.clipboard);
        self.clipboard = self.selected.iter().map(|&i| self.doc.shapes[i].clone()).collect();
        self.paste(10.0 / self.zoom); // 画面上で10pxずらす
        self.clipboard = keep;
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input()
            || self.pending_close.is_some()
            || self.confirm_quit
            || self.message.is_some()
            || self.name_dialog.is_some()
            || self.delete_layer.is_some()
        {
            return; // 数値入力中や確認中はショートカットを効かせない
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
            if i.key_pressed(egui::Key::Num6) {
                self.tool = Tool::Circle;
            }
            if i.key_pressed(egui::Key::Num3) {
                self.tool = Tool::Arc;
            }
        });
        let (esc, del, all) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                cmd_key(i, egui::Key::A, false),
            )
        });
        let (undo, redo, dup) = ctx.input(|i| {
            (
                cmd_key(i, egui::Key::Z, false),
                cmd_key(i, egui::Key::Y, false) || cmd_key(i, egui::Key::Z, true),
                cmd_key(i, egui::Key::D, false),
            )
        });
        let (copy, cut, paste) = ctx.input(|i| {
            let mut r = (false, false, false);
            for e in &i.events {
                match e {
                    egui::Event::Copy => r.0 = true,
                    egui::Event::Cut => r.1 = true,
                    egui::Event::Paste(t) if t.starts_with(CLIP_MARK) => r.2 = true,
                    _ => {}
                }
            }
            r
        });
        let (new, open, save, save_as, close, next, prev) = ctx.input(|i| {
            (
                cmd_key(i, egui::Key::N, false),
                cmd_key(i, egui::Key::O, false),
                cmd_key(i, egui::Key::S, false),
                cmd_key(i, egui::Key::S, true),
                cmd_key(i, egui::Key::W, false),
                cmd_key(i, egui::Key::Tab, false),
                cmd_key(i, egui::Key::Tab, true),
            )
        });
        if new {
            self.new_untitled();
        }
        if open {
            self.open_dialog();
        }
        if save {
            self.save(false);
        }
        if save_as {
            self.save(true);
        }
        if close {
            self.request_close(self.active);
        }
        let n = self.tabs.len();
        if next && n > 1 {
            self.switch_to((self.active + 1) % n);
        }
        if prev && n > 1 {
            self.switch_to((self.active + n - 1) % n);
        }
        let (rl, rr) = ctx.input(|i| (cmd_key(i, egui::Key::L, false), cmd_key(i, egui::Key::L, true)));
        if rl {
            self.rotate_selected_center(90.0);
        }
        if rr {
            self.rotate_selected_center(-90.0);
        }
        if undo {
            self.do_undo();
        }
        if redo {
            self.do_redo();
        }
        if copy {
            self.copy(ctx);
        }
        if cut {
            self.cut(ctx);
        }
        if paste {
            self.paste(0.0);
        }
        if dup {
            self.duplicate();
        }
        if esc {
            if self.start.is_some() {
                self.start = None;
                self.second = None;
            } else {
                self.selected.clear();
            }
        }
        if del {
            self.delete_selected();
        }
        if all {
            self.selected = (0..self.doc.shapes.len()).filter(|&i| self.doc.editable(i)).collect();
        }
    }

    // ---------------- 画面の各部分 ----------------

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("ファイル", |ui| {
                if ui.add(egui::Button::new("新規").shortcut_text("Ctrl+N")).clicked() {
                    self.new_untitled();
                }
                if ui.add(egui::Button::new("開く…").shortcut_text("Ctrl+O")).clicked() {
                    self.open_dialog();
                }
                ui.separator();
                if ui.add(egui::Button::new("閉じる").shortcut_text("Ctrl+W")).clicked() {
                    self.request_close(self.active);
                }
                if ui.add(egui::Button::new("保存").shortcut_text("Ctrl+S")).clicked() {
                    self.save(false);
                }
                if ui.add(egui::Button::new("別名で保存…").shortcut_text("Ctrl+Shift+S")).clicked() {
                    self.save(true);
                }
                ui.separator();
                if ui.button("見本の図面を開く").clicked() {
                    self.new_tab(Doc::sample(), None, "見本".into());
                }
                ui.weak("PDF出力は次の段階で作ります");
            });
            ui.menu_button("編集", |ui| {
                let ctx = ui.ctx().clone();
                if ui.add_enabled(!self.undo.is_empty(), egui::Button::new("元に戻す").shortcut_text("Ctrl+Z")).clicked() {
                    self.do_undo();
                }
                if ui.add_enabled(!self.redo.is_empty(), egui::Button::new("やり直し").shortcut_text("Ctrl+Y")).clicked() {
                    self.do_redo();
                }
                ui.separator();
                if ui.add(egui::Button::new("カット").shortcut_text("Ctrl+X")).clicked() {
                    self.cut(&ctx);
                }
                if ui.add(egui::Button::new("コピー").shortcut_text("Ctrl+C")).clicked() {
                    self.copy(&ctx);
                }
                if ui.add(egui::Button::new("ペースト").shortcut_text("Ctrl+V")).clicked() {
                    self.paste(0.0);
                }
                if ui.add(egui::Button::new("複製").shortcut_text("Ctrl+D")).clicked() {
                    self.duplicate();
                }
                ui.separator();
                if ui.button("すべて選択  Ctrl+A").clicked() {
                    self.selected = (0..self.doc.shapes.len()).filter(|&i| self.doc.editable(i)).collect();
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
            ui.menu_button("加工", |ui| {
                let some = !self.selected.is_empty();
                if ui.add_enabled(some, egui::Button::new("左へ90°回転").shortcut_text("Ctrl+L")).clicked() {
                    self.rotate_selected_center(90.0);
                }
                if ui.add_enabled(some, egui::Button::new("右へ90°回転").shortcut_text("Ctrl+Shift+L")).clicked() {
                    self.rotate_selected_center(-90.0);
                }
                ui.separator();
                if ui.add_enabled(some, egui::Button::new("左右反転")).clicked() {
                    self.flip_selected(true);
                }
                if ui.add_enabled(some, egui::Button::new("上下反転")).clicked() {
                    self.flip_selected(false);
                }
            });
            for name in ["建築", "文字", "ツール", "ウインドウ", "ヘルプ"] {
                ui.add_enabled(false, egui::Button::new(name));
            }
        });
    }

    fn view_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            self.active_combos(ui);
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
        ui.selectable_value(&mut self.tool, Tool::Circle, "円            6");
        ui.selectable_value(&mut self.tool, Tool::Arc, "円弧          3");
        ui.add_space(8.0);
        ui.strong("加工");
        ui.add_space(4.0);
        ui.selectable_value(&mut self.tool, Tool::Rotate, "回転");
        if before != self.tool {
            self.start = None;
            self.second = None;
        }
        ui.add_space(12.0);
        ui.weak("寸法・文字は\n次の段階で追加");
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
        self.assign_combos(ui);
        if self.selected.is_empty() {
            return;
        }
        let first = &self.doc.shapes[self.selected[0]];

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
        // 回転: 向きのある図形1つなら今の角度を直接変える。それ以外は「回す角度」を入れて回す
        let single_angle = if self.selected.len() == 1 { self.doc.shapes[self.selected[0]].angle_deg() } else { None };
        let mut rot_delta: Option<f64> = None;
        ui.horizontal(|ui| {
            ui.label("回転");
            if let Some(cur) = single_angle {
                let mut v = cur;
                if ui.add(egui::DragValue::new(&mut v).speed(1.0).suffix("°").max_decimals(2)).changed() {
                    rot_delta = Some(v - cur);
                }
            } else {
                ui.add(egui::DragValue::new(&mut self.rotate_by).speed(1.0).suffix("°"));
                if ui.button("回す").on_hover_text("基準点を中心に、反時計回りに回します").clicked() {
                    rot_delta = Some(self.rotate_by);
                }
            }
        });

        if let Some(d) = rot_delta {
            self.rotate_selected(anchor, d.to_radians());
        }
        if size_changed || pos_changed {
            self.checkpoint();
            let sel = self.selected.clone();
            if together {
                let sx = if bb.w() > 1e-9 { w / bb.w() } else { 1.0 };
                let sy = if bb.h() > 1e-9 { h / bb.h() } else { 1.0 };
                let (dx, dy) = (x - anchor.x, y - anchor.y);
                for i in sel {
                    let s = &mut self.doc.shapes[i];
                    s.scale_about(anchor, sx, sy);
                    s.translate(dx, dy);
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
                self.checkpoint();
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
            ui.toggle_value(&mut self.snap_center, "中心");
            ui.toggle_value(&mut self.snap_grid, "グリッド");
            ui.add(egui::DragValue::new(&mut self.grid_mm).range(1.0..=100000.0).speed(5.0).prefix("間隔 ").suffix(" mm"));
            ui.separator();
            ui.label("Shiftの角度");
            ui.add(egui::DragValue::new(&mut self.angle_step).range(1.0..=90.0).speed(1.0).suffix("°"));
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
        for i in self.doc.draw_order() {
            let s = &self.doc.shapes[i];
            let vis = self.doc.vis_of(s);
            if vis == Vis::Hide {
                continue;
            }
            let sel = self.selected.contains(&i);
            let color = if sel {
                Color32::from_rgb(29, 78, 216)
            } else if vis == Vis::Gray {
                Color32::from_rgb(176, 184, 196)
            } else {
                Color32::from_rgb(15, 23, 42)
            };
            let px = ((s.weight * 4.0) as f32).max(1.0);
            self.paint_shape(&painter, rect, s, Stroke::new(px, color));
            if sel {
                let bb = s.bbox();
                for p in [bb.min, bb.max, P::new(bb.min.x, bb.max.y), P::new(bb.max.x, bb.min.y)] {
                    painter.rect_filled(Rect::from_center_size(self.to_screen(rect, p), Vec2::splat(7.0)), 0.0, color);
                }
            }
        }

        // カーソルとスナップ
        let hover = resp.hover_pos();
        let shift = ui.input(|i| i.modifiers.shift);
        let mut snap = hover.map(|h| self.snap(rect, h));
        // Shift: 線は垂直・水平・斜め（角度の刻み）、四角形は正方形
        let mut constrained = false;
        if let (Some(sn), Some(a), true) = (snap.as_mut(), self.start, shift) {
            sn.p = match self.tool {
                Tool::Rect => constrain_square(a, sn.p),
                _ => constrain_angle(a, sn.p, self.angle_step),
            };
            constrained = true;
        }
        if let (Some(sn), Some(o), true) = (snap.as_mut(), self.move_origin, shift) {
            sn.p = constrain_angle(o, sn.p, 90.0);
            constrained = true;
        }
        self.last_snap = snap.as_ref().and_then(|s| s.kind);
        self.cursor_mm = snap.as_ref().map(|s| s.p);

        let (pressed, released) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released()));
        let pan_mode = space;

        if let (Some(h), Some(sn)) = (hover, snap.as_ref()) {
            if !pan_mode {
                match self.tool {
                    Tool::Line | Tool::Rect | Tool::Circle | Tool::Arc | Tool::Rotate => {
                        if pressed {
                            if self.tool == Tool::Rotate && self.start.is_none() && self.selected.is_empty() {
                                self.message = Some("先に回す図形を選んでください（選択ツール X）".into());
                            } else {
                                match (self.start, self.second) {
                                    (None, _) => {
                                        self.start = Some(sn.p);
                                        self.press_screen = Some(h);
                                        self.press_started_shape = true;
                                    }
                                    (Some(a), None) if self.clicks_needed() == 3 => {
                                        if a.dist(sn.p) > 1e-6 {
                                            self.second = Some(sn.p);
                                        }
                                        self.press_started_shape = false;
                                    }
                                    (Some(a), _) => {
                                        self.finish_shape(a, sn.p);
                                        self.press_started_shape = false;
                                    }
                                }
                            }
                        } else if released {
                            // 2点で決まる図形は、押したままドラッグして離した場合もそこで確定
                            if let (Some(a), Some(ps)) = (self.start, self.press_screen) {
                                if self.press_started_shape && ps.distance(h) > 6.0 {
                                    if self.clicks_needed() == 2 {
                                        self.finish_shape(a, sn.p);
                                    } else if self.second.is_none() {
                                        self.second = Some(sn.p);
                                    }
                                }
                            }
                            self.press_started_shape = false;
                        }
                    }
                    Tool::Select => {
                        if pressed {
                            let raw = self.to_world(rect, h);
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
                                        self.move_origin = Some(sn.p);
                                    }
                                }
                                None => {
                                    if !shift {
                                        self.selected.clear();
                                    }
                                    self.marquee = Some(h); // 何もない所からのドラッグは範囲選択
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
                        self.checkpoint();
                        for &i in &self.selected {
                            self.doc.shapes[i].translate(dx, dy);
                        }
                        self.moving_from = Some(sn.p);
                    }
                }
            }

            // 作図中の仮の線と長さ
            if let Some(a) = self.start {
                let blue = Color32::from_rgb(29, 78, 216);
                let stroke = Stroke::new(1.0, blue);
                let guide = Stroke::new(1.0, Color32::from_rgba_unmultiplied(29, 78, 216, 110));
                let (sa, sp) = (self.to_screen(rect, a), self.to_screen(rect, sn.p));
                let deg = |p: P| (p.y - a.y).atan2(p.x - a.x).to_degrees();
                let txt = match (self.tool, self.second) {
                    (Tool::Rotate, None) => {
                        painter.line_segment([sa, sp], guide);
                        "基準にする向きをクリック".to_owned()
                    }
                    (Tool::Rotate, Some(r)) => {
                        painter.line_segment([sa, self.to_screen(rect, r)], guide);
                        painter.line_segment([sa, sp], stroke);
                        let ang = (sn.p.y - a.y).atan2(sn.p.x - a.x) - (r.y - a.y).atan2(r.x - a.x);
                        for &i in &self.selected {
                            let mut ghost = self.doc.shapes[i].clone();
                            ghost.rotate_about(a, ang);
                            self.paint_shape(&painter, rect, &ghost, guide);
                        }
                        let d = ang.to_degrees();
                        let d = (d + 180.0).rem_euclid(360.0) - 180.0;
                        format!("回転 {d:.1}°")
                    }
                    (Tool::Arc, None) => {
                        painter.line_segment([sa, sp], guide);
                        format!("半径 {:.0}  始まり {:.1}°", a.dist(sn.p), deg(sn.p))
                    }
                    _ => {
                        if let Some(geom) = self.make_geom(a, self.second, sn.p) {
                            let preview = Shape { geom, weight: 0.25, layer: 0, class: 0 };
                            self.paint_shape(&painter, rect, &preview, stroke);
                        }
                        match self.tool {
                            Tool::Rect => format!("幅 {:.0}  高さ {:.0}", (sn.p.x - a.x).abs(), (sn.p.y - a.y).abs()),
                            Tool::Circle => {
                                painter.line_segment([sa, sp], guide);
                                format!("半径 {:.0}  直径 {:.0}", a.dist(sn.p), a.dist(sn.p) * 2.0)
                            }
                            Tool::Arc => {
                                let s2 = self.second.unwrap();
                                let sweep = (deg(sn.p) - deg(s2)).rem_euclid(360.0);
                                format!("半径 {:.0}  開き {:.1}°", a.dist(s2), sweep)
                            }
                            _ => format!("長さ {:.0}  角度 {:.1}°", a.dist(sn.p), deg(sn.p)),
                        }
                    }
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
            if constrained {
                painter.text(h + Vec2::new(16.0, 34.0), Align2::LEFT_TOP, "Shift 固定", FontId::proportional(12.0), Color32::from_rgb(29, 78, 216));
            }
            // 十字カーソル: 白の縁取りの上に濃い線を重ね、白でも図形の上でも見えるようにする
            let cp = if self.start.is_some() || self.moving_from.is_some() { self.to_screen(rect, sn.p) } else { h };
            let halo = Stroke::new(3.0, Color32::from_rgba_unmultiplied(255, 255, 255, 220));
            let ink = Stroke::new(1.0, Color32::from_rgb(15, 23, 42));
            let arm = 18.0;
            for st in [halo, ink] {
                painter.line_segment([Pos2::new(rect.left(), cp.y), Pos2::new(rect.right(), cp.y)], Stroke::new(st.width * 0.5, st.color.gamma_multiply(0.5)));
                painter.line_segment([Pos2::new(cp.x, rect.top()), Pos2::new(cp.x, rect.bottom())], Stroke::new(st.width * 0.5, st.color.gamma_multiply(0.5)));
                painter.line_segment([cp - Vec2::new(arm, 0.0), cp + Vec2::new(arm, 0.0)], st);
                painter.line_segment([cp - Vec2::new(0.0, arm), cp + Vec2::new(0.0, arm)], st);
                painter.rect_stroke(Rect::from_center_size(cp, Vec2::splat(7.0)), 0.0, st, egui::StrokeKind::Middle);
            }
        }
        if released || !ui.input(|i| i.pointer.primary_down()) {
            self.moving_from = None;
            self.move_origin = None;
        }

        // 範囲選択: 囲んだ図形を選ぶ。Shiftで追加、Altで触れた図形も
        if let Some(m) = self.marquee {
            let (cur, down, shift_now, alt_now) = ui.input(|i| (i.pointer.latest_pos().unwrap_or(m), i.pointer.primary_down(), i.modifiers.shift, i.modifiers.alt));
            // 離した瞬間にキーも離れていることがあるので、ドラッグ中の状態を覚えておく
            if down {
                self.marquee_mods = (shift_now, alt_now);
            }
            let (shift, alt) = (self.marquee_mods.0 || shift_now, self.marquee_mods.1 || alt_now);
            let sr = Rect::from_two_pos(m, cur);
            if sr.width() > 3.0 || sr.height() > 3.0 {
                let blue = Color32::from_rgb(29, 78, 216);
                painter.rect_filled(sr, 0.0, Color32::from_rgba_unmultiplied(29, 78, 216, 24));
                painter.rect_stroke(sr, 0.0, Stroke::new(1.0, blue), egui::StrokeKind::Middle);
                let tip = if alt { "触れた図形も選択" } else { "囲んだ図形を選択（Altで触れた図形も）" };
                painter.text(sr.left_top() + Vec2::new(0.0, -4.0), Align2::LEFT_BOTTOM, tip, FontId::proportional(12.0), blue);
            }
            if released || !down {
                if sr.width() > 3.0 || sr.height() > 3.0 {
                    let bb = BBox::from_points(self.to_world(rect, m), self.to_world(rect, cur));
                    let hits = self.doc.in_box(bb, alt);
                    if !shift {
                        self.selected.clear();
                    }
                    for i in hits {
                        if !self.selected.contains(&i) {
                            self.selected.push(i);
                        }
                    }
                }
                self.marquee = None;
                self.marquee_mods = (false, false);
            }
        }

        let hint = match (self.tool, self.start.is_some()) {
            (Tool::Circle, false) => "クリックで中心。ドラッグかもう一度クリックで半径",
            (Tool::Circle, true) => "クリックで半径を決める。Escで取り消し",
            (Tool::Arc, false) => "クリックで中心 → 始まりの点 → 終わりの点（反時計回り）",
            (Tool::Arc, true) => "始まりの点、終わりの点の順にクリック。Shiftで角度を固定。Escで取り消し",
            (Tool::Rotate, false) => "選んだ図形を回します。クリックで回転の中心 → 基準の向き → 回したい向き",
            (Tool::Rotate, true) => "基準の向き、回したい向きの順にクリック。Shiftで角度を固定。Escで取り消し",
            (Tool::Select, _) => "クリックで選択（Shiftで追加）、何もない所からドラッグで範囲選択。図形のドラッグで移動。Deleteで削除",
            (_, false) => "クリックで始点。ホイールで拡大縮小、中ボタンかスペース＋ドラッグで移動",
            (_, true) => "クリックで終点。Shiftで垂直・水平・斜め（四角形は正方形）。Escで取り消し",
        };
        painter.text(rect.left_top() + Vec2::new(10.0, 8.0), Align2::LEFT_TOP, hint, FontId::proportional(13.0), Color32::from_rgb(71, 85, 105));
        if hover.is_some() {
            // OSのカーソルは隠し、上で描いた十字カーソルだけを見せる
            ui.ctx().set_cursor_icon(if pan_mode { egui::CursorIcon::Grab } else { egui::CursorIcon::None });
        }
    }

    /// 図形を1つ描く。円と円弧は拡大しても角ばらないように画面の大きさに合わせて細かく描く
    fn paint_shape(&self, painter: &egui::Painter, rect: Rect, s: &Shape, stroke: Stroke) {
        match &s.geom {
            Geom::Circle { c, r } => {
                painter.circle_stroke(self.to_screen(rect, *c), (*r * self.zoom) as f32, stroke);
            }
            Geom::Arc { c, r, start, sweep } => {
                let n = ((r * self.zoom * sweep / 4.0) as usize).clamp(8, 1440);
                let pts: Vec<Pos2> = arc_points(*c, *r, *start, *sweep, n).into_iter().map(|p| self.to_screen(rect, p)).collect();
                painter.add(egui::Shape::line(pts, stroke));
            }
            _ => {
                for (a, b) in s.segments() {
                    painter.line_segment([self.to_screen(rect, a), self.to_screen(rect, b)], stroke);
                }
            }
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

fn file_title(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "図面".into())
}

/// Ctrl（Macは⌘）＋キー。押した瞬間の修飾キーで判定する
fn cmd_key(i: &egui::InputState, key: egui::Key, shift: bool) -> bool {
    i.events.iter().any(|e| {
        matches!(e, egui::Event::Key { key: k, pressed: true, modifiers, .. }
            if *k == key && modifiers.command && modifiers.shift == shift)
    })
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // マウスを離し、数値入力も終わったら、次の変更は新しい「元に戻す」にする
        if !ctx.input(|i| i.pointer.any_down()) && !ctx.egui_wants_keyboard_input() {
            self.in_edit = false;
        }
        self.handle_keys(&ctx);

        // ファイルをウインドウに落とすと開く
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        for p in dropped {
            self.open_path(&p);
        }
        // 未保存のまま終了しようとしたら確認
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_now && self.any_dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_quit = true;
        }
        let want = format!("{}{} - PowerKnot", if self.dirty { "● " } else { "" }, self.title);
        if want != self.shown_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(want.clone()));
            self.shown_title = want;
        }

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("viewbar").show(ui, |ui| self.view_bar(ui));
        egui::Panel::top("tabs").show(ui, |ui| self.tab_bar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("tools").exact_size(140.0).show(ui, |ui| self.tool_palette(ui));
        egui::Panel::right("palettes").exact_size(300.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("palettes_scroll").show(ui, |ui| {
                self.info_palette(ui);
                ui.add_space(10.0);
                ui.separator();
                self.attr_palette(ui);
                ui.add_space(10.0);
                ui.separator();
                self.nav_palette(ui);
            });
        });
        egui::CentralPanel::no_frame().show(ui, |ui| self.canvas(ui));
        self.dialogs(&ctx);
        self.nav_dialogs(&ctx);
    }
}
