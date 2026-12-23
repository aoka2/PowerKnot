//! シンボル（部品の登録と使い回し）。
//! 部品の形は挿入点を (0,0) にした座標で1か所に持ち、図面には「どの部品を、どこに、どの向きで」だけを置く。
//! 部品を直すと、置いたもの全部が変わる。

use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SymbolDef {
    pub id: u32,
    pub name: String,
    /// 挿入点を (0,0) にした形
    pub shapes: Vec<Shape>,
}

/// シンボルの中にシンボルを入れられる深さ（自分を入れてしまったときの止め）
const MAX_DEPTH: usize = 8;

impl Shape {
    /// シンボル・壁・ドア・窓の中身を、置いた位置に合わせた形（それ以外は空）
    pub fn world_parts(&self) -> Vec<Shape> {
        let (p, angle, sx, sy, local) = match &self.geom {
            Geom::Symbol { p, angle, sx, sy, local, .. } => (p, angle, sx, sy, local),
            Geom::Wall { .. } => return crate::arch::wall_parts(self),
            Geom::Opening { .. } => return crate::arch::opening_parts(self),
            _ => return vec![],
        };
        let o = P::new(0.0, 0.0);
        local
            .iter()
            .map(|s| {
                let mut s = s.clone();
                if (*sx - 1.0).abs() > 1e-12 || (*sy - 1.0).abs() > 1e-12 {
                    s.scale_about(o, *sx, *sy);
                }
                if angle.abs() > 1e-12 {
                    s.rotate_about(o, *angle);
                }
                s.translate(p.x, p.y);
                s
            })
            .collect()
    }
}

/// 置いたシンボルを anchor 基準で横 kx・縦 ky 倍したときの、向きと倍率の変わり方。
/// 反転（マイナス）は向きを逆回りにし、回したシンボルの縦横違いの拡大は90度単位のときだけ正確に、それ以外はそろえた倍率にする
pub fn scale_symbol(angle: &mut f64, sx: &mut f64, sy: &mut f64, kx: f64, ky: f64) {
    let (mx, my) = (kx.signum(), ky.signum());
    // diag(mx,my)·R(a) = R(a')·diag(mx,my)
    if mx * my < 0.0 {
        *angle = -*angle;
    }
    *sx *= mx;
    *sy *= my;
    let (ax, ay) = (kx.abs(), ky.abs());
    if (ax - ay).abs() < 1e-12 {
        *sx *= ax;
        *sy *= ay;
        return;
    }
    let q = angle.rem_euclid(std::f64::consts::PI) / std::f64::consts::FRAC_PI_2; // 0〜2
    if q.min(2.0 - q) < 1e-6 {
        *sx *= ax;
        *sy *= ay;
    } else if (q - 1.0).abs() < 1e-6 {
        *sx *= ay;
        *sy *= ax;
    } else {
        let k = (ax * ay).sqrt();
        *sx *= k;
        *sy *= k;
    }
}

impl Doc {
    pub fn symbol(&self, id: u32) -> Option<&SymbolDef> {
        self.symbols.iter().find(|d| d.id == id)
    }

    pub fn new_symbol_id(&self) -> u32 {
        self.symbols.iter().map(|d| d.id).max().map_or(1, |m| m + 1)
    }

    /// 置いたシンボルに中身の写しを入れ直す（読み込み、部品の編集、元に戻すのあと）
    pub fn refresh_symbols(&mut self) {
        let defs: HashMap<u32, Vec<Shape>> = self.symbols.iter().map(|d| (d.id, d.shapes.clone())).collect();
        let mut memo: HashMap<u32, Arc<Vec<Shape>>> = HashMap::new();
        for id in defs.keys().copied().collect::<Vec<_>>() {
            resolve(id, &defs, &mut memo, 0);
        }
        let fill = |shapes: &mut Vec<Shape>, memo: &HashMap<u32, Arc<Vec<Shape>>>| {
            for s in shapes {
                if let Geom::Symbol { id, local, .. } = &mut s.geom {
                    *local = memo.get(id).cloned().unwrap_or_default();
                }
            }
        };
        fill(&mut self.shapes, &memo);
        let mut defs_out = std::mem::take(&mut self.symbols);
        for d in &mut defs_out {
            fill(&mut d.shapes, &memo);
        }
        self.symbols = defs_out;
    }

    /// 選んだ図形からシンボルを作る。挿入点は外枠の中心。新しいシンボルの id を返す
    pub fn make_symbol(&mut self, name: &str, idx: &[usize]) -> Option<u32> {
        let bb = idx.iter().filter_map(|&i| self.shapes.get(i)).map(|s| s.bbox()).reduce(|a, b| a.union(b))?;
        let c = bb.min.mid(bb.max);
        let shapes = idx
            .iter()
            .filter_map(|&i| self.shapes.get(i))
            .map(|s| {
                let mut s = s.clone();
                s.translate(-c.x, -c.y);
                s
            })
            .collect();
        let id = self.new_symbol_id();
        self.symbols.push(SymbolDef { id, name: name.to_owned(), shapes });
        self.refresh_symbols();
        Some(id)
    }

    /// シンボルを1つ置いた図形を作る（定義の中の入れ子は refresh_symbols で写しが入っている）
    pub fn symbol_instance(&self, id: u32, p: P, angle: f64) -> Shape {
        let local = self.symbol(id).map(|d| Arc::new(d.shapes.clone())).unwrap_or_default();
        Shape { geom: Geom::Symbol { id, p, angle, sx: 1.0, sy: 1.0, local }, weight: 0.25, layer: self.active_layer, class: self.active_class, style: Style::default() }
    }

    /// 図面で使っている数
    pub fn symbol_uses(&self, id: u32) -> usize {
        self.shapes.iter().filter(|s| matches!(s.geom, Geom::Symbol { id: j, .. } if j == id)).count()
    }

    /// シンボルを消す。置いてあったものは、中身の図形に分解して残す
    pub fn delete_symbol(&mut self, id: u32) {
        let mut out = Vec::with_capacity(self.shapes.len());
        for s in std::mem::take(&mut self.shapes) {
            if matches!(s.geom, Geom::Symbol { id: j, .. } if j == id) {
                out.extend(explode_one(&s));
            } else {
                out.push(s);
            }
        }
        self.shapes = out;
        for d in &mut self.symbols {
            let shapes = std::mem::take(&mut d.shapes);
            d.shapes = shapes.into_iter().flat_map(|s| if matches!(s.geom, Geom::Symbol { id: j, .. } if j == id) { explode_one(&s) } else { vec![s] }).collect();
        }
        self.symbols.retain(|d| d.id != id);
        self.refresh_symbols();
    }

    /// シンボル id の中に、シンボル target が（入れ子も含めて）入っているか
    pub fn symbol_contains(&self, id: u32, target: u32) -> bool {
        fn walk(doc: &Doc, id: u32, target: u32, depth: usize) -> bool {
            if id == target {
                return true;
            }
            if depth > MAX_DEPTH {
                return false;
            }
            doc.symbol(id).is_some_and(|d| d.shapes.iter().any(|s| matches!(s.geom, Geom::Symbol { id: j, .. } if walk(doc, j, target, depth + 1))))
        }
        walk(self, id, target, 0)
    }

    /// 図形と、それが使っているシンボル（入れ子も）の定義
    pub fn symbols_used_by(&self, shapes: &[Shape]) -> Vec<SymbolDef> {
        let mut ids: Vec<u32> = vec![];
        let mut stack: Vec<u32> = shapes.iter().filter_map(|s| if let Geom::Symbol { id, .. } = s.geom { Some(id) } else { None }).collect();
        while let Some(id) = stack.pop() {
            if ids.contains(&id) {
                continue;
            }
            if let Some(d) = self.symbol(id) {
                ids.push(id);
                stack.extend(d.shapes.iter().filter_map(|s| if let Geom::Symbol { id, .. } = s.geom { Some(id) } else { None }));
            }
        }
        self.symbols.iter().filter(|d| ids.contains(&d.id)).cloned().collect()
    }

    /// よその図面から来たシンボルの定義を取り込み、図形の中の番号を付け替える。
    /// 同じ名前のシンボルがあればそれを使う
    pub fn adopt_symbols(&mut self, defs: &[SymbolDef], shapes: &mut [Shape]) {
        let mut map: HashMap<u32, u32> = HashMap::new();
        let mut added: Vec<SymbolDef> = vec![];
        for d in defs {
            if let Some(mine) = self.symbols.iter().find(|m| m.name == d.name) {
                map.insert(d.id, mine.id);
            } else {
                let id = self.new_symbol_id().max(added.iter().map(|a| a.id + 1).max().unwrap_or(0));
                map.insert(d.id, id);
                added.push(SymbolDef { id, name: d.name.clone(), shapes: d.shapes.clone() });
            }
        }
        let remap = |s: &mut Shape| {
            if let Geom::Symbol { id, .. } = &mut s.geom {
                if let Some(&n) = map.get(id) {
                    *id = n;
                }
            }
        };
        for d in &mut added {
            d.shapes.iter_mut().for_each(remap);
        }
        shapes.iter_mut().for_each(remap);
        self.symbols.extend(added);
        self.refresh_symbols();
        let fill: HashMap<u32, Arc<Vec<Shape>>> = self.symbols.iter().map(|d| (d.id, Arc::new(d.shapes.clone()))).collect();
        for s in shapes.iter_mut() {
            if let Geom::Symbol { id, local, .. } = &mut s.geom {
                if let Some(l) = fill.get(id) {
                    *local = l.clone();
                }
            }
        }
    }
}

/// 置いたシンボル1つを中身の図形に分ける（レイヤは置いた所のもの）
pub fn explode_one(s: &Shape) -> Vec<Shape> {
    s.world_parts()
        .into_iter()
        .map(|mut p| {
            p.layer = s.layer;
            p
        })
        .collect()
}

/// 置いたシンボルの中身と、それぞれの見え方（置いたものの見え方 vis と、中身のクラスの見え方 part_vis を合わせる）
pub fn parts_with_vis(s: &Shape, vis: Vis, part_vis: &dyn Fn(&Shape) -> Vis) -> Vec<(Shape, Vis)> {
    flatten(std::slice::from_ref(s))
        .into_iter()
        .map(|p| {
            let v = vis.combine(part_vis(&p));
            (p, v)
        })
        .filter(|(_, v)| *v != Vis::Hide)
        .collect()
}

/// 入れ子のシンボルも中身の図形にばらす（DXFやPDFで使う）
pub fn flatten(shapes: &[Shape]) -> Vec<Shape> {
    fn go(s: &Shape, depth: usize, out: &mut Vec<Shape>) {
        if s.geom.is_compound() {
            if depth < MAX_DEPTH {
                for p in explode_one(s) {
                    go(&p, depth + 1, out);
                }
            }
        } else {
            out.push(s.clone());
        }
    }
    let mut out = vec![];
    for s in shapes {
        go(s, 0, &mut out);
    }
    out
}

fn resolve(id: u32, defs: &HashMap<u32, Vec<Shape>>, memo: &mut HashMap<u32, Arc<Vec<Shape>>>, depth: usize) -> Arc<Vec<Shape>> {
    if let Some(v) = memo.get(&id) {
        return v.clone();
    }
    let Some(src) = defs.get(&id) else { return Arc::default() };
    if depth > MAX_DEPTH {
        return Arc::default();
    }
    let mut v = src.clone();
    for s in &mut v {
        if let Geom::Symbol { id: inner, local, .. } = &mut s.geom {
            *local = resolve(*inner, defs, memo, depth + 1);
        }
    }
    // 中の壁の角のつながりとドア・窓の切り欠き
    let mut tmp = Doc { shapes: v, ..Default::default() };
    tmp.refresh_arch();
    let v = Arc::new(tmp.shapes);
    memo.insert(id, v.clone());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(ax: f64, ay: f64, bx: f64, by: f64) -> Shape {
        Shape { geom: Geom::Rect { a: P::new(ax, ay), b: P::new(bx, by) }, weight: 0.25, layer: 0, class: 0, style: Style::default() }
    }

    #[test]
    fn make_place_and_edit() {
        let mut d = Doc { shapes: vec![rect(100.0, 100.0, 300.0, 200.0)], ..Default::default() };
        let id = d.make_symbol("机", &[0]).unwrap();
        assert_eq!(d.symbol(id).unwrap().shapes[0].bbox().min, P::new(-100.0, -50.0));
        d.shapes.push(d.symbol_instance(id, P::new(1000.0, 0.0), std::f64::consts::FRAC_PI_2));
        let bb = d.shapes[1].bbox();
        assert!((bb.w() - 100.0).abs() < 1e-6 && (bb.h() - 200.0).abs() < 1e-6);
        assert!((bb.min.x - 950.0).abs() < 1e-6);
        // 部品を直すと置いたものも変わる
        d.symbols[0].shapes[0] = rect(-100.0, -50.0, 100.0, 150.0);
        d.refresh_symbols();
        assert!((d.shapes[1].bbox().w() - 200.0).abs() < 1e-6);
        // 保存して読み込んでも中身が戻る
        let back = Doc::from_file_str(&d.to_file_string()).unwrap();
        assert!((back.shapes[1].bbox().w() - 200.0).abs() < 1e-6);
    }

    #[test]
    fn mirror_and_rotate_follow_parts() {
        let mut d = Doc { shapes: vec![rect(0.0, 0.0, 200.0, 100.0), Shape { geom: Geom::Line { a: P::new(0.0, 0.0), b: P::new(200.0, 100.0) }, ..rect(0.0, 0.0, 0.0, 0.0) }], ..Default::default() };
        let id = d.make_symbol("x", &[0, 1]).unwrap();
        let mut s = d.symbol_instance(id, P::new(0.0, 0.0), 0.3);
        let before: Vec<P> = s.world_parts().iter().flat_map(|p| p.snap_points()).map(|(p, _)| p).collect();
        s.scale_about(P::new(50.0, 0.0), -1.0, 1.0);
        let after: Vec<P> = s.world_parts().iter().flat_map(|p| p.snap_points()).map(|(p, _)| p).collect();
        for q in &before {
            let m = P::new(100.0 - q.x, q.y);
            assert!(after.iter().any(|a| a.dist(m) < 1e-6), "{m:?}");
        }
    }

    #[test]
    fn nested_and_delete() {
        let mut d = Doc { shapes: vec![rect(0.0, 0.0, 10.0, 10.0)], ..Default::default() };
        let a = d.make_symbol("a", &[0]).unwrap();
        d.shapes = vec![d.symbol_instance(a, P::new(0.0, 0.0), 0.0), rect(20.0, 0.0, 30.0, 10.0)];
        let b = d.make_symbol("b", &[0, 1]).unwrap();
        d.shapes = vec![d.symbol_instance(b, P::new(100.0, 0.0), 0.0)];
        assert_eq!(flatten(&d.shapes).len(), 2);
        assert!(d.symbol_contains(b, a));
        d.delete_symbol(a);
        assert_eq!(flatten(&d.shapes).len(), 2);
        assert!(d.symbol(a).is_none());
    }

    #[test]
    fn exports_explode_symbols() {
        let mut d = Doc { shapes: vec![rect(0.0, 0.0, 10.0, 10.0)], ..Default::default() };
        let a = d.make_symbol("a", &[0]).unwrap();
        d.shapes = vec![d.symbol_instance(a, P::new(0.0, 0.0), 0.0), d.symbol_instance(a, P::new(100.0, 0.0), 1.0)];
        let dxf = String::from_utf8_lossy(&crate::dxf::export(&d)).into_owned();
        assert_eq!(dxf.lines().filter(|l| l.trim() == "POLYLINE").count(), 2);
        assert!(crate::pdf::export(&d, crate::pdf::Paper::A4, true, None).is_ok());
    }

    #[test]
    fn walls_inside_symbol_keep_shape() {
        use crate::arch::*;
        let mut st = Style::default();
        st.fill = FillKind::Solid;
        let wall = |ax: f64, ay: f64, bx: f64, by: f64| Shape { geom: Geom::Wall { a: P::new(ax, ay), b: P::new(bx, by), t: 100.0, cache: WallCache::default() }, weight: 0.35, layer: 0, class: 0, style: st };
        let door = Shape { geom: Geom::Opening { p: P::new(500.0, 0.0), angle: 0.0, w: 400.0, t: 0.0, kind: OpeningKind::Door, hinge: false, swing: false, h: 2000.0, mark: String::new() }, weight: 0.13, layer: 0, class: 0, style: Style::default() };
        let mut d = Doc { shapes: vec![wall(0.0, 0.0, 1000.0, 0.0), wall(1000.0, 0.0, 1000.0, 1000.0), door], ..Default::default() };
        d.refresh_arch();
        let before: Vec<Shape> = flatten(&d.shapes);
        let bb = |v: &[Shape]| v.iter().map(|s| s.bbox()).reduce(|a, b| a.union(b)).unwrap();
        let c = { let b = bb(&d.shapes); b.min.mid(b.max) };
        let id = d.make_symbol("部屋", &[0, 1, 2]).unwrap();
        // 置いた所で元と同じ形（同じ数の部品、同じ外枠）
        let inst = d.symbol_instance(id, c, 0.0);
        let after = flatten(std::slice::from_ref(&inst));
        assert_eq!(after.len(), before.len());
        let (b1, b2) = (bb(&before), bb(&after));
        assert!(b1.min.dist(b2.min) < 1e-6 && b1.max.dist(b2.max) < 1e-6, "{b1:?} {b2:?}");
    }

    #[test]
    fn moved_and_mirrored_wall_keeps_its_shape() {
        use crate::arch::*;
        let w0 = Shape { geom: Geom::Wall { a: P::new(0.0, 0.0), b: P::new(1000.0, 0.0), t: 100.0, cache: WallCache::default() }, weight: 0.35, layer: 0, class: 0, style: Style::default() };
        let mut d = Doc { shapes: vec![w0.clone()], ..Default::default() };
        d.refresh_arch();
        let pts = |s: &Shape| {
            let mut v: Vec<(i64, i64)> = wall_parts(s).iter().flat_map(|p| p.segments()).flat_map(|(a, b)| [a, b]).map(|p| (p.x.round() as i64, p.y.round() as i64)).collect();
            v.sort();
            v.dedup();
            v
        };
        // 計算済みの壁を動かす・回す・反転しても、計算し直した形と同じ
        let mut w = d.shapes[0].clone();
        w.translate(300.0, 200.0);
        w.rotate_about(P::new(0.0, 0.0), 0.5);
        w.scale_about(P::new(0.0, 0.0), 1.0, -1.0);
        let mut fresh = w0.clone();
        fresh.translate(300.0, 200.0);
        fresh.rotate_about(P::new(0.0, 0.0), 0.5);
        fresh.scale_about(P::new(0.0, 0.0), 1.0, -1.0);
        assert_eq!(pts(&w), pts(&fresh));
    }
}
