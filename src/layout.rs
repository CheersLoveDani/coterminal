//! Tiled pane layout: weighted columns, each holding weighted rows.
use egui::{Pos2, Rect, pos2, vec2};
use serde::{Deserialize, Serialize};

pub const MIN_PANE: f32 = 160.0;
pub const MAX_PANES: usize = 12;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Cell {
    pub pane: usize,
    pub h: f32,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Col {
    pub w: f32,
    pub rows: Vec<Cell>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Layout {
    pub cols: Vec<Col>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone {
    Swap,
    Left,
    Right,
    Above,
    Below,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Split {
    /// Between column `i` and `i + 1`.
    Col(usize),
    /// In column `c`, between row `r` and `r + 1`.
    Row(usize, usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    Single,
    TwoCols,
    TwoRows,
    MainSide,
    ThreeCols,
    Grid2x2,
    Grid3x2,
}

impl Preset {
    pub const ALL: [Preset; 7] = [Preset::Single, Preset::TwoCols, Preset::TwoRows, Preset::MainSide, Preset::ThreeCols, Preset::Grid2x2, Preset::Grid3x2];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Single => "Single",
            Preset::TwoCols => "Two side by side",
            Preset::TwoRows => "Two stacked",
            Preset::MainSide => "Main + two side",
            Preset::ThreeCols => "Three columns",
            Preset::Grid2x2 => "Grid 2×2",
            Preset::Grid3x2 => "Grid 3×2",
        }
    }

    /// Column shapes as (width weight, rows).
    pub fn shape(self) -> &'static [(f32, usize)] {
        match self {
            Preset::Single => &[(1.0, 1)],
            Preset::TwoCols => &[(1.0, 1), (1.0, 1)],
            Preset::TwoRows => &[(1.0, 2)],
            Preset::MainSide => &[(1.5, 1), (1.0, 2)],
            Preset::ThreeCols => &[(1.0, 1), (1.0, 1), (1.0, 1)],
            Preset::Grid2x2 => &[(1.0, 2), (1.0, 2)],
            Preset::Grid3x2 => &[(1.0, 2), (1.0, 2), (1.0, 2)],
        }
    }

    pub fn panes(self) -> usize {
        self.shape().iter().map(|(_, r)| r).sum()
    }

    /// Panes are numbered left to right, top to bottom.
    pub fn build(self) -> Layout {
        let shape = self.shape();
        let mut cols: Vec<Col> = shape.iter().map(|(w, _)| Col { w: *w, rows: Vec::new() }).collect();
        let max_rows = shape.iter().map(|(_, r)| *r).max().unwrap_or(1);
        let mut pane = 0;
        for row in 0..max_rows {
            for (c, (_, rows)) in shape.iter().enumerate() {
                if row < *rows {
                    cols[c].rows.push(Cell { pane, h: 1.0 });
                    pane += 1;
                }
            }
        }
        Layout { cols }
    }
}

impl Layout {
    /// The classic arrangement: as square as possible, filled row by row.
    pub fn grid(n: usize) -> Self {
        let n = n.max(1);
        let ncols = (n as f32).sqrt().ceil() as usize;
        let mut cols: Vec<Col> = (0..ncols.min(n)).map(|_| Col { w: 1.0, rows: Vec::new() }).collect();
        for pane in 0..n {
            cols[pane % ncols].rows.push(Cell { pane, h: 1.0 });
        }
        Self { cols }
    }

    /// True when every pane 0..n appears exactly once and all weights are sane.
    pub fn valid(&self, n: usize) -> bool {
        let mut seen = vec![false; n];
        let mut count = 0;
        for col in &self.cols {
            if col.rows.is_empty() || !(col.w.is_finite() && col.w > 0.0) {
                return false;
            }
            for cell in &col.rows {
                if cell.pane >= n || seen[cell.pane] || !(cell.h.is_finite() && cell.h > 0.0) {
                    return false;
                }
                seen[cell.pane] = true;
                count += 1;
            }
        }
        count == n
    }

    pub fn len(&self) -> usize {
        self.cols.iter().map(|c| c.rows.len()).sum()
    }

    fn col_spans(&self, area: Rect, gap: f32) -> Vec<(f32, f32)> {
        let avail = (area.width() - gap * (self.cols.len().saturating_sub(1)) as f32).max(1.0);
        let total: f32 = self.cols.iter().map(|c| c.w).sum();
        let mut x = area.left();
        self.cols
            .iter()
            .map(|c| {
                let w = avail * c.w / total;
                let span = (x, x + w);
                x += w + gap;
                span
            })
            .collect()
    }

    fn row_spans(col: &Col, area: Rect, gap: f32) -> Vec<(f32, f32)> {
        let avail = (area.height() - gap * (col.rows.len().saturating_sub(1)) as f32).max(1.0);
        let total: f32 = col.rows.iter().map(|r| r.h).sum();
        let mut y = area.top();
        col.rows
            .iter()
            .map(|r| {
                let h = avail * r.h / total;
                let span = (y, y + h);
                y += h + gap;
                span
            })
            .collect()
    }

    pub fn rects(&self, area: Rect, gap: f32) -> Vec<(usize, Rect)> {
        let mut out = Vec::with_capacity(self.len());
        for (col, (x0, x1)) in self.cols.iter().zip(self.col_spans(area, gap)) {
            for (cell, (y0, y1)) in col.rows.iter().zip(Self::row_spans(col, area, gap)) {
                out.push((cell.pane, Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)).round()));
            }
        }
        out
    }

    /// The draggable strips between panes.
    pub fn splitters(&self, area: Rect, gap: f32) -> Vec<(Split, Rect)> {
        let mut out = Vec::new();
        let spans = self.col_spans(area, gap);
        for (c, (col, (x0, x1))) in self.cols.iter().zip(&spans).enumerate() {
            if c + 1 < self.cols.len() {
                out.push((Split::Col(c), Rect::from_min_max(pos2(*x1, area.top()), pos2(x1 + gap, area.bottom()))));
            }
            let rows = Self::row_spans(col, area, gap);
            for r in 0..rows.len().saturating_sub(1) {
                out.push((Split::Row(c, r), Rect::from_min_max(pos2(*x0, rows[r].1), pos2(*x1, rows[r].1 + gap))));
            }
        }
        out
    }

    /// Move a splitter by `delta` points, keeping both neighbours above the minimum size.
    pub fn drag_split(&mut self, split: Split, delta: f32, area: Rect, gap: f32) {
        fn shift(a: &mut f32, b: &mut f32, delta: f32, per_weight: f32) {
            let total = *a + *b;
            let min = (MIN_PANE / per_weight).min(total * 0.45);
            let na = (*a + delta / per_weight).clamp(min, total - min);
            *a = na;
            *b = total - na;
        }
        match split {
            Split::Col(c) if c + 1 < self.cols.len() => {
                let avail = (area.width() - gap * (self.cols.len() - 1) as f32).max(1.0);
                let total: f32 = self.cols.iter().map(|c| c.w).sum();
                let (l, r) = self.cols.split_at_mut(c + 1);
                shift(&mut l[c].w, &mut r[0].w, delta, avail / total);
            }
            Split::Row(c, r) if c < self.cols.len() && r + 1 < self.cols[c].rows.len() => {
                let col = &mut self.cols[c];
                let avail = (area.height() - gap * (col.rows.len() - 1) as f32).max(1.0);
                let total: f32 = col.rows.iter().map(|r| r.h).sum();
                let (a, b) = col.rows.split_at_mut(r + 1);
                shift(&mut a[r].h, &mut b[0].h, delta, avail / total);
            }
            _ => {}
        }
    }

    /// Give the two neighbours of a splitter equal shares.
    pub fn equalize(&mut self, split: Split) {
        match split {
            Split::Col(c) if c + 1 < self.cols.len() => {
                let half = (self.cols[c].w + self.cols[c + 1].w) / 2.0;
                self.cols[c].w = half;
                self.cols[c + 1].w = half;
            }
            Split::Row(c, r) if c < self.cols.len() && r + 1 < self.cols[c].rows.len() => {
                let rows = &mut self.cols[c].rows;
                let half = (rows[r].h + rows[r + 1].h) / 2.0;
                rows[r].h = half;
                rows[r + 1].h = half;
            }
            _ => {}
        }
    }

    pub fn equalize_all(&mut self) {
        for col in &mut self.cols {
            col.w = 1.0;
            for cell in &mut col.rows {
                cell.h = 1.0;
            }
        }
    }

    fn find(&self, pane: usize) -> Option<(usize, usize)> {
        self.cols.iter().enumerate().find_map(|(c, col)| col.rows.iter().position(|cell| cell.pane == pane).map(|r| (c, r)))
    }

    pub fn swap(&mut self, a: usize, b: usize) {
        for col in &mut self.cols {
            for cell in &mut col.rows {
                cell.pane = if cell.pane == a {
                    b
                } else if cell.pane == b {
                    a
                } else {
                    cell.pane
                };
            }
        }
    }

    fn detach(&mut self, pane: usize) {
        if let Some((c, r)) = self.find(pane) {
            self.cols[c].rows.remove(r);
            if self.cols[c].rows.is_empty() {
                self.cols.remove(c);
            }
        }
    }

    /// Drop `src` onto `dst`: swap places, or dock beside it.
    pub fn move_to(&mut self, src: usize, dst: usize, zone: Zone) {
        if src == dst || self.find(src).is_none() || self.find(dst).is_none() {
            return;
        }
        if zone == Zone::Swap {
            self.swap(src, dst);
            return;
        }
        self.detach(src);
        let Some((c, r)) = self.find(dst) else { return };
        match zone {
            Zone::Left | Zone::Right => {
                let avg = self.cols.iter().map(|c| c.w).sum::<f32>() / self.cols.len() as f32;
                let at = if zone == Zone::Left { c } else { c + 1 };
                self.cols.insert(at, Col { w: avg, rows: vec![Cell { pane: src, h: 1.0 }] });
            }
            _ => {
                let rows = &mut self.cols[c].rows;
                let h = rows[r].h / 2.0;
                rows[r].h = h;
                let at = if zone == Zone::Above { r } else { r + 1 };
                rows.insert(at, Cell { pane: src, h });
            }
        }
    }

    /// Place a new pane: fill out the shortest column, or start a new one once the grid is square.
    pub fn add(&mut self, pane: usize) {
        let Some((shortest, rows)) = self.cols.iter().enumerate().map(|(i, c)| (i, c.rows.len())).min_by_key(|(_, n)| *n) else {
            self.cols.push(Col { w: 1.0, rows: vec![Cell { pane, h: 1.0 }] });
            return;
        };
        if rows >= self.cols.len() {
            let avg = self.cols.iter().map(|c| c.w).sum::<f32>() / self.cols.len() as f32;
            self.cols.push(Col { w: avg, rows: vec![Cell { pane, h: 1.0 }] });
        } else {
            let col = &mut self.cols[shortest];
            let avg = col.rows.iter().map(|r| r.h).sum::<f32>() / col.rows.len() as f32;
            col.rows.push(Cell { pane, h: avg });
        }
    }

    /// Remove a pane; higher pane numbers shift down by one.
    pub fn remove(&mut self, pane: usize) {
        self.detach(pane);
        for col in &mut self.cols {
            for cell in &mut col.rows {
                if cell.pane > pane {
                    cell.pane -= 1;
                }
            }
        }
    }
}

pub fn zone_at(rect: Rect, pos: Pos2) -> Zone {
    let x = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
    let y = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
    let edges = [(x, Zone::Left), (1.0 - x, Zone::Right), (y, Zone::Above), (1.0 - y, Zone::Below)];
    let (d, zone) = edges.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).expect("four edges");
    if d < 0.28 { zone } else { Zone::Swap }
}

pub fn zone_rect(rect: Rect, zone: Zone) -> Rect {
    let (w, h) = (rect.width() / 2.0, rect.height() / 2.0);
    match zone {
        Zone::Swap => rect,
        Zone::Left => Rect::from_min_size(rect.min, vec2(w, rect.height())),
        Zone::Right => Rect::from_min_size(pos2(rect.left() + w, rect.top()), vec2(w, rect.height())),
        Zone::Above => Rect::from_min_size(rect.min, vec2(rect.width(), h)),
        Zone::Below => Rect::from_min_size(pos2(rect.left(), rect.top() + h), vec2(rect.width(), h)),
    }
}

/// The pane you reach by moving from `from` in `dir`, judged by on-screen position.
pub fn neighbour(rects: &[(usize, Rect)], from: usize, dir: Dir) -> Option<usize> {
    let here = rects.iter().find(|(i, _)| *i == from)?.1;
    let c = here.center();
    rects
        .iter()
        .filter(|(i, _)| *i != from)
        .filter_map(|(i, r)| {
            let (along, across, overlap) = match dir {
                Dir::Left => (here.left() - r.right(), (r.center().y - c.y).abs(), r.y_range().intersects(here.y_range())),
                Dir::Right => (r.left() - here.right(), (r.center().y - c.y).abs(), r.y_range().intersects(here.y_range())),
                Dir::Up => (here.top() - r.bottom(), (r.center().x - c.x).abs(), r.x_range().intersects(here.x_range())),
                Dir::Down => (r.top() - here.bottom(), (r.center().x - c.x).abs(), r.x_range().intersects(here.x_range())),
            };
            (along > -1.0).then_some((*i, along.max(0.0) + across * if overlap { 0.25 } else { 2.0 }))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0))
    }

    #[test]
    fn classic_grid_matches_the_original_2x2() {
        let l = Layout::grid(4);
        let rects = l.rects(area(), 4.0);
        let at = |p: usize| rects.iter().find(|(i, _)| *i == p).unwrap().1;
        assert_eq!(at(0).min, pos2(0.0, 0.0));
        assert!(at(1).left() > at(0).right() && at(1).top() == 0.0);
        assert!(at(2).top() > at(0).bottom() && at(2).left() == 0.0);
        assert!(at(3).left() > 400.0 && at(3).top() > 300.0);
        assert!(l.valid(4));
    }

    #[test]
    fn presets_are_valid_and_numbered_reading_order() {
        for p in Preset::ALL {
            let l = p.build();
            assert!(l.valid(p.panes()), "{p:?}");
        }
        let l = Preset::Grid3x2.build();
        assert_eq!(l.cols[1].rows[0].pane, 1);
        assert_eq!(l.cols[0].rows[1].pane, 3);
    }

    #[test]
    fn add_remove_keep_layout_valid() {
        let mut l = Layout::grid(1);
        for n in 1..MAX_PANES {
            l.add(n);
            assert!(l.valid(n + 1), "after adding pane {n}");
        }
        for n in (1..MAX_PANES).rev() {
            l.remove(0);
            assert!(l.valid(n), "after removing down to {n}");
        }
    }

    #[test]
    fn moving_docks_beside_the_target() {
        let mut l = Layout::grid(4);
        l.move_to(3, 0, Zone::Left);
        assert!(l.valid(4));
        assert_eq!(l.cols[0].rows[0].pane, 3);
        assert_eq!(l.cols.len(), 3);
        l.move_to(3, 1, Zone::Below);
        assert!(l.valid(4));
        assert_eq!(l.cols.len(), 2);
        let (c, r) = l.find(3).unwrap();
        assert_eq!(l.cols[c].rows[r - 1].pane, 1);
        l.move_to(0, 2, Zone::Swap);
        assert!(l.valid(4));
    }

    #[test]
    fn dragging_a_splitter_respects_the_minimum() {
        let mut l = Layout::grid(4);
        l.drag_split(Split::Col(0), 5000.0, area(), 4.0);
        let rects = l.rects(area(), 4.0);
        assert!(rects.iter().all(|(_, r)| r.width() >= MIN_PANE - 1.0));
        l.drag_split(Split::Row(0, 0), -5000.0, area(), 4.0);
        assert!(l.rects(area(), 4.0).iter().all(|(_, r)| r.height() >= MIN_PANE - 1.0));
        l.equalize(Split::Col(0));
        assert_eq!(l.cols[0].w, l.cols[1].w);
    }

    #[test]
    fn neighbour_follows_geometry() {
        let l = Layout::grid(4);
        let rects = l.rects(area(), 4.0);
        assert_eq!(neighbour(&rects, 0, Dir::Right), Some(1));
        assert_eq!(neighbour(&rects, 0, Dir::Down), Some(2));
        assert_eq!(neighbour(&rects, 3, Dir::Left), Some(2));
        assert_eq!(neighbour(&rects, 0, Dir::Left), None);
    }
}
