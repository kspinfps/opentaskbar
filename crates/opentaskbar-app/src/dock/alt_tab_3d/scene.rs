use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::time::{Duration, Instant};

use crate::design::{self, d2d::d2d_rect as rect};
use crate::dock::dcomp::{DcompEngine, VisualNode, color_rgba, rrect};
use crate::platform::icon_cache::{self, RawIcon};
use opentaskbar_core::settings::AltTabStyle;
use opentaskbar_shell::tracker::RunningWindow;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectComposition::{
    IDCompositionMatrixTransform3D, IDCompositionSurface, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use super::capture::{self, Capture};
use super::layout::{Layout, Pose};

const REFLECTION_SCALE_Y: f32 = 0.56;

fn child(
    engine: &DcompEngine,
    parent: &IDCompositionVisual,
    content: Option<&IDCompositionSurface>,
) -> Result<VisualNode> {
    let node = engine.create_node()?;
    node.try_set_content(content)?;
    // SAFETY: both visuals belong to the same device. New children go on top.
    unsafe {
        parent.AddVisual(&node.visual, true, None)?;
    }
    Ok(node)
}

fn place_icon(node: &VisualNode, x: f32, y: f32, side: f32) {
    let scale = (side / icon_cache::ICON_PX as f32).max(0.01);
    node.set_transform(
        scale,
        scale,
        (x - side * 0.5).round(),
        (y - side * 0.5).round(),
    );
}

fn icon(engine: &DcompEngine, window: &RunningWindow) -> Result<IDCompositionSurface> {
    let px = icon_cache::ICON_PX;
    let cached = icon_cache::lookup_memory_cached(&window.exe_path, px)
        .map(|(width, height, pixels)| RawIcon {
            width,
            height,
            pixels: pixels.into(),
        })
        .or_else(|| icon_cache::extract_process_icon_cached(&window.exe_path));
    if let Some(raw) = cached {
        engine.create_scaled_icon_surface(&raw, px, px)
    } else {
        engine.create_fallback_tile_surface(&window.title.chars().take(1).collect::<String>(), px)
    }
}

fn app_display_name(window: &RunningWindow) -> String {
    std::path::Path::new(&window.exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map_or_else(|| window.title.clone(), str::to_owned)
}

fn backdrop(engine: &DcompEngine, w: f32, h: f32, style: AltTabStyle) -> Result<()> {
    let (top_color, bottom_color) = if style == AltTabStyle::ReflectiveDeck {
        (color_rgba(14, 18, 28, 0.72), color_rgba(3, 4, 8, 0.94))
    } else {
        (color_rgba(28, 35, 52, 0.52), color_rgba(5, 7, 14, 0.86))
    };
    // A low-resolution gradient scales smoothly and avoids a full monitor-sized allocation.
    let surface = engine.draw_surface(256, 256, |dc, _, _| {
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: top_color,
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: bottom_color,
            },
        ];
        // SAFETY: all brushes are local to this active D2D drawing context.
        unsafe {
            let stops = dc.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            )?;
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: Vector2 { X: 128.0, Y: 115.0 },
                gradientOriginOffset: Vector2::default(),
                radiusX: 165.0,
                radiusY: 165.0,
            };
            let brush = dc.CreateRadialGradientBrush(&raw const props, None, &stops)?;
            dc.FillRectangle(std::ptr::from_ref(&rect(0.0, 0.0, 256.0, 256.0)), &brush);
        }
        Ok(())
    })?;
    child(engine, &engine.root, Some(&surface))?.set_transform(w / 256.0, h / 256.0, 0.0, 0.0);
    Ok(())
}

fn draw_reflective_floor(engine: &DcompEngine, l: Layout) -> Result<()> {
    let floor_top = (l.center.1 + l.height * 0.48).round();
    let floor_h = (l.screen_h - floor_top).max(40.0);
    let surface = engine.draw_surface(256, 256, |dc, _, _| {
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: color_rgba(44, 52, 72, 0.44),
            },
            D2D1_GRADIENT_STOP {
                position: 0.12,
                color: color_rgba(14, 17, 26, 0.72),
            },
            D2D1_GRADIENT_STOP {
                position: 0.65,
                color: color_rgba(5, 7, 12, 0.92),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: color_rgba(2, 3, 6, 0.96),
            },
        ];
        // SAFETY: brushes live strictly inside this active D2D drawing callback.
        unsafe {
            let stops = dc.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            )?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: 0.0, Y: 0.0 },
                endPoint: Vector2 { X: 0.0, Y: 256.0 },
            };
            let brush = dc.CreateLinearGradientBrush(&raw const props, None, &stops)?;
            dc.FillRectangle(std::ptr::from_ref(&rect(0.0, 0.0, 256.0, 256.0)), &brush);
            let horizon = dc.CreateSolidColorBrush(
                std::ptr::from_ref(&color_rgba(255, 255, 255, 0.22)),
                None,
            )?;
            dc.FillRectangle(std::ptr::from_ref(&rect(0.0, 0.0, 256.0, 2.0)), &horizon);
        }
        Ok(())
    })?;
    child(engine, &engine.root, Some(&surface))?.set_transform(
        l.screen_w / 256.0,
        floor_h / 256.0,
        0.0,
        floor_top,
    );
    Ok(())
}

fn draw_reflection_fade_mask(
    engine: &DcompEngine,
    width: f32,
    height: f32,
) -> Result<IDCompositionSurface> {
    engine.draw_surface(
        width.ceil().max(2.0) as u32,
        height.ceil().max(2.0) as u32,
        |dc, w, h| {
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: color_rgba(6, 8, 14, 0.18),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.45,
                    color: color_rgba(6, 8, 14, 0.68),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color_rgba(4, 6, 10, 0.98),
                },
            ];
            // SAFETY: brushes are scoped to this draw call.
            unsafe {
                let stops = dc.CreateGradientStopCollection(
                    &stops,
                    D2D1_COLOR_SPACE_SRGB,
                    D2D1_COLOR_SPACE_SRGB,
                    D2D1_BUFFER_PRECISION_8BPC_UNORM,
                    D2D1_EXTEND_MODE_CLAMP,
                    D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
                )?;
                // Note: drawn in flipped card-local Y space (top of reflection is local Y = h, bottom is Y = 0).
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: 0.0, Y: h },
                    endPoint: Vector2 { X: 0.0, Y: 0.0 },
                };
                let brush = dc.CreateLinearGradientBrush(&raw const props, None, &stops)?;
                dc.FillRectangle(std::ptr::from_ref(&rect(0.0, 0.0, w, h)), &brush);
            }
            Ok(())
        },
    )
}

fn panel(
    engine: &DcompEngine,
    width: f32,
    height: f32,
    radius: f32,
    alpha: f32,
    outline: f32,
) -> Result<IDCompositionSurface> {
    panel_colored(
        engine,
        width,
        height,
        radius,
        (29, 35, 48),
        alpha,
        (255, 255, 255),
        outline,
    )
}

#[allow(clippy::too_many_arguments)]
fn panel_colored(
    engine: &DcompEngine,
    width: f32,
    height: f32,
    radius: f32,
    fill_rgb: (u8, u8, u8),
    alpha: f32,
    edge_rgb: (u8, u8, u8),
    outline: f32,
) -> Result<IDCompositionSurface> {
    engine.draw_surface(
        width.ceil().max(2.0) as u32,
        height.ceil().max(2.0) as u32,
        |dc, w, h| {
            let shape = rrect(1.0, 1.0, (w - 1.0).max(2.0), (h - 1.0).max(2.0), radius);
            // SAFETY: the surface owns the drawing context through this callback.
            unsafe {
                if alpha > 0.0 {
                    let fill = dc.CreateSolidColorBrush(
                        std::ptr::from_ref(&color_rgba(fill_rgb.0, fill_rgb.1, fill_rgb.2, alpha)),
                        None,
                    )?;
                    dc.FillRoundedRectangle(&raw const shape, &fill);
                }
                if outline > 0.0 {
                    let edge = dc.CreateSolidColorBrush(
                        std::ptr::from_ref(&color_rgba(
                            edge_rgb.0, edge_rgb.1, edge_rgb.2, outline,
                        )),
                        None,
                    )?;
                    dc.DrawRoundedRectangle(
                        &raw const shape,
                        &edge,
                        if outline > 0.85 { 2.0 } else { 1.0 },
                        None,
                    );
                }
            }
            Ok(())
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_text_surface(
    engine: &DcompEngine,
    text_str: &str,
    font_size: f32,
    bold: bool,
    max_width: f32,
    height: f32,
    rgb: (u8, u8, u8),
    alpha: f32,
    centered: bool,
) -> Result<(IDCompositionSurface, f32)> {
    let text: Vec<u16> = text_str.encode_utf16().collect();
    let font = engine.cached_text_format(font_size, bold, 0)?;
    let max_width = max_width.max(16.0);
    let height = height.max(12.0);
    let mut metrics = DWRITE_TEXT_METRICS::default();
    // SAFETY: text and font outlive the synchronous DirectWrite measurement.
    unsafe {
        let layout = engine
            .dwrite_factory
            .CreateTextLayout(&text, &font, max_width, height)?;
        let _ = layout.SetTextAlignment(if centered {
            DWRITE_TEXT_ALIGNMENT_CENTER
        } else {
            DWRITE_TEXT_ALIGNMENT_LEADING
        });
        layout.GetMetrics(&raw mut metrics)?;
    }
    let width = if centered {
        max_width.ceil()
    } else {
        (metrics.width + 6.0).min(max_width).max(16.0).ceil()
    };
    let surface = engine.draw_surface(width as u32, height.ceil() as u32, |dc, w, h| {
        // SAFETY: all drawing uses the engine's active surface and matching font.
        unsafe {
            let ink = dc.CreateSolidColorBrush(
                std::ptr::from_ref(&color_rgba(rgb.0, rgb.1, rgb.2, alpha)),
                None,
            )?;
            let layout = engine.dwrite_factory.CreateTextLayout(&text, &font, w, h)?;
            let _ = layout.SetTextAlignment(if centered {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            dc.DrawTextLayout(
                Vector2 { X: 0.0, Y: 0.0 },
                &layout,
                &ink,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    })?;
    Ok((surface, width))
}

fn draw_radial_ring(
    engine: &DcompEngine,
    size: f32,
    r_inner: f32,
    r_outer: f32,
    slices: usize,
) -> Result<IDCompositionSurface> {
    let half = size * 0.5;
    let slices = slices.max(1);
    engine.draw_surface(
        size.ceil().max(4.0) as u32,
        size.ceil().max(4.0) as u32,
        |dc, _, _| {
            // SAFETY: D2D brushes and geometries live strictly within this callback.
            unsafe {
                let r_mid = (r_inner + r_outer) * 0.5;
                let stroke_w = (r_outer - r_inner).max(2.0);
                let ring_brush = dc.CreateSolidColorBrush(
                    std::ptr::from_ref(&color_rgba(22, 27, 38, 0.86)),
                    None,
                )?;
                let border_brush = dc.CreateSolidColorBrush(
                    std::ptr::from_ref(&color_rgba(255, 255, 255, 0.24)),
                    None,
                )?;
                let divider_brush = dc.CreateSolidColorBrush(
                    std::ptr::from_ref(&color_rgba(255, 255, 255, 0.14)),
                    None,
                )?;
                let mid_ellipse = D2D1_ELLIPSE {
                    point: Vector2 { X: half, Y: half },
                    radiusX: r_mid,
                    radiusY: r_mid,
                };
                dc.DrawEllipse(&raw const mid_ellipse, &ring_brush, stroke_w, None);
                let outer_ellipse = D2D1_ELLIPSE {
                    point: Vector2 { X: half, Y: half },
                    radiusX: r_outer,
                    radiusY: r_outer,
                };
                dc.DrawEllipse(&raw const outer_ellipse, &border_brush, 1.25, None);
                let inner_ellipse = D2D1_ELLIPSE {
                    point: Vector2 { X: half, Y: half },
                    radiusX: r_inner,
                    radiusY: r_inner,
                };
                dc.DrawEllipse(&raw const inner_ellipse, &border_brush, 1.25, None);
                if slices > 1 {
                    let step = TAU / slices as f32;
                    for k in 0..slices {
                        let boundary = -FRAC_PI_2 + (k as f32 - 0.5) * step;
                        let (sin_a, cos_a) = boundary.sin_cos();
                        let p0 = Vector2 {
                            X: half + r_inner * cos_a,
                            Y: half + r_inner * sin_a,
                        };
                        let p1 = Vector2 {
                            X: half + r_outer * cos_a,
                            Y: half + r_outer * sin_a,
                        };
                        dc.DrawLine(p0, p1, &divider_brush, 1.0, None);
                    }
                }
            }
            Ok(())
        },
    )
}

fn draw_radial_wedge(
    engine: &DcompEngine,
    size: f32,
    r_inner: f32,
    r_outer: f32,
    slices: usize,
    accent: (u8, u8, u8),
) -> Result<IDCompositionSurface> {
    let half = size * 0.5;
    let slices = slices.max(1);
    engine.draw_surface(
        size.ceil().max(4.0) as u32,
        size.ceil().max(4.0) as u32,
        |dc, _, _| {
            // SAFETY: path geometry and brushes are local to this draw callback.
            unsafe {
                let fill = dc.CreateSolidColorBrush(
                    std::ptr::from_ref(&color_rgba(accent.0, accent.1, accent.2, 0.52)),
                    None,
                )?;
                let rim = dc.CreateSolidColorBrush(
                    std::ptr::from_ref(&color_rgba(accent.0, accent.1, accent.2, 0.95)),
                    None,
                )?;
                if slices == 1 {
                    let r_mid = (r_inner + r_outer) * 0.5;
                    let stroke_w = (r_outer - r_inner).max(2.0);
                    let ellipse = D2D1_ELLIPSE {
                        point: Vector2 { X: half, Y: half },
                        radiusX: r_mid,
                        radiusY: r_mid,
                    };
                    dc.DrawEllipse(&raw const ellipse, &fill, stroke_w, None);
                    let outer = D2D1_ELLIPSE {
                        point: Vector2 { X: half, Y: half },
                        radiusX: r_outer - 1.0,
                        radiusY: r_outer - 1.0,
                    };
                    dc.DrawEllipse(&raw const outer, &rim, 2.0, None);
                    return Ok(());
                }
                let step = TAU / slices as f32;
                let pad_angle = (0.014_f32).min(step * 0.08);
                let start = -FRAC_PI_2 - step * 0.5 + pad_angle;
                let end = -FRAC_PI_2 + step * 0.5 - pad_angle;
                let sweep = (end - start).max(0.02);
                let arc_size = if sweep > PI {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                };
                let polar = |r: f32, a: f32| Vector2 {
                    X: half + r * a.cos(),
                    Y: half + r * a.sin(),
                };
                let path = engine.d2d_factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(polar(r_outer - 1.0, start), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: polar(r_outer - 1.0, end),
                    size: D2D_SIZE_F {
                        width: r_outer - 1.0,
                        height: r_outer - 1.0,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: arc_size,
                });
                sink.AddLine(polar(r_inner + 1.0, end));
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: polar(r_inner + 1.0, start),
                    size: D2D_SIZE_F {
                        width: r_inner + 1.0,
                        height: r_inner + 1.0,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                    arcSize: arc_size,
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                dc.FillGeometry(&path, &fill, None);
                dc.DrawGeometry(&path, &rim, 1.5, None);
            }
            Ok(())
        },
    )
}

fn draw_radial_hub_bg(engine: &DcompEngine, r_inner: f32) -> Result<IDCompositionSurface> {
    let side = (r_inner * 2.0 + 4.0).ceil().max(8.0);
    let half = side * 0.5;
    engine.draw_surface(side as u32, side as u32, |dc, _, _| {
        // SAFETY: brushes are local to this draw callback.
        unsafe {
            let fill =
                dc.CreateSolidColorBrush(std::ptr::from_ref(&color_rgba(16, 20, 30, 0.94)), None)?;
            let rim = dc.CreateSolidColorBrush(
                std::ptr::from_ref(&color_rgba(255, 255, 255, 0.22)),
                None,
            )?;
            let ellipse = D2D1_ELLIPSE {
                point: Vector2 { X: half, Y: half },
                radiusX: (r_inner - 2.0).max(2.0),
                radiusY: (r_inner - 2.0).max(2.0),
            };
            dc.FillEllipse(&raw const ellipse, &fill);
            dc.DrawEllipse(&raw const ellipse, &rim, 1.25, None);
        }
        Ok(())
    })
}

struct ReflectionNode {
    root: VisualNode,
    icon: VisualNode,
    image: VisualNode,
}

struct Card {
    root: VisualNode,
    transform: IDCompositionMatrixTransform3D,
    icon: VisualNode,
    image: VisualNode,
    surface: Option<IDCompositionSurface>,
    border: VisualNode,
    reflection: Option<ReflectionNode>,
    _card_title: Option<VisualNode>,
    sampled: bool,
}

impl Card {
    fn preview(&mut self, engine: &DcompEngine, capture: &Capture, l: Layout) -> Result<bool> {
        if self.surface.is_none() {
            // SAFETY: dimensions are positive physical pixels bounded by the monitor.
            self.surface = Some(unsafe {
                engine.dcomp_device.CreateSurface(
                    l.width.max(2.0) as u32,
                    l.height.max(2.0) as u32,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )?
            });
        }
        let Some(surface) = self.surface.as_ref() else {
            return Ok(false);
        };
        let Some(valid) = capture.update(engine, surface, l)? else {
            return Ok(false);
        };
        self.image.try_set_content(valid.then_some(surface))?;
        self.icon.set_opacity(if valid { 0.0 } else { 1.0 });
        if let Some(refl) = &self.reflection {
            refl.image.try_set_content(valid.then_some(surface))?;
            refl.icon.set_opacity(if valid { 0.0 } else { 1.0 });
        }
        self.sampled = true;
        Ok(true)
    }

    fn fallback(&mut self) -> Result<()> {
        self.image.try_set_content(None)?;
        self.icon.set_opacity(1.0);
        if let Some(refl) = &self.reflection {
            refl.image.try_set_content(None)?;
            refl.icon.set_opacity(1.0);
        }
        self.surface = None;
        self.sampled = true;
        Ok(())
    }
}

struct ListRowVisual {
    icon: VisualNode,
    label: VisualNode,
}

struct ListState {
    rows: Vec<ListRowVisual>,
    scroll_start: usize,
    scrollbar: Option<VisualNode>,
}

struct IconGridState {
    page_start: usize,
    icons: Vec<VisualNode>,
}

struct RadialState {
    page_start: usize,
    slice_count: usize,
    wheel_size: f32,
    ring: VisualNode,
    wedge: VisualNode,
    icons: Vec<VisualNode>,
    hub_icon: VisualNode,
    hub_app: VisualNode,
    hub_title: VisualNode,
}

struct ReflectiveBar {
    track_x: f32,
    track_y: f32,
    track_w: f32,
    thumb_w: f32,
    thumb: VisualNode,
}

pub(super) struct Scene {
    engine: DcompEngine,
    group: VisualNode,
    base: Option<IDCompositionSurface>,
    outline: Option<IDCompositionSurface>,
    reflection_fade: Option<IDCompositionSurface>,
    icons: Vec<IDCompositionSurface>,
    titles: Vec<String>,
    title: VisualNode,
    title_icon: VisualNode,
    highlight: Option<VisualNode>,
    reflective_bar: Option<ReflectiveBar>,
    list_state: Option<ListState>,
    icon_grid_state: Option<IconGridState>,
    radial_state: Option<RadialState>,
    cards: HashMap<usize, Card>,
    pub stack: Vec<(usize, Pose)>,
    pub layout: Layout,
    accent: (u8, u8, u8),
    stream: Option<Capture>,
    snapshot: Option<(usize, Capture, Instant)>,
}

impl Drop for Scene {
    fn drop(&mut self) {
        self.stream = None;
        self.snapshot = None;
        self.engine.detach_target();
    }
}

impl Scene {
    pub fn new(
        hwnd: usize,
        width: f32,
        height: f32,
        windows: &[RunningWindow],
        style: AltTabStyle,
    ) -> Result<Self> {
        let engine = DcompEngine::new(hwnd)?;
        let dpi = crate::platform::win32::dpi_scale(hwnd);
        let style = style.resolved();
        let l = Layout::new(style, width, height, dpi, windows.len());
        let accent = design::active_palette(true).accent;

        backdrop(&engine, width, height, style)?;

        if style == AltTabStyle::ReflectiveDeck {
            draw_reflective_floor(&engine, l)?;
        }

        // Optional grid container panel behind CompactGrid.
        if style == AltTabStyle::CompactGrid && !windows.is_empty() {
            let (_, visible_len) = l.grid_window(windows.len(), 0);
            let (gx, gy, gw, gh) = l.grid_container_rect(visible_len);
            let glass = panel(&engine, gw, gh, 18.0 * l.dpi, 0.78, 0.24)?;
            child(&engine, &engine.root, Some(&glass))?.set_transform(1.0, 1.0, gx, gy);
        }

        // Sliding selection highlight behind CompactGrid cards.
        let mut highlight: Option<VisualNode> = None;
        if style == AltTabStyle::CompactGrid {
            let pad = (6.0 * l.dpi).round();
            let active = panel_colored(
                &engine,
                l.width + pad * 2.0,
                l.height + pad * 2.0,
                16.0 * l.dpi,
                accent,
                0.34,
                accent,
                0.92,
            )?;
            highlight = Some(child(&engine, &engine.root, Some(&active))?);
        }

        let group = child(&engine, &engine.root, None)?;

        let (base, outline, reflection_fade) = if style.uses_live_capture() {
            let card_radius = if style == AltTabStyle::TitledGrid {
                10.0 * l.dpi
            } else {
                14.0 * l.dpi
            };
            let base = panel(&engine, l.width, l.height, card_radius, 1.0, 0.25)?;
            let outline_rgb = match style {
                AltTabStyle::OverviewGrid | AltTabStyle::CompactGrid | AltTabStyle::TitledGrid => {
                    accent
                }
                _ => (255, 255, 255),
            };
            let outline = panel_colored(
                &engine,
                l.width,
                l.height,
                card_radius,
                (0, 0, 0),
                0.0,
                outline_rgb,
                1.0,
            )?;
            let fade = if style == AltTabStyle::ReflectiveDeck {
                Some(draw_reflection_fade_mask(&engine, l.width, l.height)?)
            } else {
                None
            };
            (Some(base), Some(outline), fade)
        } else {
            (None, None, None)
        };

        let mut icons = Vec::with_capacity(windows.len());
        let mut titles = Vec::with_capacity(windows.len());
        for window in windows {
            icons.push(icon(&engine, window)?);
            titles.push(window.title.clone());
        }

        let title = child(&engine, &engine.root, None)?;
        let title_icon = child(&engine, &engine.root, None)?;

        let mut reflective_bar = None;
        let mut list_state = None;
        let mut icon_grid_state = None;
        let mut radial_state = None;

        if l.shows_bottom_strip() && !windows.is_empty() {
            let pad = 6.0 * l.dpi;
            let total = l.slot * windows.len() as f32;
            let glass = panel(
                &engine,
                total + pad * 2.0,
                l.slot + pad * 2.0,
                l.slot * 0.5 + pad,
                0.82,
                0.25,
            )?;
            child(&engine, &engine.root, Some(&glass))?.set_transform(
                1.0,
                1.0,
                l.strip_left - pad,
                l.strip_y - l.slot * 0.5 - pad,
            );
            let active = engine.draw_surface(
                l.slot.ceil().max(2.0) as u32,
                l.slot.ceil().max(2.0) as u32,
                |dc, w, h| {
                    // SAFETY: brush and rounded rect live inside this callback.
                    unsafe {
                        let brush = dc.CreateSolidColorBrush(
                            std::ptr::from_ref(&color_rgba(accent.0, accent.1, accent.2, 0.68)),
                            None,
                        )?;
                        dc.FillRoundedRectangle(
                            std::ptr::from_ref(&rrect(0.0, 0.0, w, h, w * 0.33)),
                            &brush,
                        );
                    }
                    Ok(())
                },
            )?;
            highlight = Some(child(&engine, &engine.root, Some(&active))?);
            for (i, surface) in icons.iter().enumerate() {
                let node = child(&engine, &engine.root, Some(surface))?;
                place_icon(
                    &node,
                    l.strip_left + (i as f32 + 0.5) * l.slot,
                    l.strip_y,
                    l.slot * 0.68,
                );
            }
        } else if style == AltTabStyle::ReflectiveDeck && !windows.is_empty() {
            let track_w = (l.screen_w * 0.36)
                .clamp(220.0 * l.dpi, 480.0 * l.dpi)
                .round();
            let track_h = (6.0 * l.dpi).round().max(4.0);
            let track_x = ((l.screen_w - track_w) * 0.5).round();
            let track_y = (l.screen_h - 46.0 * l.dpi).round();
            let track_surf = panel_colored(
                &engine,
                track_w,
                track_h,
                track_h * 0.5,
                (255, 255, 255),
                0.18,
                (255, 255, 255),
                0.15,
            )?;
            child(&engine, &engine.root, Some(&track_surf))?
                .set_transform(1.0, 1.0, track_x, track_y);
            let thumb_w = (track_w / windows.len().max(1) as f32)
                .clamp(28.0 * l.dpi, track_w)
                .round();
            let thumb_surf = panel_colored(
                &engine,
                thumb_w,
                track_h,
                track_h * 0.5,
                accent,
                0.95,
                (255, 255, 255),
                0.4,
            )?;
            let thumb = child(&engine, &engine.root, Some(&thumb_surf))?;
            reflective_bar = Some(ReflectiveBar {
                track_x,
                track_y,
                track_w,
                thumb_w,
                thumb,
            });
        } else if style == AltTabStyle::IconStrip && !windows.is_empty() {
            let (pill_x, pill_y, pill_w, pill_h, slot, start_x, center_y) =
                l.icon_strip_metrics(windows.len());
            let glass = panel(&engine, pill_w, pill_h, pill_h * 0.5, 0.86, 0.28)?;
            child(&engine, &engine.root, Some(&glass))?.set_transform(1.0, 1.0, pill_x, pill_y);
            let active_surf =
                panel_colored(&engine, slot, slot, slot * 0.30, accent, 0.56, accent, 0.92)?;
            highlight = Some(child(&engine, &engine.root, Some(&active_surf))?);
            for (i, surface) in icons.iter().enumerate() {
                let node = child(&engine, &engine.root, Some(surface))?;
                place_icon(
                    &node,
                    start_x + (i as f32 + 0.5) * slot,
                    center_y,
                    slot * 0.66,
                );
            }
        } else if style == AltTabStyle::VerticalList && !windows.is_empty() {
            let (panel_x, panel_y, panel_w, panel_h, row_h, visible_rows) =
                l.vertical_list_metrics(windows.len());
            let pad = (12.0 * l.dpi).round();
            let glass = panel(&engine, panel_w, panel_h, 16.0 * l.dpi, 0.90, 0.26)?;
            child(&engine, &engine.root, Some(&glass))?.set_transform(1.0, 1.0, panel_x, panel_y);
            let bar_surf = panel_colored(
                &engine,
                (panel_w - pad * 2.0).max(20.0),
                (row_h - 4.0 * l.dpi).max(18.0),
                10.0 * l.dpi,
                accent,
                0.38,
                accent,
                0.88,
            )?;
            highlight = Some(child(&engine, &engine.root, Some(&bar_surf))?);
            let mut rows = Vec::with_capacity(visible_rows);
            for _ in 0..visible_rows {
                let row_icon = child(&engine, &engine.root, None)?;
                let row_label = child(&engine, &engine.root, None)?;
                rows.push(ListRowVisual {
                    icon: row_icon,
                    label: row_label,
                });
            }
            let scrollbar = if windows.len() > visible_rows {
                let thumb_h = ((panel_h - pad * 2.0) * visible_rows as f32 / windows.len() as f32)
                    .max(24.0 * l.dpi);
                let sb_surf = panel_colored(
                    &engine,
                    4.0 * l.dpi,
                    thumb_h,
                    2.0 * l.dpi,
                    (255, 255, 255),
                    0.45,
                    (255, 255, 255),
                    0.0,
                )?;
                Some(child(&engine, &engine.root, Some(&sb_surf))?)
            } else {
                None
            };
            list_state = Some(ListState {
                rows,
                scroll_start: usize::MAX,
                scrollbar,
            });
        } else if style == AltTabStyle::IconGrid && !windows.is_empty() {
            let (_, visible_len) = l.grid_window(windows.len(), 0);
            let (panel_x, panel_y, panel_w, panel_h, cell, _pad) = l.icon_grid_metrics(visible_len);
            let glass = panel(&engine, panel_w, panel_h, 16.0 * l.dpi, 0.88, 0.28)?;
            child(&engine, &engine.root, Some(&glass))?.set_transform(1.0, 1.0, panel_x, panel_y);
            // Framed active-window title bar panel directly underneath the icon matrix.
            let title_bar_w = panel_w.max(300.0 * l.dpi);
            let title_bar_h = (44.0 * l.dpi).round();
            let title_bar_x = ((l.screen_w - title_bar_w) * 0.5).round();
            let title_bar_y = (panel_y + panel_h + 14.0 * l.dpi).round();
            let title_bar = panel(&engine, title_bar_w, title_bar_h, 12.0 * l.dpi, 0.88, 0.26)?;
            child(&engine, &engine.root, Some(&title_bar))?.set_transform(
                1.0,
                1.0,
                title_bar_x,
                title_bar_y,
            );

            let active_surf = panel_colored(
                &engine,
                cell,
                cell,
                14.0 * l.dpi,
                accent,
                0.48,
                accent,
                0.92,
            )?;
            highlight = Some(child(&engine, &engine.root, Some(&active_surf))?);
            let mut grid_icons = Vec::with_capacity(visible_len);
            for _ in 0..visible_len {
                grid_icons.push(child(&engine, &engine.root, None)?);
            }
            icon_grid_state = Some(IconGridState {
                page_start: usize::MAX,
                icons: grid_icons,
            });
        } else if style == AltTabStyle::RadialWheel && !windows.is_empty() {
            let (cx, cy, r_inner, r_outer, slices) = l.radial_metrics(windows.len(), 0);
            let wheel_size = (r_outer * 2.0 + 16.0 * l.dpi).ceil();
            let ring_surf = draw_radial_ring(&engine, wheel_size, r_inner, r_outer, slices)?;
            let ring = child(&engine, &engine.root, Some(&ring_surf))?;
            ring.set_transform(
                1.0,
                1.0,
                (cx - wheel_size * 0.5).round(),
                (cy - wheel_size * 0.5).round(),
            );
            let wedge_surf =
                draw_radial_wedge(&engine, wheel_size, r_inner, r_outer, slices, accent)?;
            let wedge = child(&engine, &engine.root, Some(&wedge_surf))?;
            let hub_bg_surf = draw_radial_hub_bg(&engine, r_inner)?;
            let hub_side = (r_inner * 2.0 + 4.0).ceil();
            child(&engine, &engine.root, Some(&hub_bg_surf))?.set_transform(
                1.0,
                1.0,
                (cx - hub_side * 0.5).round(),
                (cy - hub_side * 0.5).round(),
            );
            let mut radial_icons = Vec::with_capacity(slices);
            for _ in 0..slices {
                radial_icons.push(child(&engine, &engine.root, None)?);
            }
            let hub_icon = child(&engine, &engine.root, None)?;
            let hub_app = child(&engine, &engine.root, None)?;
            let hub_title = child(&engine, &engine.root, None)?;
            radial_state = Some(RadialState {
                page_start: usize::MAX,
                slice_count: slices,
                wheel_size,
                ring,
                wedge,
                icons: radial_icons,
                hub_icon,
                hub_app,
                hub_title,
            });
        }

        Ok(Self {
            engine,
            group,
            base,
            outline,
            reflection_fade,
            icons,
            titles,
            title,
            title_icon,
            highlight,
            reflective_bar,
            list_state,
            icon_grid_state,
            radial_state,
            cards: HashMap::new(),
            stack: Vec::new(),
            layout: l,
            accent,
            stream: None,
            snapshot: None,
        })
    }

    pub fn hit(&self, count: usize, selected: usize, x: f32, y: f32) -> Option<usize> {
        let l = self.layout;
        match l.style {
            AltTabStyle::IconStrip => l.icon_strip_at(count, x, y),
            AltTabStyle::VerticalList => l.vertical_list_at(count, selected, x, y),
            AltTabStyle::IconGrid => l.icon_grid_at(count, selected, x, y),
            AltTabStyle::RadialWheel => l.radial_slice_at(count, selected, x, y),
            _ => l.icon_at(count, x, y).or_else(|| {
                self.stack
                    .iter()
                    .rev()
                    .find(|(_, pose)| pose.contains(l, x, y))
                    .map(|p| p.0)
            }),
        }
    }

    pub fn focus(&mut self, i: usize, window: &RunningWindow) -> Result<()> {
        self.stream = None;
        self.snapshot = None;
        if let Some(card) = self.cards.get_mut(&i) {
            card.sampled = false;
        }
        let l = self.layout;

        if l.style == AltTabStyle::RadialWheel {
            self.update_radial_hub(i, window)?;
            return Ok(());
        }
        if l.style == AltTabStyle::VerticalList {
            // VerticalList renders titles directly in each row; hide shared floating caption.
            self.title.hide();
            self.title_icon.hide();
            return Ok(());
        }
        if l.style == AltTabStyle::TitledGrid {
            // Each card already shows its clipped window title underneath.
            self.title.hide();
            self.title_icon.hide();
            return Ok(());
        }

        let (caption_y, max_w, show_icon) = match l.style {
            AltTabStyle::ReflectiveDeck => (
                (l.screen_h - 82.0 * l.dpi).round(),
                (l.screen_w * 0.55).max(320.0),
                true,
            ),
            AltTabStyle::IconStrip => {
                let (_, pill_y, _, pill_h, _, _, _) = l.icon_strip_metrics(self.icons.len());
                (
                    (pill_y + pill_h + 28.0 * l.dpi).round(),
                    (l.screen_w * 0.60).max(300.0),
                    false,
                )
            }
            AltTabStyle::IconGrid => {
                let (_, visible_len) = l.grid_window(self.icons.len(), i);
                let (_, panel_y, panel_w, panel_h, _, _) = l.icon_grid_metrics(visible_len);
                (
                    (panel_y + panel_h + 14.0 * l.dpi + 22.0 * l.dpi).round(),
                    (panel_w.max(300.0 * l.dpi) - 56.0 * l.dpi).max(160.0),
                    true,
                )
            }
            AltTabStyle::OverviewGrid | AltTabStyle::CompactGrid => {
                let (_, visible_len) = l.grid_window(self.icons.len(), i);
                let (_, gy, _, gh) = l.grid_container_rect(visible_len);
                (
                    (gy + gh + 26.0 * l.dpi)
                        .min(l.screen_h - 32.0 * l.dpi)
                        .round(),
                    (l.screen_w * 0.60).max(320.0),
                    true,
                )
            }
            _ => {
                let base_y = l.center.1 + l.height * 0.5 + 32.0 * l.dpi;
                let clamped_y = if l.shows_bottom_strip() {
                    base_y.min(l.strip_y - l.slot * 0.5 - 28.0 * l.dpi)
                } else {
                    base_y.min(l.screen_h - 42.0 * l.dpi)
                };
                (clamped_y.round(), l.width.max(360.0 * l.dpi), true)
            }
        };

        let height = 34.0 * l.dpi;
        let (caption, width) = draw_text_surface(
            &self.engine,
            &window.title,
            design::fonts::scaled_size(17.5) * l.dpi,
            true,
            max_w,
            height,
            (255, 255, 255),
            1.0,
            false,
        )?;
        self.title.try_set_content(Some(&caption))?;
        let icon_offset = if show_icon { 18.0 * l.dpi } else { 0.0 };
        let left = l.center.0 - width * 0.5 + icon_offset;
        self.title
            .set_transform(1.0, 1.0, left.round(), (caption_y - height * 0.5).round());
        if show_icon {
            self.title_icon.try_set_content(Some(&self.icons[i]))?;
            place_icon(
                &self.title_icon,
                left - 22.0 * l.dpi,
                caption_y,
                24.0 * l.dpi,
            );
        } else {
            self.title_icon.hide();
        }
        if l.shows_bottom_strip()
            && let Some(highlight) = &self.highlight
        {
            highlight.set_transform(
                1.0,
                1.0,
                l.strip_left + i as f32 * l.slot,
                l.strip_y - l.slot * 0.5,
            );
        }
        Ok(())
    }

    fn update_radial_hub(&mut self, i: usize, window: &RunningWindow) -> Result<()> {
        let Some(radial) = &self.radial_state else {
            return Ok(());
        };
        let l = self.layout;
        let (cx, cy, r_inner, _, _) = l.radial_metrics(self.icons.len(), i);
        let max_text_w = (r_inner * 1.56).max(64.0);
        let icon_side = (r_inner * 0.44).clamp(24.0 * l.dpi, 56.0 * l.dpi);

        radial.hub_icon.try_set_content(Some(&self.icons[i]))?;
        place_icon(&radial.hub_icon, cx, cy - r_inner * 0.34, icon_side);

        let app_name = app_display_name(window);
        let app_h = (22.0 * l.dpi).round();
        let (app_surf, _) = draw_text_surface(
            &self.engine,
            &app_name,
            design::fonts::scaled_size(13.5) * l.dpi,
            true,
            max_text_w,
            app_h,
            (255, 255, 255),
            0.96,
            true,
        )?;
        radial.hub_app.try_set_content(Some(&app_surf))?;
        radial.hub_app.set_transform(
            1.0,
            1.0,
            (cx - max_text_w * 0.5).round(),
            (cy + r_inner * 0.04).round(),
        );

        let title_h = (22.0 * l.dpi).round();
        let (title_surf, _) = draw_text_surface(
            &self.engine,
            &window.title,
            design::fonts::scaled_size(11.5) * l.dpi,
            false,
            max_text_w,
            title_h,
            (205, 214, 228),
            0.88,
            true,
        )?;
        radial.hub_title.try_set_content(Some(&title_surf))?;
        radial.hub_title.set_transform(
            1.0,
            1.0,
            (cx - max_text_w * 0.5).round(),
            (cy + r_inner * 0.28).round(),
        );
        self.title.hide();
        self.title_icon.hide();
        Ok(())
    }

    fn card(&self, i: usize) -> Result<Card> {
        let engine = &self.engine;
        let l = self.layout;
        let root = engine.create_node()?;
        root.try_set_content(self.base.as_ref())?;
        // SAFETY: transform and visual share the same composition device.
        let transform = unsafe {
            let matrix = engine.dcomp_device.CreateMatrixTransform3D()?;
            root.visual.SetEffect(&matrix)?;
            matrix
        };
        let icon = child(engine, &root.visual, Some(&self.icons[i]))?;
        place_icon(
            &icon,
            l.width * 0.5,
            l.height * 0.5,
            (l.height * 0.34).min(112.0 * l.dpi),
        );
        let image = child(engine, &root.visual, None)?;
        let clip = engine.create_rect_clip()?;
        let radius = if l.style == AltTabStyle::TitledGrid {
            10.0 * l.dpi
        } else {
            14.0 * l.dpi
        };
        DcompEngine::update_rounded_clip_rect(
            &clip,
            1.0,
            1.0,
            (l.width - 1.0).max(2.0),
            (l.height - 1.0).max(2.0),
            radius,
            radius,
        );
        image.set_clip(&clip);
        let border = child(engine, &root.visual, self.outline.as_ref())?;

        // Real vertically flipped reflection child visual created ONLY for ReflectiveDeck.
        let reflection = if l.style == AltTabStyle::ReflectiveDeck {
            let refl_root = child(engine, &root.visual, self.base.as_ref())?;
            let flip = Matrix3x2 {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: -REFLECTION_SCALE_Y,
                M31: 0.0,
                M32: l.height * (1.0 + REFLECTION_SCALE_Y) + 5.0 * l.dpi,
            };
            // SAFETY: reflection visual transform belongs to this DComp device.
            unsafe {
                refl_root.transform.SetMatrix(&raw const flip)?;
            }
            let refl_icon = child(engine, &refl_root.visual, Some(&self.icons[i]))?;
            place_icon(
                &refl_icon,
                l.width * 0.5,
                l.height * 0.5,
                (l.height * 0.34).min(112.0 * l.dpi),
            );
            let refl_image = child(engine, &refl_root.visual, None)?;
            refl_image.set_clip(&clip);
            if let Some(fade) = &self.reflection_fade {
                let _fade_node = child(engine, &refl_root.visual, Some(fade))?;
            }
            Some(ReflectionNode {
                root: refl_root,
                icon: refl_icon,
                image: refl_image,
            })
        } else {
            None
        };

        // Clipped per-card window title underneath thumbnail ONLY for TitledGrid.
        let card_title = if l.style == AltTabStyle::TitledGrid {
            let title_text = self.titles.get(i).map_or("", String::as_str);
            let title_h = (l.card_title_h - 4.0 * l.dpi).max(16.0);
            let (surf, _) = draw_text_surface(
                engine,
                title_text,
                design::fonts::scaled_size(12.5) * l.dpi,
                false,
                (l.width - 8.0 * l.dpi).max(24.0),
                title_h,
                (238, 242, 248),
                0.95,
                true,
            )?;
            let node = child(engine, &root.visual, Some(&surf))?;
            node.set_transform(1.0, 1.0, 4.0 * l.dpi, (l.height + 4.0 * l.dpi).round());
            Some(node)
        } else {
            None
        };

        Ok(Card {
            root,
            transform,
            icon,
            image,
            surface: None,
            border,
            reflection,
            _card_title: card_title,
            sampled: false,
        })
    }

    pub fn arrange(&mut self, selected: usize, offset: f32) -> Result<()> {
        let count = self.icons.len();
        if count == 0 {
            return self.commit();
        }
        let selected = selected.min(count - 1);
        match self.layout.style {
            AltTabStyle::IconStrip => {
                self.arrange_icon_strip(count, selected, offset);
                return self.commit();
            }
            AltTabStyle::VerticalList => {
                self.arrange_vertical_list(count, selected, offset)?;
                return self.commit();
            }
            AltTabStyle::IconGrid => {
                self.arrange_icon_grid(count, selected, offset)?;
                return self.commit();
            }
            AltTabStyle::RadialWheel => {
                self.arrange_radial_wheel(count, selected, offset)?;
                return self.commit();
            }
            _ => {}
        }

        let stack = self.layout.cards(count, selected, offset);
        let reorder = stack.iter().map(|p| p.0).ne(self.stack.iter().map(|p| p.0));
        if reorder {
            self.group.remove_all_children();
            self.cards.retain(|i, _| stack.iter().any(|p| p.0 == *i));
        }
        for &(index, pose) in &stack {
            if !self.cards.contains_key(&index) {
                let card = self.card(index)?;
                self.cards.insert(index, card);
            }
            let card = &self.cards[&index];
            let matrix = pose.matrix(self.layout);
            // SAFETY: each card belongs to this visual tree, ordered back to front.
            unsafe {
                if reorder {
                    self.group.visual.AddVisual(&card.root.visual, true, None)?;
                }
                card.transform.SetMatrix(&raw const matrix)?;
            }
            card.root.set_opacity(pose.alpha);
            card.border
                .set_opacity(if index == selected { 1.0 } else { 0.0 });
            if let Some(refl) = &card.reflection {
                refl.root.set_opacity(pose.reflection_alpha);
            }
        }

        if self.layout.style == AltTabStyle::CompactGrid
            && let Some(highlight) = &self.highlight
        {
            let (start, len) = self.layout.grid_window(count, selected);
            let local = selected.saturating_sub(start).min(len.saturating_sub(1));
            let (cx, cy) = self.layout.grid_cell_center(local, len);
            let pad = (6.0 * self.layout.dpi).round();
            highlight.set_transform(
                1.0,
                1.0,
                (cx - self.layout.width * 0.5 - pad).round(),
                (cy - self.layout.height * 0.5 - pad).round(),
            );
        }

        if let Some(bar) = &self.reflective_bar {
            let max_travel = (bar.track_w - bar.thumb_w).max(0.0);
            let frac = if count <= 1 {
                0.0
            } else {
                let visual_idx = (selected as f32 - offset).clamp(0.0, (count - 1) as f32);
                visual_idx / (count - 1) as f32
            };
            bar.thumb.set_transform(
                1.0,
                1.0,
                (bar.track_x + max_travel * frac).round(),
                bar.track_y,
            );
        }

        self.stack = stack;
        self.commit()
    }

    fn arrange_icon_strip(&self, count: usize, selected: usize, offset: f32) {
        let Some(highlight) = &self.highlight else {
            return;
        };
        let (_, _, _, _, slot, start_x, center_y) = self.layout.icon_strip_metrics(count);
        let visual_idx = (selected as f32 - offset).clamp(0.0, count.saturating_sub(1) as f32);
        highlight.set_transform(
            1.0,
            1.0,
            (start_x + visual_idx * slot).round(),
            (center_y - slot * 0.5).round(),
        );
    }

    fn arrange_vertical_list(&mut self, count: usize, selected: usize, offset: f32) -> Result<()> {
        let l = self.layout;
        let (panel_x, panel_y, panel_w, panel_h, row_h, visible_rows) =
            l.vertical_list_metrics(count);
        let pad = (12.0 * l.dpi).round();
        let scroll_start = l.vertical_list_scroll(count, selected);

        let needs_rebind = self
            .list_state
            .as_ref()
            .is_some_and(|st| st.scroll_start != scroll_start);
        if needs_rebind {
            let text_w = (panel_w - pad * 2.0 - 52.0 * l.dpi).max(80.0);
            let text_h = (24.0 * l.dpi).round();
            let font_size = design::fonts::scaled_size(14.5) * l.dpi;
            if let Some(st) = &mut self.list_state {
                st.scroll_start = scroll_start;
                for (row_idx, row) in st.rows.iter().enumerate() {
                    let win_idx = scroll_start + row_idx;
                    if win_idx >= count {
                        row.icon.hide();
                        row.label.hide();
                        continue;
                    }
                    let row_y = panel_y + pad + row_idx as f32 * row_h;
                    let cy = row_y + row_h * 0.5;
                    row.icon.try_set_content(Some(&self.icons[win_idx]))?;
                    place_icon(&row.icon, panel_x + pad + 20.0 * l.dpi, cy, 26.0 * l.dpi);
                    let title_text = self.titles.get(win_idx).map_or("", String::as_str);
                    let (surf, _) = draw_text_surface(
                        &self.engine,
                        title_text,
                        font_size,
                        false,
                        text_w,
                        text_h,
                        (242, 246, 252),
                        0.96,
                        false,
                    )?;
                    row.label.try_set_content(Some(&surf))?;
                    row.label.set_transform(
                        1.0,
                        1.0,
                        (panel_x + pad + 42.0 * l.dpi).round(),
                        (cy - text_h * 0.5).round(),
                    );
                }
            }
        }

        if let Some(highlight) = &self.highlight {
            let local = (selected.saturating_sub(scroll_start) as f32 - offset)
                .clamp(0.0, visible_rows.saturating_sub(1) as f32);
            highlight.set_transform(
                1.0,
                1.0,
                (panel_x + pad).round(),
                (panel_y + pad + local * row_h + 2.0 * l.dpi).round(),
            );
        }

        if let Some(st) = &self.list_state
            && let Some(sb) = &st.scrollbar
            && count > visible_rows
        {
            let track_h = panel_h - pad * 2.0;
            let thumb_h = (track_h * visible_rows as f32 / count as f32).max(24.0 * l.dpi);
            let frac = scroll_start as f32 / (count - visible_rows) as f32;
            sb.set_transform(
                1.0,
                1.0,
                (panel_x + panel_w - 8.0 * l.dpi).round(),
                (panel_y + pad + frac * (track_h - thumb_h)).round(),
            );
        }
        Ok(())
    }

    fn arrange_icon_grid(&mut self, count: usize, selected: usize, _offset: f32) -> Result<()> {
        let l = self.layout;
        let (start, len) = l.grid_window(count, selected);
        if let Some(st) = &mut self.icon_grid_state
            && st.page_start != start
        {
            st.page_start = start;
            let icon_side = (l.width * 0.62).round();
            for (local, node) in st.icons.iter().enumerate() {
                if local < len {
                    node.try_set_content(Some(&self.icons[start + local]))?;
                    let (cx, cy) = l.icon_grid_cell_center(local, len);
                    place_icon(node, cx, cy, icon_side);
                } else {
                    node.hide();
                }
            }
        }
        if let Some(highlight) = &self.highlight {
            let local = selected.saturating_sub(start).min(len.saturating_sub(1));
            let (cx, cy) = l.icon_grid_cell_center(local, len);
            highlight.set_transform(
                1.0,
                1.0,
                (cx - l.width * 0.5).round(),
                (cy - l.height * 0.5).round(),
            );
        }
        Ok(())
    }

    fn arrange_radial_wheel(&mut self, count: usize, selected: usize, offset: f32) -> Result<()> {
        let l = self.layout;
        let (start, len) = l.radial_window(count, selected);
        let (cx, cy, r_inner, r_outer, slices) = l.radial_metrics(count, selected);

        let needs_rebind = self
            .radial_state
            .as_ref()
            .is_some_and(|st| st.page_start != start || st.slice_count != slices);

        if needs_rebind {
            let wheel_size = self
                .radial_state
                .as_ref()
                .map_or((r_outer * 2.0 + 16.0 * l.dpi).ceil(), |st| st.wheel_size);
            let ring_surf = draw_radial_ring(&self.engine, wheel_size, r_inner, r_outer, slices)?;
            let wedge_surf = draw_radial_wedge(
                &self.engine,
                wheel_size,
                r_inner,
                r_outer,
                slices,
                self.accent,
            )?;
            if let Some(st) = &mut self.radial_state {
                st.page_start = start;
                st.slice_count = slices;
                st.ring.try_set_content(Some(&ring_surf))?;
                st.wedge.try_set_content(Some(&wedge_surf))?;
                let icon_side = ((r_outer - r_inner) * 0.46)
                    .min(TAU * ((r_inner + r_outer) * 0.5) / slices as f32 * 0.58)
                    .clamp(22.0 * l.dpi, 48.0 * l.dpi);
                for (local, node) in st.icons.iter().enumerate() {
                    if local < len {
                        node.try_set_content(Some(&self.icons[start + local]))?;
                        let (ix, iy) = l.radial_slice_center(count, selected, local);
                        place_icon(node, ix, iy, icon_side);
                    } else {
                        node.hide();
                    }
                }
            }
        }

        if let Some(st) = &self.radial_state {
            let local = selected.saturating_sub(start).min(slices.saturating_sub(1));
            let visual_slot = local as f32 - offset;
            let angle_deg = visual_slot * (360.0 / slices.max(1) as f32);
            let half = st.wheel_size * 0.5;
            st.wedge.set_rotated_transform(
                1.0,
                1.0,
                (cx - half).round(),
                (cy - half).round(),
                angle_deg,
                (half, half),
            );
        }
        Ok(())
    }

    pub fn refresh(&mut self, windows: &[RunningWindow], selected: usize) -> Result<()> {
        if !self.layout.style.uses_live_capture() {
            return Ok(());
        }
        let Some(card) = self.cards.get_mut(&selected) else {
            return Ok(());
        };
        let window = &windows[selected];
        if !capture::available(window) {
            self.stream = None;
            card.fallback()?;
        } else if let Some(stream) = &self.stream {
            if card.preview(&self.engine, stream, self.layout).is_err() {
                self.stream = None;
                card.fallback()?;
            }
        } else if !card.sampled {
            self.stream = Capture::start(window).ok();
            card.sampled = self.stream.is_none();
        }
        // Keep one live stream. Side cards get one snapshot at a time, nearest first.
        if let Some((i, stream, started)) = self.snapshot.take() {
            if let Some(card) = self.cards.get_mut(&i) {
                if !capture::available(&windows[i])
                    || started.elapsed() > Duration::from_millis(350)
                {
                    card.fallback()?;
                } else {
                    match card.preview(&self.engine, &stream, self.layout) {
                        Ok(false) => self.snapshot = Some((i, stream, started)),
                        Ok(true) => {}
                        Err(_) => card.fallback()?,
                    }
                }
            }
        } else if let Some(&(i, _)) = self
            .stack
            .iter()
            .rev()
            .find(|(i, _)| *i != selected && !self.cards[i].sampled)
        {
            if capture::available(&windows[i])
                && let Ok(stream) = Capture::start(&windows[i])
            {
                self.snapshot = Some((i, stream, Instant::now()));
            } else if let Some(card) = self.cards.get_mut(&i) {
                card.fallback()?;
            }
        }
        self.commit()
    }

    fn commit(&self) -> Result<()> {
        // SAFETY: called on the owning UI thread after all surface draws have ended.
        unsafe { self.engine.dcomp_device.Commit() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows_sys::Win32::{
        Foundation::HWND, Graphics::Gdi::UpdateWindow, UI::WindowsAndMessaging::*,
    };

    struct Fixture(HWND);

    impl Drop for Fixture {
        fn drop(&mut self) {
            // SAFETY: the test creates and destroys each fixture on the same thread.
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }

    fn fixture(style: u32, extended: u32) -> Result<Fixture> {
        // SAFETY: STATIC is a system class. No user data or custom callbacks.
        let hwnd = unsafe {
            CreateWindowExW(
                extended | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                windows::core::w!("STATIC").as_ptr(),
                std::ptr::null(),
                WS_POPUP | style,
                32,
                32,
                320,
                180,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(Fixture(hwnd))
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop with D3D11 and window capture"]
    fn composition_and_capture_smoke() -> Result<()> {
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                // SAFETY: balances the successful initialization below.
                unsafe {
                    CoUninitialize();
                }
            }
        }
        // SAFETY: the test owns this thread and releases the scene before COM.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        let _apartment = Apartment;
        let target = fixture(0, WS_EX_NOREDIRECTIONBITMAP)?;
        const SS_WHITERECT: u32 = 6;
        let source = fixture(SS_WHITERECT, 0)?;
        // SAFETY: only the test's blank fixture is shown and captured.
        unsafe {
            ShowWindow(source.0, SW_SHOWNOACTIVATE);
            UpdateWindow(source.0);
        }
        let window = RunningWindow {
            hwnd: source.0 as usize,
            pid: std::process::id(),
            title: "Fixture".into(),
            exe_path: String::new(),
            aumid: String::new(),
            is_foreground: false,
        };
        let windows: [RunningWindow; 3] = std::array::from_fn(|_| window.clone());
        let mut scene = Scene::new(
            target.0 as usize,
            320.0,
            180.0,
            &windows,
            AltTabStyle::CoverFlow,
        )?;
        scene.focus(1, &window)?;
        scene.arrange(1, 0.5)?;
        scene.arrange(1, 0.0)?;
        let stream = Capture::start(&window)?;
        let start = Instant::now();
        let card = scene.cards.get_mut(&1).unwrap();
        while !card.preview(&scene.engine, &stream, scene.layout)? {
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "WGC frame timed out"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(card.image.state.content.get().is_some_and(|id| id != 0));
        card.fallback()?;
        assert!(card.surface.is_none());
        scene.commit()
    }
}
