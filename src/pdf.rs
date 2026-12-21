//! PDF の書き出し。図面を縮尺どおりに用紙の真ん中へ置く。
//! 文字は PC の日本語フォントを（使う文字だけ）PDF に埋め込む。

use crate::model::*;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Transform};
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, LineCap, LineJoin, Stroke, StrokeDash};
use krilla::surface::Surface;
use krilla::text::{Font, TextDirection};
use krilla::Document;
use skrifa::MetadataProvider;
use std::sync::Arc;

/// 1 mm は何ポイントか
const PT: f64 = 72.0 / 25.4;

pub use crate::sheet::Paper;

/// 印刷する図形（非表示のレイヤ・クラスは除く）全体の外枠
pub fn print_bbox(doc: &Doc) -> Option<BBox> {
    doc.draw_order()
        .into_iter()
        .filter(|&i| doc.vis_of(&doc.shapes[i]) != Vis::Hide)
        .map(|i| doc.shapes[i].bbox())
        .reduce(|a, b| a.union(b))
}

/// 用紙の上での図面の大きさ（mm）
pub fn size_on_paper(doc: &Doc) -> Option<(f64, f64)> {
    print_bbox(doc).map(|bb| (bb.w() / doc.scale, bb.h() / doc.scale))
}

type FontData = Option<(Font, Arc<Vec<u8>>)>;

/// 図面の点を用紙に写す決まり: 図面の center が用紙の origin（mm、左下が原点）に来て、1/scale 倍
struct Ctx<'a> {
    scale: f64,
    center: P,
    origin: P,
    paper_h: f64,
    font: &'a FontData,
}

impl Ctx<'_> {
    /// 図面の点 → 用紙の点（ポイント、左上が原点、下向きがプラス）
    fn pt(&self, p: P) -> Point {
        let x = self.origin.x + (p.x - self.center.x) / self.scale;
        let y = self.paper_h - (self.origin.y + (p.y - self.center.y) / self.scale);
        Point::from_xy((x * PT) as f32, (y * PT) as f32)
    }

    /// 文字の幅（図面の mm）。フォントの字幅で測る
    fn text_w(&self, text: &str, h: f64) -> f64 {
        let Some((_, data)) = self.font else { return text_width(text, h) };
        let Ok(f) = skrifa::FontRef::from_index(data.as_slice(), 0) else { return text_width(text, h) };
        let cmap = f.charmap();
        let m = f.glyph_metrics(skrifa::instance::Size::new(1.0), skrifa::instance::LocationRef::default());
        text.chars().map(|c| cmap.map(c).and_then(|g| m.advance_width(g)).map_or(0.6, |w| w as f64)).sum::<f64>() * h
    }
}

fn color(c: [u8; 3]) -> krilla::paint::Paint {
    rgb::Color::new(c[0], c[1], c[2]).into()
}

fn path_of(ctx: &Ctx, pts: &[P], close: bool) -> Option<krilla::geom::Path> {
    let mut pb = PathBuilder::new();
    let first = ctx.pt(*pts.first()?);
    pb.move_to(first.x, first.y);
    for &p in &pts[1..] {
        let q = ctx.pt(p);
        pb.line_to(q.x, q.y);
    }
    if close {
        pb.close();
    }
    pb.finish()
}

fn stroke_of(c: [u8; 3], weight_mm: f64, dash: Dash) -> Stroke {
    let pat = dash.pattern();
    Stroke {
        paint: color(c),
        width: (weight_mm * PT) as f32,
        miter_limit: 10.0,
        line_cap: if pat.is_empty() { LineCap::Butt } else { LineCap::Round },
        line_join: LineJoin::Miter,
        opacity: NormalizedF32::ONE,
        dash: if pat.is_empty() { None } else { Some(StrokeDash { array: pat.iter().map(|v| (v * PT) as f32).collect(), offset: 0.0 }) },
    }
}

fn fill_of(c: [u8; 3]) -> Fill {
    Fill { paint: color(c), opacity: NormalizedF32::ONE, rule: Default::default() }
}

/// 図形の線（円と円弧は細かい折れ線）。閉じた形かどうかも返す
fn polylines(s: &Shape) -> Vec<(Vec<P>, bool)> {
    match &s.geom {
        Geom::Circle { c, r } => {
            let mut v = arc_points(*c, *r, 0.0, std::f64::consts::TAU, 360);
            v.pop();
            vec![(v, true)]
        }
        Geom::Arc { c, r, start, sweep } => {
            let n = ((sweep.to_degrees() / 1.0).ceil() as usize).max(8);
            vec![(arc_points(*c, *r, *start, *sweep, n), false)]
        }
        Geom::Rect { a, b } => vec![(rect_corners(*a, *b).to_vec(), true)],
        Geom::Poly { pts, closed } => vec![(pts.clone(), *closed)],
        Geom::Line { a, b } => vec![(vec![*a, *b], false)],
        _ => vec![],
    }
}

fn draw_line(surface: &mut Surface, ctx: &Ctx, a: P, b: P, st: &Stroke) {
    if let Some(p) = path_of(ctx, &[a, b], false) {
        surface.set_fill(None);
        surface.set_stroke(Some(st.clone()));
        surface.draw_path(&p);
    }
}

fn draw_arrow(surface: &mut Surface, ctx: &Ctx, tip: P, from: P, h: f64, c: [u8; 3]) {
    let l = tip.dist(from);
    if l < 1e-9 {
        return;
    }
    let (ux, uy) = ((from.x - tip.x) / l, (from.y - tip.y) / l);
    let (len, wid) = (h * 0.8, h * 0.22);
    let base = P::new(tip.x + ux * len, tip.y + uy * len);
    let pts = [tip, P::new(base.x - uy * wid, base.y + ux * wid), P::new(base.x + uy * wid, base.y - ux * wid)];
    if let Some(p) = path_of(ctx, &pts, true) {
        surface.set_stroke(None);
        surface.set_fill(Some(fill_of(c)));
        surface.draw_path(&p);
    }
}

/// 文字を描く。top は1行目の左上（center なら上の真ん中）
fn draw_text(surface: &mut Surface, ctx: &Ctx, top: P, text: &str, h: f64, angle: f64, c: [u8; 3], center: bool) {
    let Some((font, _)) = ctx.font else { return };
    let size_pt = (h / ctx.scale * PT) as f32;
    let o = ctx.pt(top);
    // 用紙は下向きがプラスなので、反時計回りの角度は逆向きに回す
    surface.push_transform(&Transform::from_rotate_at(-(angle.to_degrees() as f32), o.x, o.y));
    surface.set_stroke(None);
    surface.set_fill(Some(fill_of(c)));
    for (li, line) in text.split('\n').enumerate() {
        if line.is_empty() {
            continue;
        }
        let mut x = o.x;
        if center {
            x -= (ctx.text_w(line, h) / ctx.scale * PT / 2.0) as f32;
        }
        // 文字の高さ h の枠の下の方に、文字の並ぶ線（ベースライン）を置く
        let y = o.y + size_pt * (li as f32 * LINE_GAP as f32 + 0.88);
        surface.draw_text(Point::from_xy(x, y), font.clone(), size_pt, line, false, TextDirection::Auto);
    }
    surface.pop();
}

/// 見え方に合わせて描く。シンボルは中身ごとにクラスの見え方も見る
fn draw_visible(surface: &mut Surface, ctx: &Ctx, s: &Shape, vis: Vis, part_vis: &dyn Fn(&Shape) -> Vis) {
    if vis == Vis::Hide {
        return;
    }
    if let Geom::Symbol { .. } = s.geom {
        for (p, v) in crate::symbol::parts_with_vis(s, vis, part_vis) {
            draw_shape(surface, ctx, &p, v == Vis::Gray);
        }
    } else {
        draw_shape(surface, ctx, s, vis == Vis::Gray);
    }
}

fn draw_shape(surface: &mut Surface, ctx: &Ctx, s: &Shape, gray: bool) {
    let gray_of = |c: [u8; 3]| if gray { [170, 170, 170] } else { c };
    let line_c = gray_of(s.style.color);
    // 塗り
    if s.style.fill != FillKind::None {
        let outline = match &s.geom {
            Geom::Circle { .. } => polylines(s).pop().map(|(v, _)| v),
            _ => s.outline(),
        };
        if let Some(o) = outline {
            let fc = if gray { [225, 225, 225] } else { s.style.fill_color };
            match s.style.fill {
                FillKind::Solid => {
                    if let Some(p) = path_of(ctx, &o, true) {
                        surface.set_stroke(None);
                        surface.set_fill(Some(fill_of(fc)));
                        surface.draw_path(&p);
                    }
                }
                FillKind::Hatch | FillKind::Cross => {
                    let st = stroke_of(fc, 0.1, Dash::Solid);
                    let mut angles = vec![std::f64::consts::FRAC_PI_4];
                    if s.style.fill == FillKind::Cross {
                        angles.push(-std::f64::consts::FRAC_PI_4);
                    }
                    for a in angles {
                        for (p, q) in hatch_lines(&o, a, HATCH_GAP * ctx.scale, 20000) {
                            draw_line(surface, ctx, p, q, &st);
                        }
                    }
                }
                FillKind::None => {}
            }
        }
    }
    // 線と文字
    match &s.geom {
        Geom::Text { p, text, h, angle } => draw_text(surface, ctx, *p, text, *h, *angle, line_c, false),
        Geom::Dim { a, b, p, dir, h } => {
            let d = dim_parts(*a, *b, *p, *dir, *h);
            let st = stroke_of(line_c, s.weight, Dash::Solid);
            for (x, y) in [(d.d1, d.d2), d.ext[0], d.ext[1]] {
                draw_line(surface, ctx, x, y, &st);
            }
            draw_arrow(surface, ctx, d.d1, d.d2, *h, line_c);
            draw_arrow(surface, ctx, d.d2, d.d1, *h, line_c);
            let up = P::new(-d.text_angle.sin(), d.text_angle.cos());
            let top_mid = P::new(d.text_at.x + up.x * h, d.text_at.y + up.y * h);
            draw_text(surface, ctx, top_mid, &dim_label(d.value), *h, d.text_angle, line_c, true);
        }
        Geom::Leader { a, b, text, h } => {
            let (e, tl) = leader_parts(*a, *b, text, *h);
            let st = stroke_of(line_c, s.weight, Dash::Solid);
            draw_line(surface, ctx, *a, *b, &st);
            draw_line(surface, ctx, *b, e, &st);
            draw_arrow(surface, ctx, *a, *b, *h, line_c);
            draw_text(surface, ctx, tl, text, *h, 0.0, line_c, false);
        }
        _ => {
            let st = stroke_of(line_c, s.weight, s.style.dash);
            for (pts, closed) in polylines(s) {
                if let Some(p) = path_of(ctx, &pts, closed) {
                    surface.set_fill(None);
                    surface.set_stroke(Some(st.clone()));
                    surface.draw_path(&p);
                }
            }
        }
    }
}

fn load_font(font_data: Option<Vec<u8>>) -> FontData {
    font_data.and_then(|d| {
        let d = Arc::new(d);
        Font::new(d.clone().into(), 0).map(|f| (f, d))
    })
}

/// 見えているデザインレイヤの図形を、縮尺どおり用紙の真ん中に置いた PDF を作る。
/// font_data は日本語フォント（.ttc なら最初の書体を使う）
pub fn export(doc: &Doc, paper: Paper, landscape: bool, font_data: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    let (pw, ph) = paper.size(landscape);
    let bb = print_bbox(doc).ok_or("書き出す図形がありません")?;
    let font = load_font(font_data);
    let ctx = Ctx { scale: doc.scale, center: bb.min.mid(bb.max), origin: P::new(pw / 2.0, ph / 2.0), paper_h: ph, font: &font };
    let mut document = Document::new();
    let mut page = document.start_page_with(PageSettings::from_wh((pw * PT) as f32, (ph * PT) as f32).ok_or("用紙の大きさが変です")?);
    let mut surface = page.surface();
    for i in doc.draw_order() {
        let s = &doc.shapes[i];
        draw_visible(&mut surface, &ctx, s, doc.vis_of(s), &|p| doc.vis_of(p));
    }
    surface.finish();
    page.finish();
    document.finish().map_err(|e| format!("PDFを作れませんでした: {e:?}"))
}

/// シートレイヤを1枚の PDF にする（図枠、ビューポート、タイトル）
pub fn export_sheet(doc: &Doc, sheet: &crate::sheet::Sheet, font_data: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    let (pw, ph) = sheet.paper.size(sheet.landscape);
    let font = load_font(font_data);
    let paper = Ctx { scale: 1.0, center: P::new(0.0, 0.0), origin: P::new(0.0, 0.0), paper_h: ph, font: &font };
    let mut document = Document::new();
    let mut page = document.start_page_with(PageSettings::from_wh((pw * PT) as f32, (ph * PT) as f32).ok_or("用紙の大きさが変です")?);
    let mut surface = page.surface();
    for vp in &sheet.viewports {
        let ctx = Ctx { scale: vp.scale, center: vp.target, origin: vp.center, paper_h: ph, font: &font };
        let bb = vp.rect();
        if let Some(clip) = path_of(&paper, &rect_corners(bb.min, bb.max), true) {
            surface.push_clip_path(&clip, &krilla::paint::FillRule::NonZero);
            for i in doc.draw_order() {
                let s = &doc.shapes[i];
                draw_visible(&mut surface, &ctx, s, vp.vis_of(s), &|p| vp.vis_of(p));
            }
            surface.pop();
        }
        if vp.show_title {
            let (p, h) = vp.title_pos();
            draw_text(&mut surface, &paper, p, &vp.title_text(), h, 0.0, [0, 0, 0], false);
        }
    }
    if sheet.frame {
        let (lines, texts) = sheet.frame_parts(&doc.project);
        for (a, b, w) in lines {
            draw_line(&mut surface, &paper, a, b, &stroke_of([0, 0, 0], w, Dash::Solid));
        }
        for (p, t, h) in texts {
            draw_text(&mut surface, &paper, p, &t, h, 0.0, [0, 0, 0], false);
        }
    }
    surface.finish();
    page.finish();
    document.finish().map_err(|e| format!("PDFを作れませんでした: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_to_pdf() {
        let doc = Doc::sample();
        let bytes = export(&doc, Paper::A3, true, None).unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        // 見本（敷地 11.28m × 8.55m）は 1:100 で A3 横に収まる
        let (w, h) = size_on_paper(&doc).unwrap();
        assert!(w < 420.0 && h < 297.0);
    }

    /// 日本語フォントがある環境では、文字入りの見本PDFを一時フォルダに書く（目で確かめる用）
    #[test]
    fn sample_with_font() {
        let Ok(font) = std::fs::read("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc") else { return };
        let mut doc = Doc::sample();
        doc.shapes[1].style.fill = FillKind::Hatch;
        doc.shapes[1].style.fill_color = [120, 120, 120];
        doc.shapes[2].style.dash = Dash::Chain;
        doc.shapes[2].style.color = [220, 38, 38];
        let bytes = export(&doc, Paper::A3, true, Some(font)).unwrap();
        std::fs::write(std::env::temp_dir().join("powerknot_sample.pdf"), bytes).unwrap();
        let sheet = doc.sheets[0].clone();
        let bytes = export_sheet(&doc, &sheet, std::fs::read("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc").ok()).unwrap();
        std::fs::write(std::env::temp_dir().join("powerknot_sheet.pdf"), bytes).unwrap();
    }
}
