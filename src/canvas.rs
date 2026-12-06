//! The drawing document: page size, layers, brush engine and undo history.

/// A4 page at 150 dots per inch.
pub const PAGE_SHORT: usize = 1240;
pub const PAGE_LONG: usize = 1754;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BrushKind {
    Stylo,
    Gomme,
}

impl BrushKind {
    pub const ALL: [BrushKind; 2] = [BrushKind::Stylo, BrushKind::Gomme];

    pub fn name(self) -> &'static str {
        match self {
            BrushKind::Stylo => "Stylo",
            BrushKind::Gomme => "Gomme",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            BrushKind::Stylo => "Trait net, lisse et régulier",
            BrushKind::Gomme => "Efface le calque actif",
        }
    }

    fn spacing(self) -> f32 {
        0.06
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Paysage,
}

pub struct Layer {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    /// Pixel d'une image vierge pour ce calque (blanc pour le calque « Blanc »).
    pub blank: [u8; 4],
    /// Straight (non-premultiplied) RGBA.
    pub pixels: Vec<[u8; 4]>,
}

/// Nombre maximal d'images d'une animation.
pub const MAX_FRAMES: usize = 200;

/// Pixels d'un calque, compressés par plages de pixels identiques (les calques
/// presque vides tiennent en quelques octets : 100 images restent légères).
#[derive(Clone)]
struct Packed(Vec<([u8; 4], u32)>);

impl Packed {
    fn pack(px: &[[u8; 4]]) -> Packed {
        let mut runs: Vec<([u8; 4], u32)> = Vec::new();
        for p in px {
            match runs.last_mut() {
                Some((c, n)) if c == p => *n += 1,
                _ => runs.push((*p, 1)),
            }
        }
        runs.shrink_to_fit();
        Packed(runs)
    }

    fn unpack(&self, len: usize) -> Vec<[u8; 4]> {
        let mut out = Vec::with_capacity(len);
        for (c, n) in &self.0 {
            out.resize(out.len() + *n as usize, *c);
        }
        out.resize(len, [0, 0, 0, 0]);
        out
    }
}

/// Une image de l'animation rangée en mémoire : un calque compressé par identifiant.
/// Un calque absent de la liste est vierge.
type FrameData = Vec<(u64, Packed)>;

#[derive(Clone, Copy, Debug)]
pub struct IRect {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize, // exclusive
    pub y1: usize, // exclusive
}

impl IRect {
    fn union(a: Option<IRect>, b: IRect) -> IRect {
        match a {
            None => b,
            Some(a) => IRect {
                x0: a.x0.min(b.x0),
                y0: a.y0.min(b.y0),
                x1: a.x1.max(b.x1),
                y1: a.y1.max(b.y1),
            },
        }
    }
    fn width(&self) -> usize {
        self.x1 - self.x0
    }
    fn height(&self) -> usize {
        self.y1 - self.y0
    }
}

struct UndoEntry {
    layer_id: u64,
    rect: IRect,
    pixels: Vec<[u8; 4]>,
}

#[derive(Clone, Copy)]
pub struct BrushSettings {
    pub kind: BrushKind,
    pub size: f32,
    pub opacity: f32,
    pub color: [u8; 3],
}

struct Stroke {
    layer: usize,
    settings: BrushSettings,
    last: (f32, f32),
    carry: f32,
    bbox: Option<IRect>,
    /// Stabilised pointer position and the recent curve points.
    smooth: (f32, f32),
    raw: (f32, f32),
    pts: Vec<(f32, f32)>,
}

pub struct Document {
    pub w: usize,
    pub h: usize,
    pub orientation: Orientation,
    pub layers: Vec<Layer>,
    pub active: usize,
    next_id: u64,
    /// Opaque composite of all visible layers over white paper.
    pub composite: Vec<[u8; 4]>,
    pub dirty: Option<IRect>,
    pub size_changed: bool,
    stroke: Option<Stroke>,
    before: Vec<[u8; 4]>,
    mask: Vec<f32>,
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
    /// Images de l'animation. L'image courante est dans `layers` ; sa case ici
    /// n'est remplie que lorsqu'on la quitte.
    frames: Vec<FrameData>,
    current: usize,
    /// L'image précédente (en transparence) doit être recalculée.
    pub onion_dirty: bool,
}

const MAX_UNDO: usize = 40;
/// How much each new pointer sample pulls the stroke (lower = smoother).
const STABILISER: f32 = 0.28;

impl Document {
    pub fn new(orientation: Orientation) -> Self {
        let (w, h) = dims(orientation);
        let mut doc = Document {
            w,
            h,
            orientation,
            layers: Vec::new(),
            active: 0,
            next_id: 1,
            composite: vec![[255, 255, 255, 255]; w * h],
            dirty: None,
            size_changed: true,
            stroke: None,
            before: Vec::new(),
            mask: vec![0.0; w * h],
            undo: Vec::new(),
            redo: Vec::new(),
            frames: vec![Vec::new()],
            current: 0,
            onion_dirty: true,
        };
        // Default stack, bottom to top: white background, colouring, drawing.
        doc.add_layer();
        doc.layers[0].name = "Blanc".into();
        doc.layers[0].blank = [255, 255, 255, 255];
        doc.layers[0].pixels.fill([255, 255, 255, 255]);
        doc.add_layer();
        doc.layers[1].name = "Coloriage".into();
        doc.add_layer();
        doc.layers[2].name = "Dessin".into();
        doc.active = 2;
        doc
    }

    pub fn full_rect(&self) -> IRect {
        IRect { x0: 0, y0: 0, x1: self.w, y1: self.h }
    }

    fn mark_dirty(&mut self, r: IRect) {
        self.dirty = Some(IRect::union(self.dirty, r));
    }

    // ---------------------------------------------------------------- layers

    pub fn add_layer(&mut self) {
        let id = self.next_id;
        self.next_id += 1;
        let layer = Layer {
            id,
            name: format!("Calque {id}"),
            visible: true,
            opacity: 1.0,
            blank: [0, 0, 0, 0],
            pixels: vec![[0, 0, 0, 0]; self.w * self.h],
        };
        let at = if self.layers.is_empty() { 0 } else { self.active + 1 };
        self.layers.insert(at, layer);
        self.active = at;
    }

    pub fn delete_active_layer(&mut self) {
        if self.layers.len() <= 1 {
            return;
        }
        let removed = self.layers.remove(self.active);
        self.undo.retain(|u| u.layer_id != removed.id);
        self.redo.retain(|u| u.layer_id != removed.id);
        for f in &mut self.frames {
            f.retain(|(id, _)| *id != removed.id);
        }
        self.onion_dirty = true;
        if self.active >= self.layers.len() {
            self.active = self.layers.len() - 1;
        }
        self.mark_dirty(self.full_rect());
    }

    pub fn move_active_layer(&mut self, up: bool) {
        let i = self.active;
        if up && i + 1 < self.layers.len() {
            self.layers.swap(i, i + 1);
            self.active = i + 1;
        } else if !up && i > 0 {
            self.layers.swap(i, i - 1);
            self.active = i - 1;
        } else {
            return;
        }
        self.onion_dirty = true;
        self.mark_dirty(self.full_rect());
    }

    pub fn layers_changed(&mut self) {
        self.onion_dirty = true;
        self.mark_dirty(self.full_rect());
    }

    // ---------------------------------------------------------------- page

    pub fn set_orientation(&mut self, o: Orientation) {
        if o == self.orientation {
            return;
        }
        self.end_stroke();
        let (nw, nh) = dims(o);
        let (ow, oh) = (self.w, self.h);
        // Keep the drawing centred on the new page.
        let off_x = (nw as isize - ow as isize) / 2;
        let off_y = (nh as isize - oh as isize) / 2;
        let recenter = |src: &[[u8; 4]]| -> Vec<[u8; 4]> {
            let mut px = vec![[0u8; 4]; nw * nh];
            for y in 0..nh {
                let sy = y as isize - off_y;
                if sy < 0 || sy >= oh as isize {
                    continue;
                }
                for x in 0..nw {
                    let sx = x as isize - off_x;
                    if sx < 0 || sx >= ow as isize {
                        continue;
                    }
                    px[y * nw + x] = src[sy as usize * ow + sx as usize];
                }
            }
            px
        };
        for layer in &mut self.layers {
            layer.pixels = recenter(&layer.pixels);
        }
        // Les autres images de l'animation suivent le nouveau format.
        for frame in &mut self.frames {
            for (_, packed) in frame.iter_mut() {
                *packed = Packed::pack(&recenter(&packed.unpack(ow * oh)));
            }
        }
        self.w = nw;
        self.h = nh;
        self.orientation = o;
        self.composite = vec![[255, 255, 255, 255]; nw * nh];
        self.mask = vec![0.0; nw * nh];
        self.before = Vec::new();
        self.undo.clear();
        self.redo.clear();
        self.size_changed = true;
        self.onion_dirty = true;
        self.dirty = Some(self.full_rect());
    }

    // ---------------------------------------------------------------- animation

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn current_frame(&self) -> usize {
        self.current
    }

    /// Range les calques de l'image courante (compressés) dans sa case.
    fn store_current(&mut self) {
        self.frames[self.current] = self
            .layers
            .iter()
            .map(|l| (l.id, Packed::pack(&l.pixels)))
            .collect();
    }

    /// Remplit les calques avec l'image `current` ; un calque absent est vierge.
    fn load_current(&mut self) {
        let n = self.w * self.h;
        let data = std::mem::take(&mut self.frames[self.current]);
        for layer in &mut self.layers {
            layer.pixels = match data.iter().find(|(id, _)| *id == layer.id) {
                Some((_, p)) => p.unpack(n),
                None => vec![layer.blank; n],
            };
        }
        self.undo.clear();
        self.redo.clear();
        self.onion_dirty = true;
        self.mark_dirty(self.full_rect());
    }

    pub fn goto_frame(&mut self, i: usize) {
        self.end_stroke();
        if i >= self.frames.len() || i == self.current {
            return;
        }
        self.store_current();
        self.current = i;
        self.load_current();
    }

    /// Ajoute une image après l'image courante (vierge, ou copie de celle-ci)
    /// et s'y place. Renvoie `false` si la limite est atteinte.
    pub fn add_frame(&mut self, copy: bool) -> bool {
        self.end_stroke();
        if self.frames.len() >= MAX_FRAMES {
            return false;
        }
        self.store_current();
        let new = if copy { self.frames[self.current].clone() } else { Vec::new() };
        self.current += 1;
        self.frames.insert(self.current, new);
        self.load_current();
        true
    }

    pub fn delete_frame(&mut self) {
        self.end_stroke();
        if self.frames.len() <= 1 {
            return;
        }
        self.frames.remove(self.current);
        if self.current >= self.frames.len() {
            self.current = self.frames.len() - 1;
        }
        self.load_current();
    }

    /// Dessin de l'image précédente (sans le papier blanc), à moitié transparent, en
    /// RGBA non prémultiplié : pour l'afficher par-dessus l'image courante, comme un
    /// calque de papier calque. `None` pour la première image.
    pub fn onion_rgba(&mut self) -> Option<Vec<u8>> {
        self.onion_dirty = false;
        if self.current == 0 {
            return None;
        }
        let n = self.w * self.h;
        let data = &self.frames[self.current - 1];
        // rgb prémultiplié par l'alpha, puis alpha
        let mut acc = vec![[0.0f32; 4]; n];
        for layer in &self.layers {
            // le calque « papier » (opaque à l'origine) n'est pas montré
            if !layer.visible || layer.opacity <= 0.0 || layer.blank[3] > 0 {
                continue;
            }
            let Some((_, packed)) = data.iter().find(|(id, _)| *id == layer.id) else { continue };
            let mut i = 0usize;
            for (c, count) in &packed.0 {
                let count = *count as usize;
                if c[3] != 0 {
                    let a = c[3] as f32 / 255.0 * layer.opacity;
                    for px in &mut acc[i..(i + count).min(n)] {
                        for k in 0..3 {
                            px[k] = c[k] as f32 * a + px[k] * (1.0 - a);
                        }
                        px[3] = a + px[3] * (1.0 - a);
                    }
                }
                i += count;
            }
        }
        let mut out = Vec::with_capacity(n * 4);
        for px in &acc {
            let a = px[3];
            if a <= 0.001 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                out.push((px[0] / a).round().clamp(0.0, 255.0) as u8);
                out.push((px[1] / a).round().clamp(0.0, 255.0) as u8);
                out.push((px[2] / a).round().clamp(0.0, 255.0) as u8);
                out.push((a * 0.5 * 255.0).round().clamp(0.0, 255.0) as u8);
            }
        }
        Some(out)
    }

    // ---------------------------------------------------------------- compositing

    /// Recomposite the dirty area; returns it so the screen texture can be updated.
    pub fn update_composite(&mut self) -> Option<IRect> {
        let r = self.dirty.take()?;
        let w = self.w;
        let visible: Vec<(&Layer, f32)> = self
            .layers
            .iter()
            .filter(|l| l.visible && l.opacity > 0.0)
            .map(|l| (l, l.opacity))
            .collect();
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let i = y * w + x;
                let (mut cr, mut cg, mut cb) = (255.0f32, 255.0f32, 255.0f32);
                for (l, op) in &visible {
                    let p = l.pixels[i];
                    if p[3] == 0 {
                        continue;
                    }
                    let a = p[3] as f32 / 255.0 * op;
                    cr += (p[0] as f32 - cr) * a;
                    cg += (p[1] as f32 - cg) * a;
                    cb += (p[2] as f32 - cb) * a;
                }
                self.composite[i] = [cr as u8, cg as u8, cb as u8, 255];
            }
        }
        Some(r)
    }

    pub fn composite_rect_rgba(&self, r: IRect) -> Vec<u8> {
        let mut out = Vec::with_capacity(r.width() * r.height() * 4);
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                out.extend_from_slice(&self.composite[y * self.w + x]);
            }
        }
        out
    }

    pub fn rect_size(r: IRect) -> [usize; 2] {
        [r.width(), r.height()]
    }

    // ---------------------------------------------------------------- strokes

    pub fn is_stroking(&self) -> bool {
        self.stroke.is_some()
    }

    pub fn begin_stroke(&mut self, x: f32, y: f32, settings: BrushSettings) {
        self.end_stroke();
        let layer = self.active;
        if !self.layers[layer].visible {
            return;
        }
        self.before.clear();
        self.before.extend_from_slice(&self.layers[layer].pixels);
        self.stroke = Some(Stroke {
            layer,
            settings,
            last: (x, y),
            carry: 0.0,
            bbox: None,
            smooth: (x, y),
            raw: (x, y),
            pts: vec![(x, y), (x, y)],
        });
        self.dab(x, y);
    }

    /// Feed a raw pointer position. Positions are smoothed (to remove the
    /// stair-steps of mouse input) and joined with a Catmull-Rom curve.
    pub fn continue_stroke(&mut self, x: f32, y: f32) {
        let Some(st) = &mut self.stroke else { return };
        st.raw = (x, y);
        let (sx, sy) = st.smooth;
        let k = STABILISER;
        let nx = sx + (x - sx) * k;
        let ny = sy + (y - sy) * k;
        st.smooth = (nx, ny);
        let last = *st.pts.last().unwrap();
        if (nx - last.0).abs() + (ny - last.1).abs() < 0.25 {
            return;
        }
        st.pts.push((nx, ny));
        self.flush_curve(false);
    }

    /// Draw the curve segments that have enough neighbours (or all, at the end).
    fn flush_curve(&mut self, finish: bool) {
        loop {
            let Some(st) = &mut self.stroke else { return };
            let seg = if st.pts.len() >= 4 {
                let s = [st.pts[0], st.pts[1], st.pts[2], st.pts[3]];
                st.pts.remove(0);
                s
            } else if finish && st.pts.len() >= 3 {
                let s = [st.pts[0], st.pts[1], st.pts[2], st.pts[2]];
                st.pts.remove(0);
                s
            } else {
                return;
            };
            let [p0, p1, p2, p3] = seg;
            let len = ((p2.0 - p1.0).powi(2) + (p2.1 - p1.1).powi(2)).sqrt();
            let n = (len / 1.5).ceil().max(1.0) as usize;
            for i in 1..=n {
                let t = i as f32 / n as f32;
                let (t2, t3) = (t * t, t * t * t);
                let cr = |a: f32, b: f32, c: f32, d: f32| {
                    0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                        + (-a + 3.0 * b - 3.0 * c + d) * t3)
                };
                let x = cr(p0.0, p1.0, p2.0, p3.0);
                let y = cr(p0.1, p1.1, p2.1, p3.1);
                self.line_to(x, y);
            }
        }
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let Some(st) = &self.stroke else { return };
        let (lx, ly) = st.last;
        let spacing = (st.settings.size * st.settings.kind.spacing()).max(0.3);
        let dx = x - lx;
        let dy = y - ly;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 1e-3 {
            return;
        }
        let mut t = spacing - st.carry;
        let mut points = Vec::new();
        while t <= dist {
            points.push((lx + dx * t / dist, ly + dy * t / dist));
            t += spacing;
        }
        let carry = dist - (t - spacing);
        if let Some(st) = &mut self.stroke {
            st.last = (x, y);
            st.carry = carry;
        }
        for (px, py) in points {
            self.dab(px, py);
        }
    }

    pub fn end_stroke(&mut self) {
        // finish the curve up to the last smoothed point
        if let Some(st) = &mut self.stroke {
            // ease from the smoothed point to where the pointer really stopped
            let (sx, sy) = st.smooth;
            let (rx, ry) = st.raw;
            for k in [0.5f32, 1.0] {
                let p = (sx + (rx - sx) * k, sy + (ry - sy) * k);
                let last = *st.pts.last().unwrap();
                if (p.0 - last.0).abs() + (p.1 - last.1).abs() >= 0.25 {
                    st.pts.push(p);
                }
            }
        }
        self.flush_curve(true);
        let Some(st) = self.stroke.take() else { return };
        let Some(r) = st.bbox else { return };
        let mut saved = Vec::with_capacity(r.width() * r.height());
        for y in r.y0..r.y1 {
            let row = y * self.w;
            saved.extend_from_slice(&self.before[row + r.x0..row + r.x1]);
            for m in &mut self.mask[row + r.x0..row + r.x1] {
                *m = 0.0;
            }
        }
        self.undo.push(UndoEntry { layer_id: self.layers[st.layer].id, rect: r, pixels: saved });
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn dab(&mut self, cx: f32, cy: f32) {
        let Some(st) = &self.stroke else { return };
        let s = st.settings;
        let li = st.layer;
        let r = (s.size * 0.5).max(0.5);
        let x0 = ((cx - r - 1.0).floor().max(0.0)) as usize;
        let y0 = ((cy - r - 1.0).floor().max(0.0)) as usize;
        let x1 = ((cx + r + 2.0).ceil().max(0.0) as usize).min(self.w);
        let y1 = ((cy + r + 2.0).ceil().max(0.0) as usize).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let rect = IRect { x0, y0, x1, y1 };
        let w = self.w;
        let opacity = s.opacity;
        let [cr, cg, cb] = s.color;
        // Anti-aliased edge about 1.2 px wide, sampled with a 4x4 grid for small sizes.
        let small = r < 4.0;
        let layer = &mut self.layers[li];
        for y in y0..y1 {
            for x in x0..x1 {
                let cov = if small {
                    let mut c = 0.0;
                    for sy in 0..4 {
                        for sx in 0..4 {
                            let dx = x as f32 + (sx as f32 + 0.5) / 4.0 - cx;
                            let dy = y as f32 + (sy as f32 + 0.5) / 4.0 - cy;
                            if dx * dx + dy * dy <= r * r {
                                c += 1.0 / 16.0;
                            }
                        }
                    }
                    c
                } else {
                    let dx = x as f32 + 0.5 - cx;
                    let dy = y as f32 + 0.5 - cy;
                    let d = (dx * dx + dy * dy).sqrt();
                    let t = ((r - d) / 1.2 + 0.5).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                };
                let i = y * w + x;
                let m = &mut self.mask[i];
                *m = m.max(cov);
                let eff = (*m * opacity).clamp(0.0, 1.0);
                let b = self.before[i];
                if eff <= 0.0 {
                    layer.pixels[i] = b;
                    continue;
                }
                let da = b[3] as f32 / 255.0;
                if s.kind == BrushKind::Gomme {
                    let oa = da * (1.0 - eff);
                    layer.pixels[i] = [b[0], b[1], b[2], (oa * 255.0 + 0.5) as u8];
                } else {
                    let oa = eff + da * (1.0 - eff);
                    let mix = |c: u8, bc: u8| -> u8 {
                        let v = (c as f32 * eff + bc as f32 * da * (1.0 - eff)) / oa;
                        (v + 0.5).clamp(0.0, 255.0) as u8
                    };
                    layer.pixels[i] =
                        [mix(cr, b[0]), mix(cg, b[1]), mix(cb, b[2]), (oa * 255.0 + 0.5) as u8];
                }
            }
        }
        if let Some(st) = &mut self.stroke {
            st.bbox = Some(IRect::union(st.bbox, rect));
        }
        self.mark_dirty(rect);
    }

    // ---------------------------------------------------------------- undo

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        self.end_stroke();
        if let Some(e) = self.undo.pop() {
            if let Some(e) = self.swap_entry(e) {
                self.redo.push(e);
            }
        }
    }

    pub fn redo(&mut self) {
        self.end_stroke();
        if let Some(e) = self.redo.pop() {
            if let Some(e) = self.swap_entry(e) {
                self.undo.push(e);
            }
        }
    }

    fn swap_entry(&mut self, mut e: UndoEntry) -> Option<UndoEntry> {
        let li = self.layers.iter().position(|l| l.id == e.layer_id)?;
        let w = self.w;
        let r = e.rect;
        let rw = r.width();
        let layer = &mut self.layers[li];
        for (row, y) in (r.y0..r.y1).enumerate() {
            let a = &mut layer.pixels[y * w + r.x0..y * w + r.x1];
            let b = &mut e.pixels[row * rw..(row + 1) * rw];
            a.swap_with_slice(b);
        }
        self.mark_dirty(r);
        Some(e)
    }
}

fn dims(o: Orientation) -> (usize, usize) {
    match o {
        Orientation::Portrait => (PAGE_SHORT, PAGE_LONG),
        Orientation::Paysage => (PAGE_LONG, PAGE_SHORT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_layers_pen_eraser_undo() {
        let mut doc = Document::new(Orientation::Paysage);
        assert_eq!((doc.w, doc.h), (PAGE_LONG, PAGE_SHORT));
        let names: Vec<&str> = doc.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Blanc", "Coloriage", "Dessin"]);
        assert_eq!(doc.active, 2);
        // Mouse-like input: integer positions every ~3 px (like a zoomed-out view).
        for (row, size) in [(1usize, 3.0f32), (2, 6.0), (3, 12.0), (4, 24.0)] {
            let s = BrushSettings { kind: BrushKind::Stylo, size, opacity: 1.0, color: [30, 136, 229] };
            let y0 = row as f32 * 220.0;
            doc.begin_stroke(100.0, y0, s);
            for k in 0..=500 {
                let x = 100.0 + k as f32 * 3.0;
                let y = y0 + (k as f32 * 0.02).sin() * 80.0;
                doc.continue_stroke((x / 3.0).round() * 3.0, (y / 3.0).round() * 3.0);
            }
            doc.end_stroke();
        }
        let e = BrushSettings { kind: BrushKind::Gomme, size: 60.0, opacity: 1.0, color: [0, 0, 0] };
        doc.begin_stroke(800.0, 1100.0, e);
        doc.continue_stroke(1000.0, 1100.0);
        doc.end_stroke();
        doc.undo();
        doc.redo();
        doc.dirty = Some(doc.full_rect());
        doc.update_composite();
        save(&doc, "shots/test-paysage.png");
    }

    #[test]
    fn animation_frames() {
        let mut doc = Document::new(Orientation::Paysage);
        let s = BrushSettings { kind: BrushKind::Stylo, size: 20.0, opacity: 1.0, color: [200, 0, 0] };
        // Une image par trait, jusqu'à la limite.
        for k in 0..MAX_FRAMES {
            let y = 100.0 + k as f32 * 4.0;
            doc.begin_stroke(100.0, y, s);
            doc.continue_stroke(600.0, y);
            doc.end_stroke();
            if k + 1 < MAX_FRAMES {
                assert!(doc.add_frame(false));
            }
        }
        assert_eq!(doc.frame_count(), MAX_FRAMES);
        assert!(!doc.add_frame(false), "la limite doit être respectée");
        // Une image blanche garde le papier blanc.
        doc.goto_frame(0);
        assert_eq!(doc.layers[0].pixels[0], [255, 255, 255, 255]);
        let drawn = doc.layers[2].pixels.iter().filter(|p| p[3] > 0).count();
        assert!(drawn > 0);
        // Le dessin de l'image 0 revient intact après un tour des images.
        for i in [50, 199, 0] {
            doc.goto_frame(i);
        }
        assert_eq!(doc.layers[2].pixels.iter().filter(|p| p[3] > 0).count(), drawn);
        // Dupliquer, puis changer de format : toutes les images suivent.
        assert!(doc.frame_count() == MAX_FRAMES);
        doc.delete_frame();
        assert!(doc.add_frame(true));
        assert_eq!(doc.layers[2].pixels.iter().filter(|p| p[3] > 0).count() > 0, true);
        doc.set_orientation(Orientation::Portrait);
        doc.goto_frame(7);
        assert_eq!(doc.layers[2].pixels.len(), doc.w * doc.h);
    }

    #[test]
    fn onion_skin_shows_previous_frame_at_half_opacity() {
        let mut doc = Document::new(Orientation::Paysage);
        assert!(doc.onion_rgba().is_none(), "rien avant la première image");
        let s = BrushSettings { kind: BrushKind::Stylo, size: 20.0, opacity: 1.0, color: [200, 0, 0] };
        doc.begin_stroke(100.0, 100.0, s);
        doc.continue_stroke(400.0, 100.0);
        doc.end_stroke();
        assert!(doc.add_frame(false));
        assert!(doc.onion_dirty);
        let px = doc.onion_rgba().expect("l'image 2 montre l'image 1");
        assert!(!doc.onion_dirty);
        let at = (100 * doc.w + 250) * 4;
        assert_eq!(&px[at..at + 3], &[200, 0, 0], "couleur d'origine");
        assert!((px[at + 3] as i32 - 128).abs() <= 1, "alpha 50 % : {}", px[at + 3]);
        // le papier blanc n'est pas montré
        assert_eq!(px[3], 0);
        // l'image courante, elle, est vierge
        assert!(doc.layers[2].pixels.iter().all(|p| p[3] == 0));
    }

    fn save(doc: &Document, path: &str) {
        let mut buf = Vec::new();
        for p in &doc.composite {
            buf.extend_from_slice(p);
        }
        image::save_buffer(path, &buf, doc.w as u32, doc.h as u32, image::ExtendedColorType::Rgba8).unwrap();
    }
}
