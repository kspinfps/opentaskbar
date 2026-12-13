use std::f32::consts::{FRAC_PI_2, PI, TAU};

use opentaskbar_core::settings::AltTabStyle;
use windows_numerics::Matrix4x4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Move {
    Next,
    Previous,
    Up,
    Down,
    Home,
    End,
}

pub(super) fn select(count: usize, current: Option<usize>, step: Move) -> Option<usize> {
    select_for_style(AltTabStyle::CoverFlow, count, current, step, 1)
}

pub(super) fn select_for_style(
    style: AltTabStyle,
    count: usize,
    current: Option<usize>,
    step: Move,
    grid_cols: usize,
) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let cols = grid_cols.max(1);
    let is_grid = matches!(
        style.resolved(),
        AltTabStyle::OverviewGrid
            | AltTabStyle::CompactGrid
            | AltTabStyle::TitledGrid
            | AltTabStyle::IconGrid
    );
    Some(match step {
        Move::Next => current.map_or(0, |i| (i + 1) % count),
        Move::Previous => current.filter(|&i| i > 0).map_or(last, |i| i - 1),
        Move::Up => {
            if is_grid && cols > 1 {
                let i = current.unwrap_or(0).min(last);
                if i >= cols {
                    i - cols
                } else {
                    let col = i % cols;
                    let last_row = (last / cols) * cols;
                    if last_row + col <= last {
                        last_row + col
                    } else {
                        last_row.saturating_sub(cols) + col
                    }
                }
            } else {
                current.filter(|&i| i > 0).map_or(last, |i| i - 1)
            }
        }
        Move::Down => {
            if is_grid && cols > 1 {
                let i = current.unwrap_or(0).min(last);
                if i + cols <= last { i + cols } else { i % cols }
            } else {
                current.map_or(0, |i| (i + 1) % count)
            }
        }
        Move::Home => 0,
        Move::End => last,
    })
}

/// Distance remaining to the selected slot, in items. A change of selection
/// shifts the origin, so even wrap-around transitions travel smoothly.
#[derive(Default)]
pub(super) struct Spring {
    pub offset: f32,
    velocity: f32,
}

impl Spring {
    pub fn shift(&mut self, step: Move) {
        match step {
            Move::Next | Move::Down => self.offset += 1.0,
            Move::Previous | Move::Up => self.offset -= 1.0,
            Move::Home | Move::End => *self = Self::default(),
        }
    }

    pub fn shift_by(&mut self, delta: f32) {
        if delta.is_finite() {
            self.offset = (self.offset + delta).clamp(-6.0, 6.0);
        }
    }

    pub fn tick(&mut self, seconds: f32) {
        // Analytic solution for a critically damped spring, independent of timer jitter.
        const RATE: f32 = 24.0;
        let seconds = seconds.max(0.0);
        let decay = (-RATE * seconds).exp();
        let drift = (self.velocity + RATE * self.offset) * seconds;
        self.offset = (self.offset + drift) * decay;
        self.velocity = (self.velocity - RATE * drift) * decay;
        if self.offset.abs() < 0.001 && self.velocity.abs() < 0.025 {
            *self = Self::default();
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    pub style: AltTabStyle,
    pub screen_w: f32,
    pub screen_h: f32,
    pub width: f32,
    pub height: f32,
    pub center: (f32, f32),
    pub slot: f32,
    pub strip_left: f32,
    pub strip_y: f32,
    pub dpi: f32,
    pub grid_cols: usize,
    pub grid_rows: usize,
    pub grid_gap_x: f32,
    pub grid_gap_y: f32,
    pub card_title_h: f32,
}

impl Layout {
    pub fn new(style: AltTabStyle, w: f32, h: f32, dpi: f32, count: usize) -> Self {
        let style = style.resolved();
        let w = w.max(320.0);
        let h = h.max(240.0);
        let dpi = dpi.max(0.5).min(h / 360.0).min(w / 480.0).max(0.5);

        let (width, height, center, grid_cols, grid_rows, grid_gap_x, grid_gap_y, card_title_h) =
            match style {
                AltTabStyle::OverviewGrid => {
                    let visible = count.clamp(1, 16);
                    let cols = match visible {
                        1 => 1,
                        2 => 2,
                        3..=6 => 3,
                        _ => 4,
                    };
                    let rows = visible.div_ceil(cols);
                    let gap_x = (22.0 * dpi).round();
                    let gap_y = (22.0 * dpi).round();
                    let max_w = w * 0.84;
                    let max_h = h * 0.72;
                    let cell_w = ((max_w - gap_x * (cols.saturating_sub(1)) as f32) / cols as f32)
                        .clamp(120.0 * dpi, 420.0 * dpi);
                    let cell_h = ((max_h - gap_y * (rows.saturating_sub(1)) as f32) / rows as f32)
                        .clamp(78.0 * dpi, 270.0 * dpi);
                    let cw = cell_w.min(cell_h / 0.625).round().max(96.0);
                    let ch = (cw * 0.625).round().max(64.0);
                    (cw, ch, (w * 0.5, h * 0.46), cols, rows, gap_x, gap_y, 0.0)
                }
                AltTabStyle::CompactGrid => {
                    let visible = count.clamp(1, 20);
                    let cols = match visible {
                        1 => 1,
                        2 => 2,
                        3 => 3,
                        4 => 4,
                        5..=8 => 4,
                        _ => 5,
                    };
                    let rows = visible.div_ceil(cols);
                    let gap_x = (14.0 * dpi).round();
                    let gap_y = (14.0 * dpi).round();
                    let max_w = w * 0.80;
                    let max_h = h * 0.68;
                    let cell_w = ((max_w - gap_x * (cols.saturating_sub(1)) as f32) / cols as f32)
                        .clamp(104.0 * dpi, 280.0 * dpi);
                    let cell_h = ((max_h - gap_y * (rows.saturating_sub(1)) as f32) / rows as f32)
                        .clamp(68.0 * dpi, 180.0 * dpi);
                    let cw = cell_w.min(cell_h / 0.625).round().max(88.0);
                    let ch = (cw * 0.625).round().max(56.0);
                    (cw, ch, (w * 0.5, h * 0.46), cols, rows, gap_x, gap_y, 0.0)
                }
                AltTabStyle::TitledGrid => {
                    let visible = count.clamp(1, 20);
                    let cols = match visible {
                        1 => 1,
                        2 => 2,
                        3 => 3,
                        4..=8 => 4,
                        _ => 5,
                    };
                    let rows = visible.div_ceil(cols);
                    let title_h = (28.0 * dpi).round();
                    let gap_x = (16.0 * dpi).round();
                    let gap_y = (18.0 * dpi).round();
                    let max_w = w * 0.82;
                    let max_h = h * 0.72;
                    let cell_w = ((max_w - gap_x * (cols.saturating_sub(1)) as f32) / cols as f32)
                        .clamp(112.0 * dpi, 240.0 * dpi);
                    let cell_h = (((max_h - gap_y * (rows.saturating_sub(1)) as f32)
                        / rows as f32)
                        - title_h)
                        .clamp(76.0 * dpi, 185.0 * dpi);
                    // Squared thumbnail cards with clipped title bar directly underneath.
                    let cw = cell_w.min(cell_h / 0.78).round().max(92.0);
                    let ch = (cw * 0.78).round().max(72.0);
                    (
                        cw,
                        ch,
                        (w * 0.5, h * 0.48),
                        cols,
                        rows,
                        gap_x,
                        gap_y,
                        title_h,
                    )
                }
                AltTabStyle::IconGrid => {
                    let visible = count.clamp(1, 28);
                    let cols = visible.clamp(1, 7);
                    let rows = visible.div_ceil(cols);
                    let side = (72.0 * dpi).round();
                    (
                        side,
                        side,
                        (w * 0.5, h * 0.46),
                        cols,
                        rows,
                        (10.0 * dpi).round(),
                        (10.0 * dpi).round(),
                        0.0,
                    )
                }
                AltTabStyle::ReflectiveDeck => {
                    let cw = (w * 0.39).min(h * 0.74).round().max(160.0);
                    let ch = (cw * 0.625).round().max(100.0);
                    (cw, ch, (w * 0.5, h * 0.39), 1, 1, 0.0, 0.0, 0.0)
                }
                _ => {
                    let cw = (w * 0.42).min(h * 0.82).round().max(160.0);
                    let ch = (cw * 0.625).round().max(100.0);
                    (cw, ch, (w * 0.5, h * 0.44), 1, 1, 0.0, 0.0, 0.0)
                }
            };

        let slot = (48.0 * dpi).min(w * 0.9 / count.max(1) as f32);
        let strip_left = (w - slot * count as f32) * 0.5;
        let strip_y = (center.1 + height * 0.5 + 91.0 * dpi).min(h - slot * 0.75 - 12.0 * dpi);
        Self {
            style,
            screen_w: w,
            screen_h: h,
            width,
            height,
            center,
            slot,
            strip_left,
            strip_y,
            dpi,
            grid_cols,
            grid_rows,
            grid_gap_x,
            grid_gap_y,
            card_title_h,
        }
    }

    pub fn shows_bottom_strip(self) -> bool {
        self.style.uses_live_capture()
            && !matches!(
                self.style,
                AltTabStyle::ReflectiveDeck
                    | AltTabStyle::OverviewGrid
                    | AltTabStyle::CompactGrid
                    | AltTabStyle::TitledGrid
            )
    }

    pub fn icon_at(self, count: usize, x: f32, y: f32) -> Option<usize> {
        if count == 0 || !self.shows_bottom_strip() {
            return None;
        }
        let i = ((x - self.strip_left) / self.slot).floor();
        (i >= 0.0 && i < count as f32 && (y - self.strip_y).abs() <= self.slot * 0.5)
            .then_some(i as usize)
    }

    pub fn max_grid_visible(self) -> usize {
        match self.style {
            AltTabStyle::OverviewGrid => 16,
            AltTabStyle::CompactGrid | AltTabStyle::TitledGrid => 20,
            AltTabStyle::IconGrid => 28,
            _ => 1,
        }
    }

    pub fn grid_window(self, count: usize, selected: usize) -> (usize, usize) {
        if count == 0 {
            return (0, 0);
        }
        let cap = self.max_grid_visible();
        if count <= cap {
            return (0, count);
        }
        let cols = self.grid_cols.max(1);
        let sel = selected.min(count - 1);
        let page_rows = (cap / cols).max(1);
        let page_size = page_rows * cols;
        let page = sel / page_size;
        let start = (page * page_size).min(count.saturating_sub(1));
        let len = (count - start).min(page_size);
        (start, len)
    }

    pub fn grid_cell_center(self, local_idx: usize, visible_len: usize) -> (f32, f32) {
        let cols = self.grid_cols.max(1).min(visible_len.max(1));
        let rows = visible_len.max(1).div_ceil(cols);
        let row = local_idx / cols;
        let col = local_idx % cols;
        let row_items = if row + 1 == rows {
            let rem = visible_len % cols;
            if rem == 0 { cols } else { rem }
        } else {
            cols
        };
        let cell_h = self.height + self.card_title_h;
        let row_w =
            row_items as f32 * self.width + row_items.saturating_sub(1) as f32 * self.grid_gap_x;
        let total_h = rows as f32 * cell_h + rows.saturating_sub(1) as f32 * self.grid_gap_y;
        let left = self.center.0 - row_w * 0.5;
        let top = self.center.1 - total_h * 0.5;
        let cx = left + col as f32 * (self.width + self.grid_gap_x) + self.width * 0.5;
        let cy = top + row as f32 * (cell_h + self.grid_gap_y) + self.height * 0.5;
        (cx, cy)
    }

    pub fn grid_container_rect(self, visible_len: usize) -> (f32, f32, f32, f32) {
        let cols = self.grid_cols.max(1).min(visible_len.max(1));
        let rows = visible_len.max(1).div_ceil(cols);
        let cell_h = self.height + self.card_title_h;
        let total_w = cols as f32 * self.width + cols.saturating_sub(1) as f32 * self.grid_gap_x;
        let total_h = rows as f32 * cell_h + rows.saturating_sub(1) as f32 * self.grid_gap_y;
        let pad = (18.0 * self.dpi).round();
        (
            self.center.0 - total_w * 0.5 - pad,
            self.center.1 - total_h * 0.5 - pad,
            total_w + pad * 2.0,
            total_h + pad * 2.0,
        )
    }

    pub fn cards(self, count: usize, selected: usize, offset: f32) -> Vec<(usize, Pose)> {
        if count == 0 || !self.style.uses_live_capture() {
            return Vec::new();
        }
        let selected = selected.min(count - 1);
        match self.style {
            AltTabStyle::OverviewGrid | AltTabStyle::CompactGrid | AltTabStyle::TitledGrid => {
                let (start, len) = self.grid_window(count, selected);
                let mut cards = Vec::with_capacity(len);
                let focus_progress = (1.0 - offset.abs()).clamp(0.0, 1.0);
                for local in 0..len {
                    let index = start + local;
                    let (cx, cy) = self.grid_cell_center(local, len);
                    let active = index == selected;
                    let (scale, depth, lift, alpha) = match self.style {
                        AltTabStyle::OverviewGrid => {
                            if active {
                                (
                                    1.0 + 0.055 * focus_progress,
                                    -0.04 * focus_progress,
                                    -5.0 * self.dpi * focus_progress,
                                    1.0,
                                )
                            } else {
                                (0.96, 0.03, 0.0, 0.92)
                            }
                        }
                        AltTabStyle::CompactGrid => {
                            if active {
                                (
                                    1.0 + 0.03 * focus_progress,
                                    -0.02 * focus_progress,
                                    0.0,
                                    1.0,
                                )
                            } else {
                                (0.97, 0.02, 0.0, 0.90)
                            }
                        }
                        AltTabStyle::TitledGrid => {
                            if active {
                                (
                                    1.0 + 0.035 * focus_progress,
                                    -0.02 * focus_progress,
                                    -2.0 * self.dpi * focus_progress,
                                    1.0,
                                )
                            } else {
                                (0.97, 0.02, 0.0, 0.92)
                            }
                        }
                        _ => (1.0, 0.0, 0.0, 1.0),
                    };
                    cards.push((
                        index,
                        Pose {
                            x: cx,
                            y: cy + lift,
                            depth,
                            pitch: 0.0,
                            yaw: 0.0,
                            roll: 0.0,
                            scale,
                            pivot_x: self.width * 0.5,
                            pivot_y: self.height * 0.5,
                            alpha,
                            reflection_alpha: 0.0,
                        },
                    ));
                }
                cards.sort_by(|a, b| b.1.depth.total_cmp(&a.1.depth));
                cards
            }
            _ => self.cards_3d(count, selected, offset),
        }
    }

    fn cards_3d(self, count: usize, selected: usize, offset: f32) -> Vec<(usize, Pose)> {
        let base = -offset.round() as isize;
        let (min_slot, max_slot, max_cards) = match self.style {
            AltTabStyle::CoverFlow | AltTabStyle::Panorama | AltTabStyle::Rolodex => {
                let half = (count / 2).min(3) as isize;
                (-half, half, 7usize)
            }
            AltTabStyle::ReflectiveDeck
            | AltTabStyle::Carousel
            | AltTabStyle::Helix
            | AltTabStyle::Fan => {
                let half = (count / 2).min(4) as isize;
                (-half, half, 9usize)
            }
            AltTabStyle::Sphere => {
                let half = (count / 2).min(5) as isize;
                (-half, half, 11usize)
            }
            AltTabStyle::Cube => {
                let back = if count > 1 { -1 } else { 0 };
                let front = (count as isize - 1).min(2);
                (back, front, 4usize)
            }
            AltTabStyle::FlipStack
            | AltTabStyle::Cascade
            | AltTabStyle::Tunnel
            | AltTabStyle::Shuffle
            | AltTabStyle::Domino => {
                let back = if offset.abs() > 0.001 && count > 1 {
                    -1
                } else {
                    0
                };
                let front = (count as isize - 1).min(6);
                (back, front, 7usize)
            }
            _ => (0, 0, 1usize),
        };

        let mut cards = Vec::with_capacity(count.min(max_cards));
        for slot in (base + min_slot)..=(base + max_slot) {
            let index = (selected as isize + slot).rem_euclid(count as isize) as usize;
            let distance = slot as f32 + offset;
            if cards.len() >= max_cards || cards.iter().any(|&(i, _)| i == index) {
                continue;
            }
            let symmetric_style = matches!(
                self.style,
                AltTabStyle::CoverFlow
                    | AltTabStyle::ReflectiveDeck
                    | AltTabStyle::Carousel
                    | AltTabStyle::Helix
                    | AltTabStyle::Fan
                    | AltTabStyle::Panorama
                    | AltTabStyle::Rolodex
                    | AltTabStyle::Sphere
            );
            if symmetric_style && count > 1 && distance.abs() > count as f32 * 0.5 + 0.01 {
                continue;
            }
            let pose = Pose::for_style(self, count, distance);
            if pose.alpha <= 0.01 {
                continue;
            }
            cards.push((index, pose));
        }
        // Guarantee the selected card is always present even for small counts.
        if !cards.iter().any(|&(i, _)| i == selected) {
            cards.push((selected, Pose::for_style(self, count, offset)));
        }
        cards.sort_by(|a, b| b.1.depth.total_cmp(&a.1.depth));
        cards
    }

    // ---- 2D & Radial styles (zero-WGC) ----

    pub fn icon_strip_metrics(self, count: usize) -> (f32, f32, f32, f32, f32, f32, f32) {
        let n = count.max(1);
        let pad = (14.0 * self.dpi).round();
        let slot = (68.0 * self.dpi).min((self.screen_w * 0.86 - pad * 2.0) / n as f32);
        let slot = slot.max(28.0);
        let pill_w = slot * n as f32 + pad * 2.0;
        let pill_h = slot + pad * 2.0;
        let pill_x = (self.screen_w - pill_w) * 0.5;
        let pill_y = self.screen_h * 0.46 - pill_h * 0.5;
        let start_x = pill_x + pad;
        let center_y = pill_y + pill_h * 0.5;
        (pill_x, pill_y, pill_w, pill_h, slot, start_x, center_y)
    }

    pub fn icon_strip_at(self, count: usize, x: f32, y: f32) -> Option<usize> {
        if count == 0 {
            return None;
        }
        let (_, pill_y, _, pill_h, slot, start_x, _) = self.icon_strip_metrics(count);
        if y < pill_y || y > pill_y + pill_h {
            return None;
        }
        let idx = ((x - start_x) / slot).floor();
        (idx >= 0.0 && idx < count as f32).then_some(idx as usize)
    }

    pub fn vertical_list_metrics(self, count: usize) -> (f32, f32, f32, f32, f32, usize) {
        let row_h = (46.0 * self.dpi).round();
        let pad = (12.0 * self.dpi).round();
        let max_rows = (((self.screen_h * 0.72) - pad * 2.0) / row_h)
            .floor()
            .clamp(3.0, 10.0) as usize;
        let visible_rows = count.clamp(1, max_rows);
        let panel_w = (self.screen_w * 0.36).clamp(320.0 * self.dpi, 560.0 * self.dpi);
        let panel_h = visible_rows as f32 * row_h + pad * 2.0;
        let panel_x = (self.screen_w - panel_w) * 0.5;
        let panel_y = (self.screen_h - panel_h) * 0.5;
        (panel_x, panel_y, panel_w, panel_h, row_h, visible_rows)
    }

    pub fn vertical_list_scroll(self, count: usize, selected: usize) -> usize {
        if count == 0 {
            return 0;
        }
        let (_, _, _, _, _, visible_rows) = self.vertical_list_metrics(count);
        if count <= visible_rows {
            return 0;
        }
        let sel = selected.min(count - 1);
        let half = visible_rows / 2;
        sel.saturating_sub(half).min(count - visible_rows)
    }

    pub fn vertical_list_at(self, count: usize, selected: usize, x: f32, y: f32) -> Option<usize> {
        if count == 0 {
            return None;
        }
        let (panel_x, panel_y, panel_w, _, row_h, visible_rows) = self.vertical_list_metrics(count);
        let pad = (12.0 * self.dpi).round();
        if x < panel_x || x > panel_x + panel_w {
            return None;
        }
        let local_y = y - (panel_y + pad);
        if local_y < 0.0 {
            return None;
        }
        let row = (local_y / row_h).floor() as usize;
        let start = self.vertical_list_scroll(count, selected);
        (row < visible_rows && start + row < count).then_some(start + row)
    }

    pub fn icon_grid_metrics(self, visible_len: usize) -> (f32, f32, f32, f32, f32, f32) {
        let cols = self.grid_cols.max(1).min(visible_len.max(1));
        let rows = visible_len.max(1).div_ceil(cols);
        let cell = self.width;
        let gap = self.grid_gap_x;
        let pad = (16.0 * self.dpi).round();
        let grid_w = cols as f32 * cell + cols.saturating_sub(1) as f32 * gap;
        let grid_h = rows as f32 * cell + rows.saturating_sub(1) as f32 * gap;
        let panel_w = grid_w + pad * 2.0;
        let panel_h = grid_h + pad * 2.0;
        let panel_x = (self.screen_w - panel_w) * 0.5;
        let panel_y = self.screen_h * 0.45 - panel_h * 0.5;
        (panel_x, panel_y, panel_w, panel_h, cell, pad)
    }

    pub fn icon_grid_cell_center(self, local_idx: usize, visible_len: usize) -> (f32, f32) {
        let cols = self.grid_cols.max(1).min(visible_len.max(1));
        let row = local_idx / cols;
        let col = local_idx % cols;
        let (panel_x, panel_y, _, _, cell, pad) = self.icon_grid_metrics(visible_len);
        let gap = self.grid_gap_x;
        let cx = panel_x + pad + col as f32 * (cell + gap) + cell * 0.5;
        let cy = panel_y + pad + row as f32 * (cell + gap) + cell * 0.5;
        (cx, cy)
    }

    pub fn icon_grid_at(self, count: usize, selected: usize, x: f32, y: f32) -> Option<usize> {
        let (start, len) = self.grid_window(count, selected);
        if len == 0 {
            return None;
        }
        let half = self.width * 0.5;
        for local in 0..len {
            let (cx, cy) = self.icon_grid_cell_center(local, len);
            if (x - cx).abs() <= half && (y - cy).abs() <= half {
                return Some(start + local);
            }
        }
        None
    }

    pub fn radial_window(self, count: usize, selected: usize) -> (usize, usize) {
        const MAX_SLICES: usize = 16;
        if count == 0 {
            return (0, 0);
        }
        if count <= MAX_SLICES {
            return (0, count);
        }
        let sel = selected.min(count - 1);
        let page = sel / MAX_SLICES;
        let start = page * MAX_SLICES;
        let len = (count - start).min(MAX_SLICES);
        (start, len)
    }

    pub fn radial_metrics(self, count: usize, selected: usize) -> (f32, f32, f32, f32, usize) {
        let (_, slices) = self.radial_window(count, selected);
        let r_outer = (self.screen_w.min(self.screen_h) * 0.31)
            .clamp(160.0 * self.dpi, 320.0 * self.dpi)
            .round();
        let r_inner = (r_outer * 0.42).round();
        (
            self.screen_w * 0.5,
            self.screen_h * 0.5,
            r_inner,
            r_outer,
            slices.max(1),
        )
    }

    pub fn radial_slice_center(
        self,
        count: usize,
        selected: usize,
        local_idx: usize,
    ) -> (f32, f32) {
        let (cx, cy, r_inner, r_outer, slices) = self.radial_metrics(count, selected);
        let step = TAU / slices as f32;
        let angle = -FRAC_PI_2 + local_idx as f32 * step;
        let r_mid = (r_inner + r_outer) * 0.5;
        (cx + r_mid * angle.cos(), cy + r_mid * angle.sin())
    }

    pub fn radial_slice_at(self, count: usize, selected: usize, x: f32, y: f32) -> Option<usize> {
        let (start, len) = self.radial_window(count, selected);
        if len == 0 {
            return None;
        }
        let (cx, cy, r_inner, r_outer, slices) = self.radial_metrics(count, selected);
        let dx = x - cx;
        let dy = y - cy;
        let radius = dx.hypot(dy);
        if radius < r_inner * 0.85 || radius > r_outer * 1.08 {
            return None;
        }
        if slices == 1 {
            return Some(start);
        }
        let step = TAU / slices as f32;
        let angle = dy.atan2(dx);
        let rel = (angle + FRAC_PI_2 + step * 0.5).rem_euclid(TAU);
        let local = ((rel / step).floor() as usize).min(len - 1);
        Some(start + local)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Pose {
    pub x: f32,
    pub y: f32,
    pub depth: f32,
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
    pub scale: f32,
    pub pivot_x: f32,
    pub pivot_y: f32,
    pub alpha: f32,
    pub reflection_alpha: f32,
}

impl Pose {
    fn base(layout: Layout) -> Self {
        Self {
            x: layout.center.0,
            y: layout.center.1,
            depth: 0.0,
            pitch: 0.0,
            yaw: 0.0,
            roll: 0.0,
            scale: 1.0,
            pivot_x: layout.width * 0.5,
            pivot_y: layout.height * 0.5,
            alpha: 1.0,
            reflection_alpha: 0.0,
        }
    }

    pub fn for_style(layout: Layout, count: usize, distance: f32) -> Self {
        let mut p = Self::base(layout);
        let d = distance.abs();
        let w = layout.width;
        let h = layout.height;
        let (cx, cy) = layout.center;

        match layout.style.resolved() {
            AltTabStyle::CoverFlow | AltTabStyle::Unknown => {
                let side = d.min(1.0);
                let spread = side * 0.67 + (d - 1.0).max(0.0) * 0.18;
                p.yaw = distance.clamp(-1.0, 1.0) * 46_f32.to_radians();
                p.depth = 0.14 * d;
                p.scale = 1.0 - 0.13 * side;
                p.x = cx + w * spread * distance.signum();
                p.alpha = 1.0 / (1.0 + d * 0.48);
            }
            AltTabStyle::FlipStack => {
                if distance >= 0.0 {
                    p.x = cx - w * 0.16 * distance;
                    p.y = cy - h * 0.10 * distance;
                    p.yaw = -24_f32.to_radians() * (0.45 + 0.55 * distance.min(1.0));
                    p.pitch = 4_f32.to_radians() * distance.min(2.0);
                    p.depth = 0.18 * distance;
                    p.scale = (1.0 - 0.08 * distance).max(0.45);
                    p.alpha = (1.0 - 0.13 * distance).clamp(0.0, 1.0);
                } else {
                    let t = (-distance).clamp(0.0, 1.0);
                    p.x = cx + w * 0.55 * t;
                    p.y = cy + h * 0.22 * t;
                    p.yaw = (-10.8 + 28.8 * t).to_radians();
                    p.depth = -0.06 * t;
                    p.scale = 1.0 + 0.08 * t;
                    p.alpha = (1.0 - t).clamp(0.0, 1.0);
                }
            }
            AltTabStyle::Cascade => {
                if distance >= 0.0 {
                    p.x = cx;
                    p.y = cy + h * 0.08 - h * 0.17 * distance;
                    p.pitch = (14.0 + 14.0 * distance.min(1.5)).to_radians();
                    p.depth = 0.16 * distance;
                    p.scale = (0.98 - 0.075 * distance).max(0.45);
                    p.alpha = (1.0 - 0.13 * distance).clamp(0.0, 1.0);
                } else {
                    let t = (-distance).clamp(0.0, 1.0);
                    p.x = cx;
                    p.y = cy + h * (0.08 + 0.42 * t);
                    p.pitch = 14_f32.to_radians() * (1.0 - t);
                    p.depth = -0.05 * t;
                    p.scale = 0.98 + 0.06 * t;
                    p.alpha = (1.0 - t).clamp(0.0, 1.0);
                }
            }
            AltTabStyle::ReflectiveDeck => {
                let side = d.min(1.0);
                let spread = side * 0.58 + (d - 1.0).max(0.0) * 0.13;
                p.yaw = distance.clamp(-1.0, 1.0) * 62_f32.to_radians();
                p.depth = 0.16 * d;
                p.scale = (0.96 - 0.14 * side - 0.03 * (d - 1.0).max(0.0)).max(0.55);
                p.x = cx + w * spread * distance.signum();
                p.alpha = (1.0 / (1.0 + d * 0.36)).clamp(0.15, 1.0);
                p.reflection_alpha = (0.36 / (1.0 + d * 0.55)).clamp(0.05, 0.36);
            }
            AltTabStyle::Carousel => {
                let ring_n = count.clamp(4, 9) as f32;
                let theta = distance * (TAU / ring_n);
                let z_norm = (1.0 - theta.cos()).max(0.0);
                p.x = cx + w * 0.88 * theta.sin();
                p.y = cy - h * 0.06 * z_norm;
                p.yaw = (theta * 0.72).clamp(-72_f32.to_radians(), 72_f32.to_radians());
                p.depth = 0.52 * z_norm;
                p.scale = (0.92 - 0.16 * z_norm).max(0.45);
                p.alpha = (1.0 - 0.32 * z_norm).clamp(0.22, 1.0);
            }
            AltTabStyle::Helix => {
                let theta = distance * 38_f32.to_radians();
                let z_norm = (1.0 - theta.cos()).max(0.0);
                p.x = cx + w * 0.78 * theta.sin();
                p.y = cy + h * 0.24 * distance;
                p.yaw = (theta * 0.65).clamp(-65_f32.to_radians(), 65_f32.to_radians());
                p.roll = (distance * 6.0).clamp(-22.0, 22.0).to_radians();
                p.depth = 0.24 * d + 0.28 * z_norm;
                p.scale = (0.86 - 0.08 * d).max(0.42);
                p.alpha = (1.0 / (1.0 + d * 0.34)).clamp(0.18, 1.0);
            }
            AltTabStyle::Fan => {
                let angle = distance * 13_f32.to_radians();
                let focus = (1.0 - d).clamp(0.0, 1.0);
                let arc_r = h * 1.65;
                p.pivot_x = w * 0.5;
                p.pivot_y = h * 0.92;
                p.x = cx + arc_r * angle.sin();
                p.y = cy + h * 0.44 + arc_r * (1.0 - angle.cos()) - h * 0.18 * focus;
                p.roll = angle;
                p.yaw = distance.clamp(-1.0, 1.0) * 8_f32.to_radians();
                p.depth = 0.08 * d;
                p.scale = (0.78 + 0.16 * focus - 0.03 * d).max(0.50);
                p.alpha = (1.0 / (1.0 + d * 0.26)).clamp(0.25, 1.0);
            }
            AltTabStyle::Panorama => {
                let angle = distance * 24_f32.to_radians();
                p.x = cx + w * 0.88 * distance;
                p.y = cy;
                // Concave curved gallery wall wrapping inward around the viewer.
                p.yaw = -angle.clamp(-52_f32.to_radians(), 52_f32.to_radians());
                p.depth = 0.06 * d;
                p.scale = (0.86 - 0.04 * d).max(0.62);
                p.alpha = (1.0 / (1.0 + d * 0.25)).clamp(0.35, 1.0);
            }
            AltTabStyle::Tunnel => {
                if distance >= 0.0 {
                    let swirl = distance * 22_f32.to_radians();
                    let radius = w * 0.09 * distance;
                    p.x = cx + radius * swirl.cos();
                    p.y = cy + radius * swirl.sin() * 0.72;
                    p.roll = distance * 14_f32.to_radians();
                    p.pitch = 6_f32.to_radians() * distance.min(2.0);
                    p.depth = 0.34 * distance;
                    p.scale = (0.96 / (1.0 + 0.28 * distance)).max(0.28);
                    p.alpha = (1.0 - 0.14 * distance).clamp(0.12, 1.0);
                } else {
                    let t = (-distance).clamp(0.0, 1.0);
                    p.roll = -14_f32.to_radians() * t;
                    p.depth = -0.10 * t;
                    p.scale = 0.96 + 0.32 * t;
                    p.alpha = (1.0 - t).clamp(0.0, 1.0);
                }
            }
            AltTabStyle::Rolodex => {
                let theta = distance * 36_f32.to_radians();
                let z_norm = (1.0 - theta.cos()).max(0.0);
                p.x = cx;
                p.y = cy + h * 0.78 * theta.sin();
                p.pitch = (-theta * 0.85).clamp(-68_f32.to_radians(), 68_f32.to_radians());
                p.depth = 0.36 * z_norm + 0.08 * d;
                p.scale = (0.94 - 0.14 * z_norm).max(0.45);
                p.alpha = (1.0 - 0.28 * z_norm - 0.10 * d).clamp(0.15, 1.0);
            }
            AltTabStyle::Cube => {
                let theta = distance * FRAC_PI_2;
                let z_norm = (1.0 - theta.cos()).max(0.0);
                p.x = cx + w * 0.48 * theta.sin();
                p.y = cy;
                p.yaw = theta.clamp(-84_f32.to_radians(), 84_f32.to_radians());
                p.depth = 0.45 * z_norm;
                p.scale = (0.96 - 0.08 * z_norm).max(0.60);
                p.alpha = if theta.abs() > 86_f32.to_radians() {
                    0.0
                } else {
                    (1.0 - 0.35 * z_norm).clamp(0.20, 1.0)
                };
            }
            AltTabStyle::Sphere => {
                let lon = distance * 32_f32.to_radians();
                let lat = ((distance * 1.15).sin() * 24.0).to_radians() * d.min(1.0);
                let front_z = lon.cos() * lat.cos();
                let z_norm = (1.0 - front_z).max(0.0);
                p.x = cx + w * 0.92 * lon.sin() * lat.cos();
                p.y = cy + h * 0.88 * lat.sin();
                p.yaw = (lon * 0.72).clamp(-64_f32.to_radians(), 64_f32.to_radians());
                p.pitch = (-lat * 0.75).clamp(-48_f32.to_radians(), 48_f32.to_radians());
                p.depth = 0.48 * z_norm + 0.05 * d;
                p.scale = (0.86 - 0.20 * z_norm).max(0.38);
                p.alpha = (1.0 - 0.42 * z_norm).clamp(0.18, 1.0);
            }
            AltTabStyle::Shuffle => {
                if distance >= 0.0 {
                    p.x = cx + w * 0.05 * distance;
                    p.y = cy - h * 0.03 * distance;
                    p.yaw = 5_f32.to_radians() * distance.min(2.0);
                    p.roll = 2_f32.to_radians() * distance.min(3.0);
                    p.depth = 0.14 * distance;
                    p.scale = (0.96 - 0.05 * distance).max(0.55);
                    p.alpha = (1.0 - 0.11 * distance).clamp(0.20, 1.0);
                } else {
                    let t = (-distance).clamp(0.0, 1.0);
                    let arc = (t * PI).sin();
                    p.x = cx - w * 0.34 * arc + w * 0.25 * t;
                    p.y = cy - h * 0.48 * arc - h * 0.14 * t;
                    p.pitch = -18_f32.to_radians() * arc;
                    p.roll = -14_f32.to_radians() * arc;
                    p.yaw = -20_f32.to_radians() * arc;
                    p.depth = -0.08 * (1.0 - t) + 0.78 * t;
                    p.scale = (0.96 - 0.22 * t + 0.06 * arc).max(0.45);
                    p.alpha = (1.0 - 0.85 * t * t).clamp(0.10, 1.0);
                }
            }
            AltTabStyle::Domino => {
                p.pivot_x = w * 0.5;
                p.pivot_y = h;
                if distance >= 0.0 {
                    let focus = (1.0 - distance).clamp(0.0, 1.0);
                    p.x = cx + w * 0.09 * distance;
                    p.y = cy + h * 0.46 - h * 0.08 * distance;
                    p.pitch = (-20.0 * focus + 6.0 * (1.0 - focus)).to_radians();
                    p.yaw = 10_f32.to_radians() * distance.min(2.0);
                    p.depth = 0.18 * distance;
                    p.scale = (0.94 - 0.06 * distance).max(0.48);
                    p.alpha = (1.0 - 0.11 * distance).clamp(0.18, 1.0);
                } else {
                    let t = (-distance).clamp(0.0, 1.0);
                    p.x = cx - w * 0.06 * t;
                    p.y = cy + h * 0.46 + h * 0.10 * t;
                    p.pitch = (-20.0 - 52.0 * t).to_radians();
                    p.depth = -0.04 * t;
                    p.scale = 0.94;
                    p.alpha = (1.0 - t).clamp(0.0, 1.0);
                }
            }
            _ => {}
        }
        p
    }

    /// DirectComposition row-vector 4x4 projection:
    /// `M = Translate(-pivot) * Scale * Rx(pitch) * Ry(yaw) * Rz(roll) * Perspective(focal) * Translate(x, y)`.
    pub fn matrix(self, layout: Layout) -> Matrix4x4 {
        let s = self.scale.max(0.01);
        let focal = (layout.width * 1.6).max(320.0);
        let inv_f = 1.0 / focal;

        let t_neg = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [-self.pivot_x, -self.pivot_y, 0.0, 1.0],
        ];
        let scale = [
            [s, 0.0, 0.0, 0.0],
            [0.0, s, 0.0, 0.0],
            [0.0, 0.0, s, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let (sp, cp) = self.pitch.sin_cos();
        let rx = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, cp, -sp, 0.0],
            [0.0, sp, cp, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let (sy, cy) = self.yaw.sin_cos();
        let ry = [
            [cy, 0.0, sy, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [-sy, 0.0, cy, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let (sr, cr) = self.roll.sin_cos();
        let rz = [
            [cr, sr, 0.0, 0.0],
            [-sr, cr, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let persp = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, inv_f],
            [0.0, 0.0, 0.0, (1.0 + self.depth).max(0.25)],
        ];
        let t_xy = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [self.x, self.y, 0.0, 1.0],
        ];

        let m = mat_mul(
            mat_mul(
                mat_mul(mat_mul(mat_mul(mat_mul(t_neg, scale), rx), ry), rz),
                persp,
            ),
            t_xy,
        );

        Matrix4x4 {
            M11: m[0][0],
            M12: m[0][1],
            M13: m[0][2],
            M14: m[0][3],
            M21: m[1][0],
            M22: m[1][1],
            M23: m[1][2],
            M24: m[1][3],
            M31: m[2][0],
            M32: m[2][1],
            M33: m[2][2],
            M34: m[2][3],
            M41: m[3][0],
            M42: m[3][1],
            M43: m[3][2],
            M44: m[3][3],
        }
    }

    pub fn project_point(self, layout: Layout, u: f32, v: f32) -> Option<(f32, f32)> {
        let m = self.matrix(layout);
        project_with_matrix(m, u, v)
    }

    pub fn projected_center(self, layout: Layout) -> Option<(f32, f32)> {
        self.project_point(layout, layout.width * 0.5, layout.height * 0.5)
    }

    /// Exact 2D projected-quad point-in-polygon hit-testing.
    pub fn contains(self, layout: Layout, x: f32, y: f32) -> bool {
        let m = self.matrix(layout);
        let (w, h) = (layout.width, layout.height);
        let (Some(p0), Some(p1), Some(p2), Some(p3)) = (
            project_with_matrix(m, 0.0, 0.0),
            project_with_matrix(m, w, 0.0),
            project_with_matrix(m, w, h),
            project_with_matrix(m, 0.0, h),
        ) else {
            return false;
        };
        let quad = [p0, p1, p2, p3];
        let mut has_pos = false;
        let mut has_neg = false;
        let mut area2 = 0.0f32;
        for i in 0..4 {
            let a = quad[i];
            let b = quad[(i + 1) % 4];
            area2 += a.0 * b.1 - b.0 * a.1;
            let cross = (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
            if cross > 1e-4 {
                has_pos = true;
            } else if cross < -1e-4 {
                has_neg = true;
            }
        }
        area2.abs() > 1.0 && !(has_pos && has_neg)
    }
}

fn mat_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] =
                a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c] + a[r][3] * b[3][c];
        }
    }
    out
}

fn project_with_matrix(m: Matrix4x4, u: f32, v: f32) -> Option<(f32, f32)> {
    let w = u * m.M14 + v * m.M24 + m.M44;
    if !w.is_finite() || w <= 0.05 {
        return None;
    }
    let px = (u * m.M11 + v * m.M21 + m.M41) / w;
    let py = (u * m.M12 + v * m.M22 + m.M42) / w;
    (px.is_finite() && py.is_finite()).then_some((px, py))
}

#[cfg(test)]
fn matrix_is_finite(m: Matrix4x4) -> bool {
    [
        m.M11, m.M12, m.M13, m.M14, m.M21, m.M22, m.M23, m.M24, m.M31, m.M32, m.M33, m.M34, m.M41,
        m.M42, m.M43, m.M44,
    ]
    .iter()
    .all(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_and_empty_or_single_windows() {
        for step in [
            Move::Next,
            Move::Previous,
            Move::Up,
            Move::Down,
            Move::Home,
            Move::End,
        ] {
            assert_eq!(select(0, None, step), None);
            assert_eq!(select(1, Some(0), step), Some(0));
        }
        assert_eq!(select(4, Some(3), Move::Next), Some(0));
        assert_eq!(select(4, Some(0), Move::Previous), Some(3));
        assert_eq!(select(4, None, Move::Next), Some(0));
        assert_eq!(select(4, None, Move::Previous), Some(3));
    }

    #[test]
    fn grid_up_down_stepping_wraps_by_column() {
        for style in [
            AltTabStyle::OverviewGrid,
            AltTabStyle::CompactGrid,
            AltTabStyle::TitledGrid,
            AltTabStyle::IconGrid,
        ] {
            // 10 items in 4 columns:
            // row 0: 0 1 2 3
            // row 1: 4 5 6 7
            // row 2: 8 9
            assert_eq!(select_for_style(style, 10, Some(0), Move::Down, 4), Some(4));
            assert_eq!(select_for_style(style, 10, Some(4), Move::Down, 4), Some(8));
            assert_eq!(select_for_style(style, 10, Some(8), Move::Down, 4), Some(0));
            assert_eq!(select_for_style(style, 10, Some(6), Move::Down, 4), Some(2));
            assert_eq!(select_for_style(style, 10, Some(2), Move::Up, 4), Some(6));
            assert_eq!(select_for_style(style, 10, Some(0), Move::Up, 4), Some(8));
            assert_eq!(select_for_style(style, 10, Some(5), Move::Up, 4), Some(1));
        }
    }

    #[test]
    fn perspective_is_symmetric_and_hit_testing_uses_the_projection() {
        let l = Layout::new(AltTabStyle::CoverFlow, 1920.0, 1080.0, 1.0, 7);
        let mut previous = Pose::for_style(l, 7, 0.0);
        assert_eq!(previous.yaw, 0.0);
        assert!((previous.matrix(l).M44 - 1.0).abs() < 1e-5);
        for d in [1.0, 2.0, 3.0] {
            let left = Pose::for_style(l, 7, -d);
            let right = Pose::for_style(l, 7, d);
            assert_eq!(left.yaw, -right.yaw);
            assert!((38.0..=52.0).contains(&right.yaw.to_degrees()));
            assert!(right.depth > previous.depth && right.alpha < previous.alpha);
            assert!(right.contains(l, right.x, l.center.1));
            assert!(!right.contains(l, l.center.0, l.center.1));
            assert!((right.matrix(l).M14 + left.matrix(l).M14).abs() < 1e-6);
            previous = right;
        }
    }

    #[test]
    fn strip_and_visible_stack_are_bounded() {
        for count in [0, 1, 2, 6, 7, 200] {
            let l = Layout::new(AltTabStyle::CoverFlow, 1280.0, 720.0, 1.5, count);
            let cards = l.cards(count, 0, 0.0);
            assert_eq!(cards.len(), count.min(7));
            for i in 0..count {
                let x = l.strip_left + (i as f32 + 0.5) * l.slot;
                assert_eq!(l.icon_at(count, x, l.strip_y), Some(i));
            }
            assert_eq!(l.icon_at(count, 0.0, l.strip_y), None);
        }
    }

    #[test]
    fn all_21_styles_have_finite_matrices_bounded_counts_and_center_hit_tests() {
        for style in AltTabStyle::ALL {
            for count in [0usize, 1, 2, 7, 30] {
                let layout = Layout::new(style, 1920.0, 1080.0, 1.25, count);
                let selected = if count == 0 { 0 } else { count / 2 };
                if style.uses_live_capture() {
                    for offset in [0.0f32, 0.45, -0.45] {
                        let cards = layout.cards(count, selected, offset);
                        if count == 0 {
                            assert!(
                                cards.is_empty(),
                                "{style:?} should yield 0 cards for count=0"
                            );
                            continue;
                        }
                        assert!(
                            !cards.is_empty() && cards.len() <= 20,
                            "{style:?} count={count} yielded unbounded cards={}",
                            cards.len()
                        );
                        for &(_, pose) in &cards {
                            let m = pose.matrix(layout);
                            assert!(
                                matrix_is_finite(m),
                                "{style:?} produced non-finite matrix for count={count} offset={offset}"
                            );
                        }
                        if offset == 0.0 {
                            let (_, active_pose) = cards
                                .iter()
                                .copied()
                                .find(|&(idx, _)| idx == selected)
                                .unwrap_or_else(|| {
                                    panic!(
                                        "{style:?} missing selected={selected} for count={count}"
                                    )
                                });
                            let (px, py) =
                                active_pose.projected_center(layout).unwrap_or_else(|| {
                                    panic!("{style:?} active card failed projection")
                                });
                            assert!(
                                active_pose.contains(layout, px, py),
                                "{style:?} active card center ({px}, {py}) failed hit-test"
                            );
                            if style == AltTabStyle::ReflectiveDeck {
                                assert!(active_pose.reflection_alpha > 0.1);
                            } else {
                                assert_eq!(active_pose.reflection_alpha, 0.0);
                            }
                        }
                    }
                } else {
                    assert!(
                        layout.cards(count, selected, 0.0).is_empty(),
                        "non-capture style {style:?} must not emit live-capture cards"
                    );
                    if count > 0 {
                        match style {
                            AltTabStyle::IconStrip => {
                                let (_, _, _, _, slot, start_x, cy) =
                                    layout.icon_strip_metrics(count);
                                let hit = layout.icon_strip_at(
                                    count,
                                    start_x + (selected as f32 + 0.5) * slot,
                                    cy,
                                );
                                assert_eq!(hit, Some(selected));
                            }
                            AltTabStyle::VerticalList => {
                                let (px, py, pw, _, row_h, vis) =
                                    layout.vertical_list_metrics(count);
                                assert!(vis <= 10);
                                let scroll = layout.vertical_list_scroll(count, selected);
                                let local = selected - scroll;
                                let pad = (12.0 * layout.dpi).round();
                                let hit = layout.vertical_list_at(
                                    count,
                                    selected,
                                    px + pw * 0.5,
                                    py + pad + (local as f32 + 0.5) * row_h,
                                );
                                assert_eq!(hit, Some(selected));
                            }
                            AltTabStyle::IconGrid => {
                                let (start, len) = layout.grid_window(count, selected);
                                assert!(len <= 28);
                                let (cx, cy) = layout.icon_grid_cell_center(selected - start, len);
                                assert_eq!(
                                    layout.icon_grid_at(count, selected, cx, cy),
                                    Some(selected)
                                );
                            }
                            AltTabStyle::RadialWheel => {
                                let (start, len) = layout.radial_window(count, selected);
                                assert!(len <= 16);
                                let (cx, cy, _, _, _) = layout.radial_metrics(count, selected);
                                // Center hub must not report a slice.
                                assert_eq!(layout.radial_slice_at(count, selected, cx, cy), None);
                                for local in 0..len {
                                    let (sx, sy) =
                                        layout.radial_slice_center(count, selected, local);
                                    assert_eq!(
                                        layout.radial_slice_at(count, selected, sx, sy),
                                        Some(start + local)
                                    );
                                }
                            }
                            _ => unreachable!(),
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn spring_converges_independently_of_frame_rate() {
        let mut a = Spring::default();
        let mut b = Spring::default();
        a.shift(Move::Next);
        b.shift(Move::Next);
        a.tick(0.1);
        for _ in 0..12 {
            b.tick(1.0 / 120.0);
        }
        assert!((a.offset - b.offset).abs() < 0.0001);
        b.shift(Move::Previous);
        b.tick(1.0);
        assert_eq!(b.offset, 0.0);
    }
}
