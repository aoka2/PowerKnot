// PowerKnot: 2D製図ソフトの試作（画面）
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod arch;
mod arch_ui;
mod dxf;
mod edit;
mod edit_ui;
mod model;
mod nav;
mod pdf;
mod schedule;
mod schedule_ui;
mod sheet;
mod sheet_ui;
mod symbol;
mod symbol_ui;

const CLIP_MARK: &str = "PowerKnot図形:";

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use model::*;
use nav::*;
use sheet_ui::*;
use symbol_ui::*;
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
const FONT_CANDIDATES: [&str; 6] = [
    r"C:\Windows\Fonts\meiryo.ttc",
    r"C:\Windows\Fonts\YuGothM.ttc",
    r"C:\Windows\Fonts\msgothic.ttc",
    "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
];

/// PCの日本語フォントのデータ
fn jp_font_bytes() -> Option<Vec<u8>> {
    FONT_CANDIDATES.iter().find_map(|p| std::fs::read(p).ok())
}

fn setup_fonts(ctx: &egui::Context) {
    for path in FONT_CANDIDATES {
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
    Text,
    Dim,
    Leader,
    /// シンボルを置く（App::sym_tool のシンボル）
    Symbol,
    /// 壁（クリックで続けて描く）
    Wall,
    /// ドア・窓（App::open_kind）
    Opening,
    /// 多角形（閉じた形）と折れ線
    Polygon,
    Polyline,
    /// オフセット・トリム・結合（2本の線を角でつなぐ）
    Offset,
    Trim,
    Join,
    /// 隅の丸めと面取り（2本の線の角）
    Fillet,
    Chamfer,
}

/// 寸法ツールの種類
#[derive(Clone, Copy, PartialEq, Eq)]
enum DimMode {
    /// 縦横寸法: カーソルの位置で水平か垂直かを決める
    Constrained,
    /// 斜め寸法: 2点を結ぶ向きで測る
    Aligned,
}

/// 図面の上で文字を打っているところ
struct TextEditor {
    at: P,
    /// 引出線を作っているときは矢印の先と折れ点
    leader: Option<(P, P)>,
    /// 今ある図形の文字を直しているとき
    target: Option<usize>,
    buf: String,
    focus: bool,
}

/// 縮尺の候補
const SCALES: [f64; 10] = [1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 50.0, 100.0, 200.0, 500.0];
/// 1ポイント = 0.3528 mm
const PT_MM: f64 = 0.3528;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditMode {
    Together,
    Each,
}

/// 複数選んだときの外枠のつまみをドラッグ中
struct GroupDrag {
    k: usize,                // つまみの番号（group_handles の順）
    anchor: P,               // 反対側の固定する点
    from: P,                 // 押したときのつまみの位置
    orig: Vec<(usize, Shape)>, // 押したときの図形（毎回ここから拡大縮小して誤差をためない）
}

/// 外枠の8つのつまみ。左下から反時計回りに角・辺の中点が交互に並ぶ。反対側は (k + 4) % 8
fn group_handles(bb: BBox) -> [P; 8] {
    let c = bb.min.mid(bb.max);
    [
        P::new(bb.min.x, bb.min.y),
        P::new(c.x, bb.min.y),
        P::new(bb.max.x, bb.min.y),
        P::new(bb.max.x, c.y),
        P::new(bb.max.x, bb.max.y),
        P::new(c.x, bb.max.y),
        P::new(bb.min.x, bb.max.y),
        P::new(bb.min.x, c.y),
    ]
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
    snap_inter: bool,
    snap_on: bool,
    rotate_by: f64,
    marquee_mods: (bool, bool), // ドラッグ中に見えた Shift, Alt
    moving_from: Option<P>,
    /// つまみをドラッグ中（図形の番号、つまみの番号）
    drag_handle: Option<(usize, usize)>,
    group_drag: Option<GroupDrag>,
    // 情報パレット
    ref_point: RefPoint,
    edit_mode: EditMode,
    new_weight: f64,
    new_style: Style,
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
    // 文字と寸法
    dim_mode: DimMode,
    text_pt: f64,
    text_edit: Option<TextEditor>,
    // PDF
    pdf_dialog: Option<PdfDialog>,
    pdf_paper: pdf::Paper,
    pdf_landscape: bool,
    // シートレイヤ
    view: View,
    saved_design_view: (P, f64),
    sheet_fit: bool,
    sheet_sel: Option<u32>,
    sheet_drag: Option<SheetDrag>,
    sheet_dialog: Option<SheetDialog>,
    delete_sheet: Option<DeleteSheet>,
    /// 線種・ハッチングの長さ（紙の上の mm）を、描いている座標の長さに直す倍率
    paint_k: f64,
    // シンボル
    sym_tool: Option<u32>,
    sym_angle: f64,
    sym_dialog: Option<SymDialog>,
    sym_edit: Option<SymEdit>,
    clip_symbols: Vec<symbol::SymbolDef>,
    // 壁・ドア・窓
    wall_t: f64,
    wall_fill: bool,
    open_kind: arch::OpeningKind,
    open_w: f64,
    open_hinge: bool,
    // 多角形・折れ線で置いた点、オフセットの距離、結合の1本目
    poly_pts: Vec<P>,
    offset_d: f64,
    join_first: Option<(usize, P)>,
    fillet_r: f64,
    chamfer_d: f64,
    // 建具表・面積表
    schedule: Option<schedule::Kind>,
    area_class: Option<u32>,
}

struct PdfDialog {
    paper: pdf::Paper,
    landscape: bool,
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
            snap_inter: true,
            snap_on: true,
            rotate_by: 90.0,
            marquee_mods: (false, false),
            moving_from: None,
            drag_handle: None,
            group_drag: None,
            ref_point: RefPoint::default(),
            edit_mode: EditMode::Together,
            new_weight: 0.25,
            new_style: Style::default(),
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
            dim_mode: DimMode::Constrained,
            text_pt: 10.0,
            text_edit: None,
            pdf_dialog: None,
            pdf_paper: pdf::Paper::A3,
            pdf_landscape: true,
            view: View::Design,
            saved_design_view: (P::new(0.0, 0.0), 0.12),
            sheet_fit: false,
            sheet_sel: None,
            sheet_drag: None,
            sheet_dialog: None,
            delete_sheet: None,
            paint_k: 100.0,
            sym_tool: None,
            sym_angle: 0.0,
            sym_dialog: None,
            sym_edit: None,
            clip_symbols: vec![],
            wall_t: 150.0,
            wall_fill: true,
            open_kind: arch::OpeningKind::Door,
            open_w: 800.0,
            open_hinge: false,
            poly_pts: vec![],
            offset_d: 100.0,
            join_first: None,
            fillet_r: 300.0,
            chamfer_d: 300.0,
            schedule: None,
            area_class: None,
            nav_tab: NavTab::default(),
            name_dialog: None,
            delete_layer: None,
        }
    }

    // ---------------- タブ ----------------

    fn take_state(&mut self) -> TabState {
        self.finish_symbol_edit();
        self.text_edit = None;
        self.leave_sheet();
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
        self.finish_symbol_edit();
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
        let dlg = rfd::FileDialog::new().add_filter("PowerKnot 図面・DXF", &[FILE_EXT, "dxf", "DXF"]).add_filter("PowerKnot 図面", &[FILE_EXT]).add_filter("DXF", &["dxf", "DXF"]);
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
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dxf")) {
            self.import_dxf(p, false); // DXF は新しいタブに読み込む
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
        let mut near: Vec<(P, P)> = vec![];
        let mut consider = |p: P, k: SnapKind| {
            let d = p.dist(raw);
            if d <= tol_mm {
                // 同じくらいの距離なら 端点 > 中点 > グリッド を優先
                let rank = match k {
                    SnapKind::End | SnapKind::Center | SnapKind::Quad => 0.0,
                    SnapKind::Inter => 0.1,
                    SnapKind::Mid => 0.3,
                    SnapKind::On => 0.5,
                    SnapKind::Grid => 0.6,
                };
                let score = d + rank * tol_mm;
                if best.map_or(true, |(_, _, s)| score < s) {
                    best = Some((p, k, score));
                }
            }
        };
        for (i, s) in self.doc.shapes.iter().enumerate() {
            if ((self.moving_from.is_some() || self.group_drag.is_some()) && self.selected.contains(&i)) || self.drag_handle.is_some_and(|(j, _)| j == i) {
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
                    SnapKind::Grid | SnapKind::Inter | SnapKind::On => false,
                };
                if on {
                    consider(p, k);
                }
            }
            // 交点と線上のために、カーソルの近くを通る線を集める（文字・寸法・引出線は除く）
            if (self.snap_inter || self.snap_on) && !matches!(s.geom, Geom::Text { .. } | Geom::Dim { .. } | Geom::Leader { .. }) {
                let bb = s.bbox();
                if raw.x >= bb.min.x - tol_mm && raw.x <= bb.max.x + tol_mm && raw.y >= bb.min.y - tol_mm && raw.y <= bb.max.y + tol_mm {
                    near.extend(s.segments().into_iter().filter(|&(a, b)| dist_to_segment(raw, a, b) <= tol_mm));
                }
            }
        }
        if self.snap_inter {
            for (k, &(a, b)) in near.iter().enumerate() {
                for &(c, d) in &near[k + 1..] {
                    if let Some(x) = segment_intersection(a, b, c, d) {
                        consider(x, SnapKind::Inter);
                    }
                }
            }
        }
        if self.snap_on {
            for &(a, b) in &near {
                consider(closest_on_segment(raw, a, b), SnapKind::On);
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
            Tool::Dim => {
                let s2 = second?;
                Some(Geom::Dim { a, b: s2, p: b, dir: self.dim_dir(a, s2, b), h: self.text_h() })
            }
            Tool::Leader => Some(Geom::Leader { a, b, text: String::new(), h: self.text_h() }),
            Tool::Wall => Some(Geom::Wall { a, b, t: self.wall_t, cache: Default::default() }),
            _ => None,
        }
    }

    /// 新しく作る文字の高さ（図面上の mm）
    fn text_h(&self) -> f64 {
        self.text_pt * PT_MM * self.doc.scale
    }

    /// 寸法を測る向き。縦横寸法は、寸法線を置く点 c が2点の上下にあれば水平、左右にあれば垂直
    fn dim_dir(&self, a: P, b: P, c: P) -> f64 {
        if self.dim_mode == DimMode::Aligned {
            return (b.y - a.y).atan2(b.x - a.x);
        }
        let out = |v: f64, lo: f64, hi: f64| if v < lo { lo - v } else if v > hi { v - hi } else { 0.0 };
        let ox = out(c.x, a.x.min(b.x), a.x.max(b.x));
        let oy = out(c.y, a.y.min(b.y), a.y.max(b.y));
        let horizontal = if ox == 0.0 && oy == 0.0 { (b.x - a.x).abs() >= (b.y - a.y).abs() } else { oy >= ox };
        if horizontal { 0.0 } else { std::f64::consts::FRAC_PI_2 }
    }

    /// 文字入力を終える。中身が空なら作らない（今ある文字なら消す）
    fn commit_text(&mut self) {
        let Some(ed) = self.text_edit.take() else { return };
        let text = ed.buf.trim_end_matches('\n').to_owned();
        if let Some(i) = ed.target {
            if i >= self.doc.shapes.len() {
                return;
            }
            self.checkpoint();
            if text.trim().is_empty() {
                self.doc.shapes.remove(i);
                self.selected.clear();
            } else {
                match &mut self.doc.shapes[i].geom {
                    Geom::Text { text: t, .. } | Geom::Leader { text: t, .. } => *t = text,
                    _ => {}
                }
            }
            self.in_edit = false;
            return;
        }
        if text.trim().is_empty() {
            return;
        }
        let h = self.text_h();
        let geom = match ed.leader {
            Some((a, b)) => Geom::Leader { a, b, text, h },
            None => Geom::Text { p: ed.at, text, h, angle: 0.0 },
        };
        self.checkpoint();
        self.doc.shapes.push(Shape { geom, weight: self.new_weight.min(0.18), layer: self.doc.active_layer, class: self.doc.active_class, style: self.new_style });
        self.selected = vec![self.doc.shapes.len() - 1];
        self.in_edit = false;
    }

    /// 選択ツールでダブルクリックした文字を直す
    fn edit_existing_text(&mut self, i: usize) {
        let (at, buf) = match &self.doc.shapes[i].geom {
            Geom::Text { p, text, .. } => (*p, text.clone()),
            Geom::Leader { a, b, text, h } => (leader_parts(*a, *b, text, *h).1, text.clone()),
            Geom::Symbol { id, .. } => {
                // シンボルはダブルクリックで中身の編集へ
                let id = *id;
                self.enter_symbol_edit(id);
                return;
            }
            _ => return,
        };
        self.text_edit = Some(TextEditor { at, leader: None, target: Some(i), buf, focus: true });
    }

    /// 道具ごとに必要なクリックの数
    fn clicks_needed(&self) -> usize {
        match self.tool {
            Tool::Arc | Tool::Rotate | Tool::Dim => 3,
            Tool::Text => 1,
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
        if self.tool == Tool::Leader {
            // 2点目を決めたら、続けて文字を打つ
            let (_, tl) = leader_parts(a, b, "", self.text_h());
            self.text_edit = Some(TextEditor { at: tl, leader: Some((a, b)), target: None, buf: String::new(), focus: true });
            return;
        }
        let Some(geom) = self.make_geom(a, second, b) else { return };
        let weight = if self.tool == Tool::Dim { self.new_weight.min(0.13) } else { self.new_weight };
        let mut style = self.new_style;
        if self.tool == Tool::Wall && self.wall_fill {
            style.fill = FillKind::Solid;
            style.fill_color = [200, 200, 200];
        }
        self.checkpoint();
        self.doc.shapes.push(Shape { geom, weight, layer: self.doc.active_layer, class: self.doc.active_class, style });
        self.selected = vec![self.doc.shapes.len() - 1];
        if self.tool == Tool::Wall {
            // 壁は続けて描く（ダブルクリックか Esc で終わり）
            self.start = Some(b);
            self.press_screen = None;
        }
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
        self.text_edit = None;
        self.drag_handle = None;
        self.group_drag = None;
    }

    fn copy(&mut self, ctx: &egui::Context) {
        if self.selected.is_empty() {
            return;
        }
        self.clipboard = self.selected.iter().map(|&i| self.doc.shapes[i].clone()).collect();
        self.clip_symbols = self.doc.symbols_used_by(&self.clipboard);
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
        // 使っているシンボルは、この図面に無ければ定義ごと持ってくる（同じ名前があればそれを使う）
        let mut clip = self.clipboard.clone();
        let defs = self.clip_symbols.clone();
        self.doc.adopt_symbols(&defs, &mut clip);
        for s in clip {
            let mut s = s;
            s.translate(offset, -offset);
            s.layer = self.doc.active_layer; // 貼り付けは作業中のレイヤへ
            if self.doc.class(s.class).is_none() {
                s.class = self.doc.active_class; // よその図面のクラスは、作業中のクラスにする
            }
            self.doc.shapes.push(s);
        }
        self.selected = (first..self.doc.shapes.len()).collect();
    }

    fn duplicate(&mut self) {
        if self.selected.is_empty() {
            return;
        }
        let keep = std::mem::take(&mut self.clipboard);
        let keep_defs = std::mem::take(&mut self.clip_symbols);
        self.clipboard = self.selected.iter().map(|&i| self.doc.shapes[i].clone()).collect();
        self.clip_symbols = self.doc.symbols_used_by(&self.clipboard);
        self.paste(10.0 / self.zoom); // 画面上で10pxずらす
        self.clipboard = keep;
        self.clip_symbols = keep_defs;
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input()
            || self.pending_close.is_some()
            || self.pdf_dialog.is_some()
            || self.sheet_dialog.is_some()
            || self.delete_sheet.is_some()
            || self.confirm_quit
            || self.message.is_some()
            || self.name_dialog.is_some()
            || self.delete_layer.is_some()
            || self.sym_dialog.is_some()
        {
            return; // 数値入力中や確認中はショートカットを効かせない
        }
        let in_sheet = self.in_sheet().is_some();
        let before = self.tool;
        // 道具のキー。修飾キーは押した瞬間のものを見る（Alt+1 を取りこぼさないように）
        let mut pick_opening: Option<bool> = None;
        let mut sym_key = false;
        ctx.input(|i| {
            for e in &i.events {
                let egui::Event::Key { key, pressed: true, modifiers, .. } = e else { continue };
                if modifiers.command || in_sheet {
                    continue;
                }
                if modifiers.alt && modifiers.shift {
                    match key {
                        egui::Key::D => pick_opening = Some(false),
                        egui::Key::W => pick_opening = Some(true),
                        egui::Key::L => self.tool = Tool::Trim,
                        _ => {}
                    }
                    continue;
                }
                // Shift+-（日本語キーボードでは = になることもある）でオフセット
                if modifiers.shift && !modifiers.alt && matches!(key, egui::Key::Minus | egui::Key::Equals) {
                    self.tool = Tool::Offset;
                    continue;
                }
                let t = match (key, modifiers.alt) {
                    (egui::Key::Num1, true) => Tool::Leader,
                    (egui::Key::Num7, true) => Tool::Chamfer,
                    (egui::Key::Num0, true) => {
                        sym_key = true;
                        continue;
                    }
                    (_, true) => continue,
                    (egui::Key::Num1, _) => Tool::Text,
                    (egui::Key::N, _) => Tool::Dim,
                    (egui::Key::X, _) => Tool::Select,
                    (egui::Key::Num2, _) => Tool::Line,
                    (egui::Key::Num4, _) => Tool::Rect,
                    (egui::Key::Num6, _) => Tool::Circle,
                    (egui::Key::Num3, _) => Tool::Arc,
                    (egui::Key::Num9, _) => Tool::Wall,
                    (egui::Key::Num8, _) => Tool::Polygon,
                    (egui::Key::Num5, _) => Tool::Polyline,
                    (egui::Key::Num7, _) => Tool::Fillet,
                    (egui::Key::Semicolon, _) => Tool::Join,
                    _ => continue,
                };
                self.tool = t;
            }
        });
        if let Some(window) = pick_opening {
            self.pick_opening_tool(window);
        }
        if sym_key && !self.doc.symbols.is_empty() {
            if self.sym_tool.and_then(|id| self.doc.symbol(id)).is_none() {
                self.sym_tool = self.doc.symbols.first().map(|d| d.id);
            }
            self.tool = Tool::Symbol;
        }
        if before != self.tool {
            self.start = None;
            self.second = None;
        }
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
        if in_sheet {
            // シートレイヤでは、元に戻す・やり直し・ビューポートの削除と選択の解除だけ
            if undo {
                self.do_undo();
            }
            if redo {
                self.do_redo();
            }
            if del {
                self.delete_viewport();
            }
            if esc {
                self.sheet_sel = None;
            }
            return;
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
        let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        if enter && matches!(self.tool, Tool::Polygon | Tool::Polyline) {
            self.finish_poly(self.tool == Tool::Polygon);
        }
        if esc {
            if !self.poly_pts.is_empty() || self.join_first.is_some() {
                self.poly_pts.clear();
                self.join_first = None;
            } else if self.start.is_some() {
                self.start = None;
                self.second = None;
            } else if self.tool == Tool::Symbol {
                self.tool = Tool::Select;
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
                ui.separator();
                if ui.button("DXFを読み込む…").on_hover_text("今の図面に、新しいデザインレイヤとして読み込みます").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("DXF", &["dxf", "DXF"]).pick_file() {
                        self.import_dxf(&p, true);
                    }
                }
                if ui.button("DXFで書き出す…").clicked() {
                    self.export_dxf();
                }
                if ui.button("PDFで書き出す…").clicked() {
                    if self.in_sheet().is_some() {
                        self.export_sheet_pdf(); // シートレイヤはその用紙のまま書き出す
                    } else {
                        self.finish_symbol_edit();
                        self.pdf_dialog = Some(PdfDialog { paper: self.pdf_paper, landscape: self.pdf_landscape });
                    }
                }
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
                ui.separator();
                if ui.add_enabled(some, egui::Button::new("シンボル登録…")).clicked() {
                    self.open_symbol_dialog();
                }
                let has_sym = self.selected.iter().any(|&i| matches!(self.doc.shapes.get(i).map(|s| &s.geom), Some(Geom::Symbol { .. })));
                if ui.add_enabled(has_sym, egui::Button::new("分解")).on_hover_text("シンボルを中身の図形にばらします").clicked() {
                    self.explode_selected();
                }
            });
            ui.menu_button("建築", |ui| {
                if ui.add(egui::Button::new("壁").shortcut_text("9")).clicked() {
                    self.tool = Tool::Wall;
                    self.start = None;
                }
                if ui.add(egui::Button::new("ドア").shortcut_text("Alt+Shift+D")).clicked() {
                    self.pick_opening_tool(false);
                }
                if ui.add(egui::Button::new("窓").shortcut_text("Alt+Shift+W")).clicked() {
                    self.pick_opening_tool(true);
                }
            });
            ui.menu_button("ツール", |ui| {
                if ui.button("建具表…").clicked() {
                    self.finish_symbol_edit();
                    self.schedule = Some(schedule::Kind::Openings);
                }
                if ui.button("面積表…").clicked() {
                    self.finish_symbol_edit();
                    self.schedule = Some(schedule::Kind::Areas);
                }
            });
            for name in ["文字", "ウインドウ", "ヘルプ"] {
                ui.add_enabled(false, egui::Button::new(name));
            }
        });
    }

    fn view_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            self.active_combos(ui);
            ui.separator();
            ui.label("縮尺");
            let cur = self.doc.scale;
            let mut pick = cur;
            egui::ComboBox::from_id_salt("scale")
                .selected_text(format!("1:{}", cur))
                .width(70.0)
                .show_ui(ui, |ui| {
                    for sc in SCALES {
                        ui.selectable_value(&mut pick, sc, format!("1:{sc}"));
                    }
                })
                .response
                .on_hover_text("縮尺を変えても、文字と寸法の数字は紙の上で同じ大きさのまま");
            if pick != cur {
                self.checkpoint();
                self.doc.set_scale(pick);
                self.in_edit = false;
            }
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
        ui.selectable_value(&mut self.tool, Tool::Polygon, "多角形        8");
        ui.selectable_value(&mut self.tool, Tool::Polyline, "折れ線        5");
        ui.add_space(8.0);
        ui.strong("加工");
        ui.add_space(4.0);
        ui.selectable_value(&mut self.tool, Tool::Rotate, "回転");
        ui.selectable_value(&mut self.tool, Tool::Offset, "オフセット Shift+-");
        if self.tool == Tool::Offset {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label("距離");
                ui.add(egui::DragValue::new(&mut self.offset_d).speed(5.0).range(0.1..=1e6).suffix(" mm"));
            });
        }
        ui.selectable_value(&mut self.tool, Tool::Trim, "トリム Alt+Shift+L");
        ui.selectable_value(&mut self.tool, Tool::Join, "結合          ;");
        ui.selectable_value(&mut self.tool, Tool::Fillet, "隅の丸め      7");
        if self.tool == Tool::Fillet {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label("半径");
                ui.add(egui::DragValue::new(&mut self.fillet_r).speed(5.0).range(0.1..=1e6).suffix(" mm"));
            });
        }
        ui.selectable_value(&mut self.tool, Tool::Chamfer, "面取り   Alt+7");
        if self.tool == Tool::Chamfer {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label("距離");
                ui.add(egui::DragValue::new(&mut self.chamfer_d).speed(5.0).range(0.1..=1e6).suffix(" mm"));
            });
        }
        ui.add_space(8.0);
        ui.strong("注釈");
        ui.add_space(4.0);
        ui.selectable_value(&mut self.tool, Tool::Text, "文字          1");
        ui.selectable_value(&mut self.tool, Tool::Dim, "寸法          N");
        if self.tool == Tool::Dim {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.selectable_value(&mut self.dim_mode, DimMode::Constrained, "縦横").on_hover_text("水平か垂直に測る");
                ui.selectable_value(&mut self.dim_mode, DimMode::Aligned, "斜め").on_hover_text("2点を結ぶ向きで測る");
            });
        }
        ui.selectable_value(&mut self.tool, Tool::Leader, "引出線   Alt+1");
        ui.add_space(8.0);
        ui.strong("建築");
        ui.add_space(4.0);
        ui.selectable_value(&mut self.tool, Tool::Wall, "壁            9");
        if self.tool == Tool::Wall {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label("厚さ");
                ui.add(egui::DragValue::new(&mut self.wall_t).speed(5.0).range(10.0..=2000.0).suffix(" mm"));
            });
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.checkbox(&mut self.wall_fill, "灰色で塗る");
            });
        }
        let is_door = self.tool == Tool::Opening && !self.open_kind.is_window();
        let is_win = self.tool == Tool::Opening && self.open_kind.is_window();
        if ui.add(egui::Button::selectable(is_door, "ドア   Alt+Shift+D")).clicked() {
            self.pick_opening_tool(false);
        }
        if ui.add(egui::Button::selectable(is_win, "窓     Alt+Shift+W")).clicked() {
            self.pick_opening_tool(true);
        }
        if self.tool == Tool::Opening {
            let win = self.open_kind.is_window();
            for k in arch::OpeningKind::ALL.into_iter().filter(|k| k.is_window() == win) {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    if ui.selectable_label(self.open_kind == k, k.label()).clicked() && self.open_kind != k {
                        self.open_kind = k;
                        self.open_w = k.default_width();
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label("幅");
                ui.add(egui::DragValue::new(&mut self.open_w).speed(10.0).range(100.0..=10000.0).suffix(" mm"));
            });
            if !win {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.checkbox(&mut self.open_hinge, "吊元を右に");
                });
            }
        }
        ui.add_space(8.0);
        ui.strong("部品");
        ui.add_space(4.0);
        let can = !self.doc.symbols.is_empty();
        if ui.add_enabled(can, egui::Button::selectable(self.tool == Tool::Symbol, "シンボルを置く")).on_hover_text("リソース（右下）で置くシンボルを選びます").clicked() {
            if self.sym_tool.and_then(|id| self.doc.symbol(id)).is_none() {
                self.sym_tool = self.doc.symbols.first().map(|d| d.id);
            }
            self.tool = Tool::Symbol;
        }
        if before != self.tool {
            self.start = None;
            self.second = None;
        }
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
        if let (1, Geom::Symbol { id, .. }) = (self.selected.len(), &self.doc.shapes[self.selected[0]].geom) {
            let id = *id;
            let name = self.doc.symbol(id).map_or("?".to_owned(), |d| d.name.clone());
            ui.horizontal(|ui| {
                ui.label(format!("シンボル「{name}」"));
                if ui.small_button("中身を編集").clicked() {
                    self.enter_symbol_edit(id);
                }
                if ui.small_button("分解").on_hover_text("中身の図形にばらします").clicked() {
                    self.explode_selected();
                }
            });
            if self.selected.is_empty() {
                return;
            }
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

        // 文字・寸法・引出線だけを選んでいるときは「大きさ」の代わりに中身を見せる
        let only_ann = self
            .selected
            .iter()
            .all(|&i| matches!(self.doc.shapes[i].geom, Geom::Text { .. } | Geom::Dim { .. } | Geom::Leader { .. }));
        let only_arch = self.selected.iter().all(|&i| matches!(self.doc.shapes[i].geom, Geom::Wall { .. } | Geom::Opening { .. }));
        let mut size_changed = false;
        if only_ann {
            self.annotation_info(ui);
        } else if only_arch {
            self.arch_info(ui);
            if self.selected.is_empty() {
                return;
            }
        } else {
            ui.separator();
            ui.strong("大きさ");
            egui::Grid::new("size").num_columns(2).show(ui, |ui| {
                ui.label("幅");
                size_changed |= ui.add(egui::DragValue::new(&mut w).speed(5.0).range(0.0..=1e7).suffix(" mm")).changed();
                ui.end_row();
                ui.label("高さ");
                size_changed |= ui.add(egui::DragValue::new(&mut h).speed(5.0).range(0.0..=1e7).suffix(" mm")).changed();
                ui.end_row();
            });
        }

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

    /// 情報パレット: 文字の中身、寸法の値
    fn annotation_info(&mut self, ui: &mut egui::Ui) {
        if self.selected.len() != 1 {
            return;
        }
        let i = self.selected[0];
        ui.separator();
        match &self.doc.shapes[i].geom {
            Geom::Text { text, .. } | Geom::Leader { text, .. } => {
                ui.strong("文字");
                let mut t = text.clone();
                let r = ui.add(egui::TextEdit::multiline(&mut t).desired_rows(2).desired_width(f32::INFINITY));
                if r.changed() && !t.trim().is_empty() {
                    self.checkpoint();
                    if let Geom::Text { text, .. } | Geom::Leader { text, .. } = &mut self.doc.shapes[i].geom {
                        *text = t;
                    }
                }
                ui.weak("図面の文字はダブルクリックでも直せます");
            }
            Geom::Dim { a, b, p, dir, h } => {
                let d = dim_parts(*a, *b, *p, *dir, *h);
                ui.strong("寸法");
                let kind = {
                    let deg = dir.to_degrees().rem_euclid(180.0);
                    if deg.abs() < 1e-6 || (deg - 180.0).abs() < 1e-6 {
                        "水平"
                    } else if (deg - 90.0).abs() < 1e-6 {
                        "垂直"
                    } else {
                        "斜め"
                    }
                };
                egui::Grid::new("dim").num_columns(2).show(ui, |ui| {
                    ui.label("長さ");
                    ui.label(format!("{} mm", dim_label(d.value)));
                    ui.end_row();
                    ui.label("向き");
                    ui.label(kind);
                    ui.end_row();
                });
                ui.weak("測った図形を動かしたら、寸法も選んで一緒に動かしてください（連動は後で）");
            }
            _ => {}
        }
    }

    /// 線の色・線種・塗り。選んでいる図形があればそれを変え、なければ次に描く図形に使う
    fn style_controls(&mut self, ui: &mut egui::Ui) {
        const LINE_COLORS: [([u8; 3], &str); 7] = [
            ([0, 0, 0], "黒"),
            ([128, 128, 128], "灰"),
            ([220, 38, 38], "赤"),
            ([37, 99, 235], "青"),
            ([22, 163, 74], "緑"),
            ([234, 88, 12], "橙"),
            ([146, 100, 60], "茶"),
        ];
        const FILL_COLORS: [([u8; 3], &str); 8] = [
            ([210, 210, 210], "薄い灰"),
            ([160, 160, 160], "灰"),
            ([255, 255, 255], "白"),
            ([191, 219, 254], "薄い青"),
            ([187, 247, 208], "薄い緑"),
            ([254, 240, 138], "薄い黄"),
            ([254, 202, 202], "薄い赤"),
            ([0, 0, 0], "黒"),
        ];
        let before = match self.selected.first() {
            Some(&i) => self.doc.shapes[i].style,
            None => self.new_style,
        };
        let mut st = before;
        let swatches = |ui: &mut egui::Ui, cur: &mut [u8; 3], list: &[([u8; 3], &str)]| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (c, name) in list {
                    let on = cur == c;
                    let b = egui::Button::new("")
                        .fill(Color32::from_rgb(c[0], c[1], c[2]))
                        .stroke(if on { Stroke::new(2.5, Color32::from_rgb(29, 78, 216)) } else { Stroke::new(1.0, Color32::from_gray(150)) })
                        .min_size(Vec2::splat(18.0));
                    if ui.add(b).on_hover_text(*name).clicked() {
                        *cur = *c;
                    }
                }
            });
        };
        ui.horizontal(|ui| {
            ui.label("線種");
            egui::ComboBox::from_id_salt("dash").selected_text(st.dash.label()).show_ui(ui, |ui| {
                for d in Dash::ALL {
                    ui.selectable_value(&mut st.dash, d, d.label());
                }
            });
        });
        ui.label("線の色");
        swatches(ui, &mut st.color, &LINE_COLORS);
        ui.horizontal(|ui| {
            ui.label("塗り");
            egui::ComboBox::from_id_salt("fill").selected_text(st.fill.label()).show_ui(ui, |ui| {
                for f in FillKind::ALL {
                    ui.selectable_value(&mut st.fill, f, f.label());
                }
            });
        });
        if st.fill != FillKind::None {
            ui.label(if st.fill == FillKind::Solid { "塗りの色" } else { "ハッチングの色" });
            swatches(ui, &mut st.fill_color, &FILL_COLORS);
        }
        if self.selected.iter().any(|&i| self.doc.shapes[i].outline().is_none()) && st.fill != FillKind::None {
            ui.weak("塗りは四角形・円・閉じた多角形だけに付きます");
        }
        if st != before {
            if self.selected.is_empty() {
                self.new_style = st;
            } else {
                // 変えた項目だけを、選んでいる図形すべてに当てる
                self.checkpoint();
                for &i in &self.selected.clone() {
                    let s = &mut self.doc.shapes[i].style;
                    if st.color != before.color {
                        s.color = st.color;
                    }
                    if st.dash != before.dash {
                        s.dash = st.dash;
                    }
                    if st.fill != before.fill {
                        s.fill = st.fill;
                    }
                    if st.fill_color != before.fill_color {
                        s.fill_color = st.fill_color;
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
        // 文字の大きさ（ポイント、紙の上で）。選んでいる文字・寸法があればそれを変える
        let ann: Vec<usize> = self
            .selected
            .iter()
            .copied()
            .filter(|&i| matches!(self.doc.shapes[i].geom, Geom::Text { .. } | Geom::Dim { .. } | Geom::Leader { .. }))
            .collect();
        let to_pt = |h: f64, sc: f64| h / (PT_MM * sc);
        let mut pt = match ann.first().map(|&i| &self.doc.shapes[i].geom) {
            Some(Geom::Text { h, .. } | Geom::Dim { h, .. } | Geom::Leader { h, .. }) => (to_pt(*h, self.doc.scale) * 10.0).round() / 10.0,
            _ => self.text_pt,
        };
        let before_pt = pt;
        ui.horizontal(|ui| {
            ui.label("文字の大きさ");
            ui.add(egui::DragValue::new(&mut pt).range(1.0..=500.0).speed(0.2).max_decimals(1).suffix(" pt"));
            egui::ComboBox::from_id_salt("pt").selected_text("").width(20.0).show_ui(ui, |ui| {
                for v in [6.0, 7.0, 8.0, 9.0, 10.0, 12.0, 14.0, 18.0, 24.0, 36.0] {
                    ui.selectable_value(&mut pt, v, format!("{v} pt"));
                }
            });
        });
        if pt != before_pt {
            if ann.is_empty() {
                self.text_pt = pt;
            } else {
                self.checkpoint();
                let h_new = pt * PT_MM * self.doc.scale;
                for i in ann {
                    if let Geom::Text { h, .. } | Geom::Dim { h, .. } | Geom::Leader { h, .. } = &mut self.doc.shapes[i].geom {
                        *h = h_new;
                    }
                }
            }
        }
        self.style_controls(ui);
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("スナップ");
            ui.toggle_value(&mut self.snap_end, "端点");
            ui.toggle_value(&mut self.snap_mid, "中点");
            ui.toggle_value(&mut self.snap_center, "中心");
            ui.toggle_value(&mut self.snap_inter, "交点");
            ui.toggle_value(&mut self.snap_on, "線上");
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
        self.paint_k = self.doc.scale;
        // 道具を替えたら、途中の点や1本目の線は捨てる
        if !matches!(self.tool, Tool::Polygon | Tool::Polyline) {
            self.poly_pts.clear();
        }
        if !matches!(self.tool, Tool::Join | Tool::Fillet | Tool::Chamfer) {
            self.join_first = None;
        }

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
            let blue = Color32::from_rgb(29, 78, 216);
            self.paint_full(&painter, rect, s, vis, sel.then_some(blue), &|w| ((w * 4.0) as f32).max(1.0), &|p| self.doc.vis_of(p));
            let color = blue;
            if sel {
                if self.selected.len() == 1 && self.tool == Tool::Select {
                    // 1つだけ選んでいるときは形を変えるつまみ（白い四角）
                    for p in s.handles() {
                        let r = Rect::from_center_size(self.to_screen(rect, p), Vec2::splat(9.0));
                        painter.rect_filled(r, 0.0, Color32::WHITE);
                        painter.rect_stroke(r, 0.0, Stroke::new(1.5, color), egui::StrokeKind::Middle);
                    }
                } else if self.tool != Tool::Select || self.selected.len() == 1 {
                    let bb = s.bbox();
                    for p in [bb.min, bb.max, P::new(bb.min.x, bb.max.y), P::new(bb.max.x, bb.min.y)] {
                        painter.rect_filled(Rect::from_center_size(self.to_screen(rect, p), Vec2::splat(7.0)), 0.0, color);
                    }
                }
            }
        }

        // 複数選んでいるときは、全体の外枠に8つのつまみ。ドラッグで全体を拡大縮小する
        if self.selected.len() > 1 && self.tool == Tool::Select {
            if let Some(bb) = self.selection_bbox() {
                let blue = Color32::from_rgb(29, 78, 216);
                let r = Rect::from_two_pos(self.to_screen(rect, bb.min), self.to_screen(rect, bb.max));
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, blue.gamma_multiply(0.6)), egui::StrokeKind::Middle);
                for p in group_handles(bb) {
                    let r = Rect::from_center_size(self.to_screen(rect, p), Vec2::splat(9.0));
                    painter.rect_filled(r, 0.0, Color32::WHITE);
                    painter.rect_stroke(r, 0.0, Stroke::new(1.5, blue), egui::StrokeKind::Middle);
                }
            }
        }

        if self.sym_edit.is_some() {
            self.paint_insertion_mark(&painter, rect);
        }

        // カーソルとスナップ
        let hover = resp.hover_pos();
        let shift = ui.input(|i| i.modifiers.shift);
        let mut snap = hover.map(|h| self.snap(rect, h));
        // Shift: 線は垂直・水平・斜め（角度の刻み）、四角形は正方形
        let mut constrained = false;
        if let (Some(sn), Some(a), true) = (snap.as_mut(), self.start.or(self.poly_pts.last().copied()), shift) {
            sn.p = match self.tool {
                Tool::Rect => constrain_square(a, sn.p),
                _ => constrain_angle(a, sn.p, self.angle_step),
            };
            constrained = true;
        }
        let handle_anchor = self.drag_handle.and_then(|(i, k)| self.doc.shapes.get(i).and_then(|s| s.handle_anchor(k)));
        if let (Some(sn), Some(o), true) = (snap.as_mut(), handle_anchor, shift) {
            sn.p = constrain_angle(o, sn.p, self.angle_step);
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
        // 文字を打っている途中で図面をクリックしたら、その文字を確定する（そのクリックでは何も始めない）
        let pressed = if pressed && hover.is_some() && self.text_edit.is_some() {
            self.commit_text();
            false
        } else {
            pressed
        };
        if resp.double_clicked() && self.tool == Tool::Select {
            if let Some(h) = hover {
                if let Some(i) = self.doc.hit(self.to_world(rect, h), 6.0 / self.zoom) {
                    self.moving_from = None;
                    self.move_origin = None;
                    self.edit_existing_text(i);
                }
            }
        }

        if let (Some(h), Some(sn)) = (hover, snap.as_ref()) {
            if !pan_mode {
                match self.tool {
                    Tool::Symbol => {
                        if pressed {
                            self.place_symbol(sn.p);
                        }
                    }
                    Tool::Text => {
                        if pressed {
                            self.text_edit = Some(TextEditor { at: sn.p, leader: None, target: None, buf: String::new(), focus: true });
                        }
                    }
                    Tool::Polygon | Tool::Polyline => {
                        if pressed {
                            let close_tol = self.snap_px as f64 / self.zoom;
                            let closing = self.tool == Tool::Polygon && self.poly_pts.len() >= 3 && self.poly_pts[0].dist(sn.p) <= close_tol;
                            let repeat = self.poly_pts.last().is_some_and(|q| q.dist(sn.p) < 1e-6);
                            if closing || repeat {
                                // 始点をクリックで閉じる、同じ点をもう一度（ダブルクリック）で終わり
                                self.finish_poly(self.tool == Tool::Polygon);
                            } else {
                                self.poly_pts.push(sn.p);
                            }
                        }
                    }
                    Tool::Offset | Tool::Trim | Tool::Join | Tool::Fillet | Tool::Chamfer => {
                        if pressed {
                            let raw = self.to_world(rect, h);
                            self.edit_click(raw);
                        }
                    }
                    Tool::Opening => {
                        if pressed {
                            let s = self.opening_at(sn.p);
                            self.checkpoint();
                            self.doc.shapes.push(s);
                            self.selected = vec![self.doc.shapes.len() - 1];
                        }
                    }
                    Tool::Line | Tool::Rect | Tool::Circle | Tool::Arc | Tool::Rotate | Tool::Dim | Tool::Leader | Tool::Wall => {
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
                        // 1つだけ選んでいる図形のつまみを押したら、その点を動かす
                        let on_handle = if pressed && self.selected.len() == 1 && !shift {
                            let i = self.selected[0];
                            self.doc.shapes.get(i).and_then(|s| {
                                s.handles()
                                    .iter()
                                    .enumerate()
                                    .map(|(k, &p)| (k, self.to_screen(rect, p).distance(h)))
                                    .filter(|&(_, d)| d <= 7.0)
                                    .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
                                    .map(|(k, _)| (i, k))
                            })
                        } else {
                            None
                        };
                        // 複数選んでいるときの外枠のつまみ
                        let on_group = if pressed && on_handle.is_none() && self.selected.len() > 1 && !shift {
                            self.selection_bbox().and_then(|bb| {
                                let hs = group_handles(bb);
                                hs.iter()
                                    .enumerate()
                                    .map(|(k, &p)| (k, self.to_screen(rect, p).distance(h)))
                                    .filter(|&(_, d)| d <= 7.0)
                                    .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
                                    .map(|(k, _)| (k, hs[k], hs[(k + 4) % 8]))
                            })
                        } else {
                            None
                        };
                        if let Some(hk) = on_handle {
                            self.drag_handle = Some(hk);
                        } else if let Some((k, from, anchor)) = on_group {
                            let orig = self.selected.iter().map(|&i| (i, self.doc.shapes[i].clone())).collect();
                            self.group_drag = Some(GroupDrag { k, anchor, from, orig });
                        } else if pressed {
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
            // つまみのドラッグ: その点だけ動かして形を変える
            if let Some((i, k)) = self.drag_handle {
                if ui.input(|i| i.pointer.primary_down()) && i < self.doc.shapes.len() {
                    let cur = self.doc.shapes[i].handles().get(k).copied();
                    if cur.is_some_and(|c| c.dist(sn.p) > 1e-9) {
                        self.checkpoint();
                        self.doc.shapes[i].move_handle(k, sn.p);
                        self.settle_openings(&[i]);
                    }
                }
            }
            // 外枠のつまみのドラッグ: 反対側を止めて全体を拡大縮小。Shift で縦横の比を保つ
            if let Some(g) = &self.group_drag {
                if ui.input(|i| i.pointer.primary_down()) && (self.in_edit || sn.p.dist(g.from) > 1e-9) {
                    let keep = ui.input(|i| i.modifiers.shift);
                    let ratio = |cur: f64, from: f64, a: f64| if (from - a).abs() > 1e-9 { (cur - a) / (from - a) } else { 1.0 };
                    let corner = g.k % 2 == 0;
                    let mut sx = if corner || g.k == 3 || g.k == 7 { ratio(sn.p.x, g.from.x, g.anchor.x) } else { 1.0 };
                    let mut sy = if corner || g.k == 1 || g.k == 5 { ratio(sn.p.y, g.from.y, g.anchor.y) } else { 1.0 };
                    if keep {
                        let s = if corner { if sx.abs() >= sy.abs() { sx } else { sy } } else if g.k == 3 || g.k == 7 { sx } else { sy };
                        sx = s;
                        sy = s;
                    }
                    // 0倍にすると形が消えて戻せないので、ほんの少しは残す
                    let fix = |v: f64| if v.abs() < 1e-3 { 1e-3f64.copysign(if v == 0.0 { 1.0 } else { v }) } else { v };
                    let (sx, sy) = (fix(sx), fix(sy));
                    let (anchor, orig) = (g.anchor, g.orig.clone());
                    self.checkpoint();
                    for (i, s0) in orig {
                        if let Some(s) = self.doc.shapes.get_mut(i) {
                            *s = s0;
                            s.scale_about(anchor, sx, sy);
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
                        if self.selected.len() == 1 {
                            let sel = self.selected.clone();
                            self.settle_openings(&sel);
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
                    (Tool::Dim, None) => {
                        painter.line_segment([sa, sp], guide);
                        format!("長さ {}", dim_label(a.dist(sn.p)))
                    }
                    (Tool::Dim, Some(b)) => {
                        let d = dim_parts(a, b, sn.p, self.dim_dir(a, b, sn.p), self.text_h());
                        let preview = Shape { geom: Geom::Dim { a, b, p: sn.p, dir: self.dim_dir(a, b, sn.p), h: self.text_h() }, weight: 0.13, layer: 0, class: 0, style: Style::default() };
                        self.paint_shape(&painter, rect, &preview, stroke);
                        format!("寸法 {}", dim_label(d.value))
                    }
                    (Tool::Leader, _) => {
                        if let Some(geom) = self.make_geom(a, None, sn.p) {
                            self.paint_shape(&painter, rect, &Shape { geom, weight: 0.13, layer: 0, class: 0, style: Style::default() }, stroke);
                        }
                        "文字を置く所をクリック".to_owned()
                    }
                    (Tool::Arc, None) => {
                        painter.line_segment([sa, sp], guide);
                        format!("半径 {:.0}  始まり {:.1}°", a.dist(sn.p), deg(sn.p))
                    }
                    _ => {
                        if let Some(geom) = self.make_geom(a, self.second, sn.p) {
                            let preview = Shape { geom, weight: 0.25, layer: 0, class: 0, style: Style::default() };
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

            self.edit_preview(&painter, rect, h, sn.p);
            // 置く前のドア・窓
            if self.tool == Tool::Opening {
                let g = self.opening_at(sn.p);
                self.paint_shape(&painter, rect, &g, Stroke::new(1.0, Color32::from_rgba_unmultiplied(29, 78, 216, 170)));
            }
            // 置く前のシンボル
            if self.tool == Tool::Symbol {
                if let Some(g) = self.symbol_ghost(sn.p) {
                    self.paint_shape(&painter, rect, &g, Stroke::new(1.0, Color32::from_rgba_unmultiplied(29, 78, 216, 150)));
                }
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
            let cp = if self.start.is_some() || self.moving_from.is_some() || self.drag_handle.is_some() || self.group_drag.is_some() { self.to_screen(rect, sn.p) } else { h };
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
            self.drag_handle = None;
            self.group_drag = None;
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

        self.text_editor(ui, &painter, rect);

        let hint = match (self.tool, self.start.is_some()) {
            (Tool::Circle, false) => "クリックで中心。ドラッグかもう一度クリックで半径",
            (Tool::Circle, true) => "クリックで半径を決める。Escで取り消し",
            (Tool::Arc, false) => "クリックで中心 → 始まりの点 → 終わりの点（反時計回り）",
            (Tool::Arc, true) => "始まりの点、終わりの点の順にクリック。Shiftで角度を固定。Escで取り消し",
            (Tool::Rotate, false) => "選んだ図形を回します。クリックで回転の中心 → 基準の向き → 回したい向き",
            (Tool::Rotate, true) => "基準の向き、回したい向きの順にクリック。Shiftで角度を固定。Escで取り消し",
            (Tool::Text, _) => "クリックした所に文字を打ちます。Enterで確定、Shift+Enterで改行、Escで取り消し",
            (Tool::Dim, false) => "測る1点目、2点目、寸法線を置く所の順にクリック（縦横寸法はカーソルの位置で水平か垂直か決まる）",
            (Tool::Dim, true) => "2点目、寸法線を置く所の順にクリック。Escで取り消し",
            (Tool::Leader, false) => "クリックで矢印の先 → 文字を置く所。そのあと文字を打つ",
            (Tool::Leader, true) => "文字を置く所をクリック。Escで取り消し",
            (Tool::Polygon, _) => "クリックで点を置いていく。始点をクリックかダブルクリック・Enterで閉じる。Shiftで角度を固定。Escで取り消し",
            (Tool::Polyline, _) => "クリックで点を置いていく。ダブルクリックかEnterで終わり。Shiftで角度を固定。Escで取り消し",
            (Tool::Offset, _) => "図形の、ずらしたい側をクリックすると、距離（左の欄）だけ離れた写しを作る",
            (Tool::Trim, _) => "消したい部分をクリック。ほかの線と交わる所で区切って、その部分だけ消す",
            (Tool::Fillet, _) => "1本目、2本目の線の順にクリック。角を半径（左の欄）の円弧で丸める（クリックした側を残す）",
            (Tool::Chamfer, _) => "1本目、2本目の線の順にクリック。角から距離（左の欄）の所で斜めに切る（クリックした側を残す）",
            (Tool::Join, _) => "1本目の線、2本目の線の順にクリック。延ばすか切って角でつなぐ（クリックした側を残す）",
            (Tool::Wall, false) => "クリックで壁の始点。続けてクリックすると壁がつながる。ダブルクリックかEscで終わり",
            (Tool::Wall, true) => "クリックで次の点（続けて描ける）。Shiftで角度を固定。ダブルクリックかEscで終わり",
            (Tool::Opening, _) => "壁の上をクリックすると、壁を切り欠いて置く。カーソルのある側に開く。種類と幅は左の欄で",
            (Tool::Symbol, _) => "クリックでシンボルを置く（挿入点がカーソルの位置）。角度はリソースの欄で。Escで選択ツールへ",
            (Tool::Select, _) => "クリックで選択（Shiftで追加）。白いつまみのドラッグで点を動かす、文字はダブルクリックで直す。何もない所からドラッグで範囲選択。図形のドラッグで移動。Deleteで削除",
            (_, false) => "クリックで始点。ホイールで拡大縮小、中ボタンかスペース＋ドラッグで移動",
            (_, true) => "クリックで終点。Shiftで垂直・水平・斜め（四角形は正方形）。Escで取り消し",
        };
        painter.text(rect.left_top() + Vec2::new(10.0, 8.0), Align2::LEFT_TOP, hint, FontId::proportional(13.0), Color32::from_rgb(71, 85, 105));
        if hover.is_some() {
            // OSのカーソルは隠し、上で描いた十字カーソルだけを見せる
            ui.ctx().set_cursor_icon(if pan_mode { egui::CursorIcon::Grab } else { egui::CursorIcon::None });
        }
    }

    /// 図形を塗りから線まで、図形の色で描く。シンボルは中身を1つずつ描く。
    /// over は選んでいるときなどの線の色、px_of は線の太さ（mm）から画面の太さ
    /// vis は図形の見え方、part_vis はシンボルの中身のクラスの見え方
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_full(&self, painter: &egui::Painter, rect: Rect, s: &Shape, vis: Vis, over: Option<Color32>, px_of: &dyn Fn(f64) -> f32, part_vis: &dyn Fn(&Shape) -> Vis) {
        if vis == Vis::Hide {
            return;
        }
        if s.geom.is_compound() {
            for (p, v) in symbol::parts_with_vis(s, vis, part_vis) {
                self.paint_full(painter, rect, &p, v, over, px_of, part_vis);
            }
            return;
        }
        let gray = vis == Vis::Gray;
        self.paint_fill(painter, rect, s, gray);
        let [r, g, b] = s.style.color;
        let color = over.unwrap_or(if gray { Color32::from_rgb(176, 184, 196) } else { Color32::from_rgb(r, g, b) });
        self.paint_shape(painter, rect, s, Stroke::new(px_of(s.weight), color));
    }

    /// 図形を1つ描く。円と円弧は拡大しても角ばらないように画面の大きさに合わせて細かく描く
    fn paint_shape(&self, painter: &egui::Painter, rect: Rect, s: &Shape, stroke: Stroke) {
        let seg = |a: P, b: P| painter.line_segment([self.to_screen(rect, a), self.to_screen(rect, b)], stroke);
        match &s.geom {
            Geom::Symbol { .. } | Geom::Wall { .. } | Geom::Opening { .. } => {
                for p in symbol::flatten(std::slice::from_ref(s)) {
                    self.paint_shape(painter, rect, &p, stroke);
                }
            }
            Geom::Text { p, text, h, angle } => {
                self.paint_text(painter, rect, *p, text, *h, *angle, stroke.color, false);
            }
            Geom::Dim { a, b, p, dir, h } => {
                let d = dim_parts(*a, *b, *p, *dir, *h);
                let thin = Stroke::new(stroke.width.min(1.0), stroke.color);
                for (x, y) in [(d.d1, d.d2), d.ext[0], d.ext[1]] {
                    painter.line_segment([self.to_screen(rect, x), self.to_screen(rect, y)], thin);
                }
                self.paint_arrow(painter, rect, d.d1, d.d2, *h, stroke.color);
                self.paint_arrow(painter, rect, d.d2, d.d1, *h, stroke.color);
                // 数字は寸法線の中央の上。text_at は文字の下の真ん中
                let up = P::new(-d.text_angle.sin(), d.text_angle.cos());
                let top_mid = P::new(d.text_at.x + up.x * h, d.text_at.y + up.y * h);
                self.paint_text(painter, rect, top_mid, &dim_label(d.value), *h, d.text_angle, stroke.color, true);
            }
            Geom::Leader { a, b, text, h } => {
                let (e, tl) = leader_parts(*a, *b, text, *h);
                seg(*a, *b);
                seg(*b, e);
                self.paint_arrow(painter, rect, *a, *b, *h, stroke.color);
                self.paint_text(painter, rect, tl, text, *h, 0.0, stroke.color, false);
            }
            _ => {
                // 線種のパターン（紙の上の mm）を図面の mm に直す。画面で細かすぎるときは実線で描く
                let pat: Vec<f64> = s.style.dash.pattern().iter().map(|v| v * self.paint_k).collect();
                let dashed = !pat.is_empty() && pat.iter().sum::<f64>() * self.zoom >= 4.0;
                if !dashed {
                    if let Geom::Circle { c, r } = &s.geom {
                        painter.circle_stroke(self.to_screen(rect, *c), (*r * self.zoom) as f32, stroke);
                        return;
                    }
                }
                for line in self.screen_polylines(s) {
                    let pieces = if dashed { dash_polyline(&line, &pat) } else { vec![line] };
                    for piece in pieces {
                        let pts: Vec<Pos2> = piece.into_iter().map(|p| self.to_screen(rect, p)).collect();
                        painter.add(egui::Shape::line(pts, stroke));
                    }
                }
            }
        }
    }

    /// 図面の上で文字を打つ欄。打っている文字は図面の大きさで薄く見せる
    fn text_editor(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, rect: Rect) {
        let Some(mut ed) = self.text_edit.take() else { return };
        let ctx = ui.ctx().clone();
        // 修飾キーは押した瞬間のものを見る（素早い入力で Shift を取りこぼさないように）
        let (enter, esc) = ctx.input(|i| {
            let enter = i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if !modifiers.shift));
            (enter, i.key_pressed(egui::Key::Escape))
        });
        let h = match ed.target.and_then(|i| self.doc.shapes.get(i)) {
            Some(Shape { geom: Geom::Text { h, .. } | Geom::Leader { h, .. }, .. }) => *h,
            _ => self.text_pt * PT_MM * self.doc.scale,
        };
        let at_screen = self.to_screen(rect, ed.at);
        let below = (text_height(&ed.buf, h) * self.zoom) as f32 + 8.0;
        let mut done = false;
        let mut cancel = false;
        egui::Area::new(egui::Id::unique("text_editor"))
            .fixed_pos(at_screen + Vec2::new(0.0, below))
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let te = egui::TextEdit::multiline(&mut ed.buf)
                        .desired_rows(1)
                        .desired_width(260.0)
                        .hint_text("文字を入力")
                        .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter));
                    let r = ui.add(te);
                    if ed.focus {
                        r.request_focus();
                        ed.focus = false;
                    }
                    if r.has_focus() && enter {
                        done = true;
                    }
                    if esc {
                        cancel = true;
                    }
                    ui.horizontal(|ui| {
                        if ui.small_button("確定").clicked() {
                            done = true;
                        }
                        if ui.small_button("取り消し").clicked() {
                            cancel = true;
                        }
                        ui.weak("Enter 確定 / Shift+Enter 改行");
                    });
                });
            });
        let ghost = Color32::from_rgba_unmultiplied(29, 78, 216, 150);
        if let Some((a, b)) = ed.leader {
            let s = Shape { geom: Geom::Leader { a, b, text: ed.buf.clone(), h }, weight: 0.13, layer: 0, class: 0, style: Style::default() };
            self.paint_shape(painter, rect, &s, Stroke::new(1.0, ghost));
        } else if ed.target.is_none() {
            self.paint_text(painter, rect, ed.at, &ed.buf, h, 0.0, ghost, false);
            let sp = self.to_screen(rect, ed.at);
            painter.line_segment([sp, sp + Vec2::new(0.0, (h * self.zoom) as f32)], Stroke::new(1.5, ghost));
        }
        if !cancel {
            self.text_edit = Some(ed);
            if done {
                self.commit_text();
            }
        }
    }

    /// 画面に描くための折れ線。円と円弧は拡大しても角ばらないよう、画面の大きさに合わせて細かくする
    fn screen_polylines(&self, s: &Shape) -> Vec<Vec<P>> {
        let n_for = |r: f64, sweep: f64| ((r * self.zoom * sweep / 4.0) as usize).clamp(12, 2000);
        match &s.geom {
            Geom::Circle { c, r } => vec![arc_points(*c, *r, 0.0, std::f64::consts::TAU, n_for(*r, std::f64::consts::TAU))],
            Geom::Arc { c, r, start, sweep } => vec![arc_points(*c, *r, *start, *sweep, n_for(*r, *sweep))],
            _ => {
                let segs = s.segments();
                let mut v: Vec<P> = segs.first().map(|s| vec![s.0]).unwrap_or_default();
                v.extend(segs.iter().map(|s| s.1));
                vec![v]
            }
        }
    }

    /// 塗りとハッチング
    fn paint_fill(&self, painter: &egui::Painter, rect: Rect, s: &Shape, gray: bool) {
        if s.style.fill == FillKind::None {
            return;
        }
        let Some(outline) = (match &s.geom {
            Geom::Circle { .. } => self.screen_polylines(s).pop().map(|mut v| {
                v.pop();
                v
            }),
            _ => s.outline(),
        }) else {
            return;
        };
        let [r, g, b] = s.style.fill_color;
        let mut col = Color32::from_rgb(r, g, b);
        if gray {
            col = col.lerp_to_gamma(Color32::WHITE, 0.6);
        }
        let solid = |c: Color32| {
            let mut mesh = egui::Mesh::default();
            for &p in &outline {
                mesh.colored_vertex(self.to_screen(rect, p), c);
            }
            for t in triangulate(&outline) {
                mesh.add_triangle(t[0] as u32, t[1] as u32, t[2] as u32);
            }
            painter.add(egui::Shape::mesh(mesh));
        };
        let gap = HATCH_GAP * self.paint_k;
        match s.style.fill {
            FillKind::Solid => solid(col),
            FillKind::Hatch | FillKind::Cross => {
                if gap * self.zoom < 3.0 {
                    // 線が詰まりすぎるときは薄く塗って見せる
                    solid(col.gamma_multiply(0.35));
                    return;
                }
                let mut angles = vec![std::f64::consts::FRAC_PI_4];
                if s.style.fill == FillKind::Cross {
                    angles.push(-std::f64::consts::FRAC_PI_4);
                }
                let st = Stroke::new(1.0, col);
                for a in angles {
                    for (p, q) in hatch_lines(&outline, a, gap, 4000) {
                        painter.line_segment([self.to_screen(rect, p), self.to_screen(rect, q)], st);
                    }
                }
            }
            FillKind::None => {}
        }
    }

    /// 塗った矢印。tip が先、from の方へ伸びる
    fn paint_arrow(&self, painter: &egui::Painter, rect: Rect, tip: P, from: P, h: f64, color: Color32) {
        let l = tip.dist(from);
        if l < 1e-9 {
            return;
        }
        let (ux, uy) = ((from.x - tip.x) / l, (from.y - tip.y) / l);
        let len = h * 0.8;
        let wid = h * 0.22;
        let base = P::new(tip.x + ux * len, tip.y + uy * len);
        let pts = [tip, P::new(base.x - uy * wid, base.y + ux * wid), P::new(base.x + uy * wid, base.y - ux * wid)];
        painter.add(egui::Shape::convex_polygon(pts.iter().map(|&q| self.to_screen(rect, q)).collect(), color, Stroke::NONE));
    }

    /// 文字を描く。top は1行目の左上（center なら上の真ん中）、h は1行の高さ（mm）、angle は反時計回り
    #[allow(clippy::too_many_arguments)]
    fn paint_text(&self, painter: &egui::Painter, rect: Rect, top: P, text: &str, h: f64, angle: f64, color: Color32, center: bool) {
        let px = (h * self.zoom) as f32;
        if px < 1.0 {
            return;
        }
        // 文字は決まった大きさで組んでから拡大する（大きさが毎回変わると文字の画像が増え続けるため）
        let base = px.round().clamp(4.0, 64.0);
        let k = px / base;
        let screen_ang = -angle as f32;
        let (sn, cs) = screen_ang.sin_cos();
        let rotv = |v: Vec2| Vec2::new(v.x * cs - v.y * sn, v.x * sn + v.y * cs);
        let origin = self.to_screen(rect, top);
        for (li, line) in text.split('\n').enumerate() {
            if line.is_empty() {
                continue;
            }
            let galley = painter.layout_no_wrap(line.to_owned(), FontId::proportional(base), color);
            let gsize = galley.size() * k;
            // 行の高さには上下の余白があるので、文字の高さ h の枠の中に収まるよう少し上へずらす
            let mut local = Vec2::new(0.0, li as f32 * px * LINE_GAP as f32 - (gsize.y - px) / 2.0);
            if center {
                local.x -= gsize.x / 2.0;
            }
            let pos = origin + rotv(local);
            let mut ts = egui::epaint::TextShape::new(Pos2::ZERO, galley, color);
            ts.transform(egui::emath::TSTransform::new(pos.to_vec2(), k));
            painter.add(ts.with_angle(screen_ang));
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

    /// シンボルの編集中は挿入点（原点）を図形の上にはっきり見せる
    fn paint_insertion_mark(&self, painter: &egui::Painter, rect: Rect) {
        let o = self.to_screen(rect, P::new(0.0, 0.0));
        {
            let st = Stroke::new(2.0, Color32::from_rgb(234, 88, 12));
            painter.line_segment([o - Vec2::new(20.0, 0.0), o + Vec2::new(20.0, 0.0)], st);
            painter.line_segment([o - Vec2::new(0.0, 20.0), o + Vec2::new(0.0, 20.0)], st);
            painter.circle_stroke(o, 6.0, st);
            painter.text(o + Vec2::new(8.0, 8.0), Align2::LEFT_TOP, "挿入点", FontId::proportional(12.0), st.color);
        }
    }
}

fn file_title(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "図面".into())
}

/// Ctrl（Macは⌘）＋キー。押した瞬間の修飾キーで判定する
impl App {
    /// DXF を読む。into_current なら今の図面に新しいデザインレイヤとして足す。そうでなければ新しいタブ
    fn import_dxf(&mut self, p: &Path, into_current: bool) {
        self.finish_symbol_edit();
        let imp = match std::fs::read(p).map_err(|e| format!("開けませんでした: {e}")).and_then(|b| dxf::import(&b)) {
            Ok(i) => i,
            Err(e) => {
                self.message = Some(format!("{}: {e}", p.display()));
                return;
            }
        };
        let skipped = imp.skipped.iter().map(|(k, n)| format!("{k} {n}個")).collect::<Vec<_>>().join("、");
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "DXF".into());
        if into_current {
            self.leave_sheet();
            self.checkpoint();
            let (lid, n) = self.doc.add_imported(imp, &stem);
            self.doc.active_layer = lid;
            self.selected.clear();
            self.fit_all = true;
            self.in_edit = false;
            self.message = Some(format!(
                "{n}個の図形を、新しいデザインレイヤ「{}」に読み込みました。DXFの画層はクラスになっています{}",
                self.doc.layer_name(lid),
                if skipped.is_empty() { String::new() } else { format!("\n読めなかったもの: {skipped}") }
            ));
        } else {
            let mut doc = Doc::default();
            doc.layers.clear();
            let (lid, n) = doc.add_imported(imp, &stem);
            doc.active_layer = lid;
            self.new_tab(doc, None, stem);
            self.dirty = true;
            if !skipped.is_empty() || n == 0 {
                self.message = Some(format!("{n}個の図形を読み込みました{}", if skipped.is_empty() { String::new() } else { format!("\n読めなかったもの: {skipped}") }));
            }
        }
    }

    fn export_dxf(&mut self) {
        self.finish_symbol_edit();
        let name = format!("{}.dxf", self.title.trim_end_matches(&format!(".{FILE_EXT}")));
        let mut fd = rfd::FileDialog::new().add_filter("DXF", &["dxf"]).set_file_name(name);
        if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
            fd = fd.set_directory(dir);
        }
        let Some(path) = fd.save_file() else { return };
        self.message = Some(match std::fs::write(&path, dxf::export(&self.doc)) {
            Ok(()) => format!("DXFを書き出しました（R12形式、画層＝デザインレイヤ）\n{}", path.display()),
            Err(e) => format!("保存できませんでした: {e}"),
        });
    }

    /// PDF書き出しの設定（用紙の大きさと向き）
    fn pdf_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dlg) = self.pdf_dialog.as_mut() else { return };
        let mut go = false;
        let mut close = false;
        let fit = pdf::size_on_paper(&self.doc);
        let scale = self.doc.scale;
        egui::Modal::new(egui::Id::unique("pdf")).show(ctx, |ui| {
            ui.heading("PDFで書き出す");
            ui.add_space(6.0);
            egui::Grid::new("pdfgrid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("用紙");
                ui.horizontal(|ui| {
                    for p in pdf::Paper::ALL {
                        ui.selectable_value(&mut dlg.paper, p, p.label());
                    }
                });
                ui.end_row();
                ui.label("向き");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut dlg.landscape, true, "横");
                    ui.selectable_value(&mut dlg.landscape, false, "縦");
                });
                ui.end_row();
                ui.label("縮尺");
                ui.label(format!("1:{scale}（表示バーで変えられます）"));
                ui.end_row();
            });
            ui.add_space(6.0);
            let (pw, ph) = dlg.paper.size(dlg.landscape);
            match fit {
                Some((w, h)) => {
                    ui.label(format!("用紙の上での図面の大きさ: 幅 {w:.0} mm × 高さ {h:.0} mm（用紙 {pw:.0} × {ph:.0} mm）"));
                    if w > pw || h > ph {
                        ui.colored_label(Color32::from_rgb(194, 65, 12), "用紙からはみ出します。大きい用紙にするか、縮尺を小さくしてください");
                    }
                }
                None => {
                    ui.colored_label(Color32::from_rgb(194, 65, 12), "書き出す図形がありません");
                }
            }
            ui.weak("見えているレイヤ・クラスの図形を、用紙の真ん中に縮尺どおりに置きます");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(fit.is_some(), egui::Button::new("書き出す…")).clicked() {
                    go = true;
                }
                if ui.button("やめる").clicked() {
                    close = true;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if go {
            let (paper, landscape) = (dlg.paper, dlg.landscape);
            self.pdf_paper = paper;
            self.pdf_landscape = landscape;
            self.pdf_dialog = None;
            let name = format!("{}.pdf", self.title.trim_end_matches(&format!(".{FILE_EXT}")));
            let mut fd = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(name);
            if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
                fd = fd.set_directory(dir);
            }
            if let Some(path) = fd.save_file() {
                self.write_pdf(&path, paper, landscape);
            }
        } else if close {
            self.pdf_dialog = None;
        }
    }

    fn write_pdf(&mut self, path: &Path, paper: pdf::Paper, landscape: bool) {
        let font = jp_font_bytes();
        let no_font = font.is_none();
        let result = pdf::export(&self.doc, paper, landscape, font).and_then(|bytes| std::fs::write(path, bytes).map_err(|e| format!("保存できませんでした: {e}")));
        self.message = Some(match result {
            Ok(()) if no_font => format!("PDFを書き出しました（日本語フォントが見つからないため文字は入っていません）\n{}", path.display()),
            Ok(()) => format!("PDFを書き出しました\n{}", path.display()),
            Err(e) => e,
        });
    }
}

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
        // 壁のつながりとドア・窓の切り欠き（図形が動いたら毎回変わるので、描く前に計算し直す）
        self.doc.refresh_arch();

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
        egui::Panel::top("viewbar").show(ui, |ui| {
            if self.in_sheet().is_some() {
                self.sheet_view_bar(ui)
            } else {
                self.view_bar(ui)
            }
        });
        egui::Panel::top("tabs").show(ui, |ui| self.tab_bar(ui));
        if self.sym_edit.is_some() {
            egui::Panel::top("symedit").show(ui, |ui| self.symbol_edit_bar(ui));
        }
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        let in_sheet = self.in_sheet().is_some();
        egui::Panel::left("tools").exact_size(140.0).show(ui, |ui| {
            if in_sheet {
                ui.add_enabled_ui(false, |ui| self.tool_palette(ui));
                ui.add_space(8.0);
                ui.weak("シートレイヤでは\nビューポートを\n選んで動かします");
            } else {
                self.tool_palette(ui);
            }
        });
        egui::Panel::right("palettes").exact_size(300.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("palettes_scroll").show(ui, |ui| {
                if in_sheet {
                    self.sheet_palette(ui);
                    ui.add_space(10.0);
                    ui.separator();
                    self.nav_palette(ui);
                    return;
                }
                self.info_palette(ui);
                ui.add_space(10.0);
                ui.separator();
                self.attr_palette(ui);
                ui.add_space(10.0);
                ui.separator();
                self.nav_palette(ui);
                ui.add_space(10.0);
                ui.separator();
                self.resource_palette(ui);
            });
        });
        egui::CentralPanel::no_frame().show(ui, |ui| {
            if self.in_sheet().is_some() {
                self.sheet_canvas(ui)
            } else {
                self.canvas(ui)
            }
        });
        self.dialogs(&ctx);
        self.nav_dialogs(&ctx);
        self.pdf_dialog_ui(&ctx);
        self.sheet_dialogs(&ctx);
        self.symbol_dialogs(&ctx);
        if self.in_sheet().is_none() {
            self.schedule_window(&ctx);
        }
    }
}
