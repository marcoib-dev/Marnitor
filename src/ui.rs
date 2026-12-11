//! Primitivas de dibujo: formas suaves con GDI+, texto nítido con GDI y zonas
//! clicables que se registran mientras se dibuja.

use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{DrawIconEx, DI_NORMAL};

use crate::extras::Folder;
use crate::sys::wide;

// Colores 0x00RRGGBB
pub const BG: u32 = 0x0F1117;
pub const SIDE: u32 = 0x13161F;
pub const CARD: u32 = 0x1A1E29;
/// tarjeta clicable con el mouse encima
pub const CARD_HOVER: u32 = 0x20253A;
pub const RAISED: u32 = 0x242939;
pub const LINE: u32 = 0x2A3042;
pub const TEXT: u32 = 0xE9EBF2;
pub const MUTED: u32 = 0x8C93A8;
pub const ACCENT: u32 = 0x7C6CFF;
pub const TEAL: u32 = 0x2DD4BF;
pub const WARN: u32 = 0xF5B942;
pub const BAD: u32 = 0xF2616B;

pub static DPI: AtomicI32 = AtomicI32::new(96);

pub fn px(v: i32) -> i32 {
    v * DPI.load(Relaxed) / 96
}

fn pf(v: f32) -> f32 {
    v * DPI.load(Relaxed) as f32 / 96.0
}

/// GDI usa 0x00BBGGRR.
pub fn colorref(rgb: u32) -> u32 {
    (rgb & 0x00FF00) | (rgb >> 16) | ((rgb & 0xFF) << 16)
}

/// Rectángulo en píxeles lógicos: (x, y, ancho, alto)
pub type Area = (i32, i32, i32, i32);

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Page {
    #[default]
    Summary,
    Programs,
    Storage,
    /// "Carpetas grandes", se entra desde Almacenamiento
    Folders,
    Network,
    Startup,
    Assistant,
    Settings,
}

#[derive(Clone, PartialEq)]
pub enum Action {
    Go(Page),
    Free,
    Advice,
    Ask(&'static str),
    Send,
    Close(String),
    ToggleStartup(usize),
    Autostart,
    Elevate,
    /// Programas ordenados por CPU (true) o por memoria
    ShowPrograms(bool),
    Clean(Folder),
    EmptyBin,
    /// carpeta o dirección para abrir con el Explorador
    Open(&'static str),
    OpenDownloads,
    /// entrar a la carpeta número n de la lista
    FolderOpen(usize),
    FolderUp,
    /// abrir en el Explorador la carpeta que se está viendo
    Explore,
    Quit,
}

#[derive(Clone, Copy, Default)]
pub struct Fonts {
    pub small: isize,
    pub normal: isize,
    pub bold: isize,
    pub title: isize,
    pub big: isize,
    pub icon: isize,
}

impl Fonts {
    pub fn create() -> Fonts {
        let make = |size: i32, weight: i32, face: &str| unsafe {
            CreateFontW(-px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5 /* ClearType */, 0, wide(face).as_ptr()) as isize
        };
        Fonts {
            small: make(12, 400, "Segoe UI"),
            normal: make(14, 400, "Segoe UI"),
            bold: make(14, 600, "Segoe UI"),
            title: make(24, 600, "Segoe UI"),
            big: make(28, 600, "Segoe UI"),
            // fuente de iconos incluida en Windows 10 y 11
            icon: make(16, 400, "Segoe MDL2 Assets"),
        }
    }
}

pub const LEFT: u32 = DT_LEFT;
pub const CENTER: u32 = DT_CENTER;
pub const RIGHT: u32 = DT_RIGHT;

pub struct Canvas<'a> {
    pub dc: HDC,
    pub fonts: Fonts,
    pub hover: &'a Option<Action>,
    pub hits: &'a mut Vec<(Area, Action)>,
}

fn argb(rgb: u32) -> u32 {
    0xFF00_0000 | rgb
}

impl Canvas<'_> {
    fn graphics(&self, f: impl FnOnce(*mut GpGraphics)) {
        unsafe {
            let mut g = null_mut();
            if GdipCreateFromHDC(self.dc, &mut g) == 0 {
                GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
                f(g);
                GdipDeleteGraphics(g);
            }
        }
    }

    /// Rectángulo de esquinas redondeadas.
    pub fn rect(&self, (x, y, w, h): Area, radius: i32, color: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let (x, y, w, h) = (pf(x as f32), pf(y as f32), pf(w as f32), pf(h as f32));
        let d = pf(radius as f32 * 2.0).min(w).min(h).max(0.1);
        self.graphics(|g| unsafe {
            let (mut path, mut brush) = (null_mut(), null_mut());
            GdipCreatePath(FillModeAlternate, &mut path);
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
            GdipCreateSolidFill(argb(color), &mut brush);
            GdipFillPath(g, brush.cast(), path);
            GdipDeleteBrush(brush.cast());
            GdipDeletePath(path);
        });
    }

    fn pen(&self, color: u32, width: f32, f: impl FnOnce(*mut GpGraphics, *mut GpPen)) {
        self.graphics(|g| unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(argb(color), pf(width), UnitPixel, &mut pen);
            GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, DashCapRound);
            GdipSetPenLineJoin(pen, LineJoinRound);
            f(g, pen);
            GdipDeletePen(pen);
        });
    }

    /// Anillo de progreso con el centro en (cx, cy).
    pub fn ring(&self, cx: i32, cy: i32, r: i32, pct: f32, color: u32) {
        let (x, y, d) = (pf((cx - r) as f32), pf((cy - r) as f32), pf(2.0 * r as f32));
        self.pen(RAISED, 10.0, |g, p| unsafe {
            GdipDrawArc(g, p, x, y, d, d, 0.0, 360.0);
        });
        if pct > 0.0 {
            self.pen(color, 10.0, |g, p| unsafe {
                GdipDrawArc(g, p, x, y, d, d, -90.0, 3.6 * pct.min(100.0));
            });
        }
    }

    /// Gráfico de línea con valores de 0 a 100; las muestras nuevas van a la derecha.
    pub fn line_chart(&self, (x, y, w, h): Area, values: &[f32], slots: usize, color: u32) {
        if values.len() < 2 {
            return;
        }
        let step = w as f32 / (slots - 1) as f32;
        let first = x as f32 + w as f32 - step * (values.len() - 1) as f32;
        let points: Vec<PointF> = values
            .iter()
            .enumerate()
            .map(|(i, v)| PointF {
                X: pf(first + step * i as f32),
                Y: pf(y as f32 + h as f32 * (1.0 - v.clamp(0.0, 100.0) / 100.0)),
            })
            .collect();
        self.pen(color, 2.0, |g, p| unsafe {
            GdipDrawLines(g, p, points.as_ptr(), points.len() as i32);
        });
    }

    /// Icono de la aplicación.
    pub fn icon(&self, x: i32, y: i32, size: i32) {
        unsafe {
            DrawIconEx(self.dc, px(x), px(y), crate::tray::icon(px(size)), px(size), px(size), 0, null_mut(), DI_NORMAL);
        }
    }

    pub fn dot(&self, x: i32, y: i32, d: i32, color: u32) {
        self.rect((x, y, d, d), d / 2, color);
    }

    pub fn text(&self, font: isize, color: u32, (x, y, w, h): Area, align: u32, s: &str) {
        self.draw_text(font, color, (x, y, w, h), align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, s);
    }

    /// Texto de varias líneas.
    pub fn paragraph(&self, font: isize, color: u32, area: Area, align: u32, s: &str) {
        self.draw_text(font, color, area, align | DT_WORDBREAK, s);
    }

    fn draw_text(&self, font: isize, color: u32, (x, y, w, h): Area, flags: u32, s: &str) {
        let mut r = RECT { left: px(x), top: px(y), right: px(x + w), bottom: px(y + h) };
        let t = wide(s);
        unsafe {
            SelectObject(self.dc, font as HGDIOBJ);
            SetBkMode(self.dc, TRANSPARENT as i32);
            SetTextColor(self.dc, colorref(color));
            DrawTextW(self.dc, t.as_ptr(), -1, &mut r, flags | DT_NOPREFIX);
        }
    }

    pub fn clickable(&mut self, area: Area, action: Action) -> bool {
        let hovered = self.hover.as_ref() == Some(&action);
        self.hits.push((area, action));
        hovered
    }

    /// Botón. `primary` va relleno con el color de acento.
    pub fn button(&mut self, area: Area, label: &str, primary: bool, action: Option<Action>) {
        let enabled = action.is_some();
        let hover = action.is_some_and(|a| self.clickable(area, a));
        let (bg, fg) = match (enabled, primary, hover) {
            (false, _, _) => (RAISED, MUTED),
            (true, true, false) => (ACCENT, 0xFFFFFF),
            (true, true, true) => (0x9285FF, 0xFFFFFF),
            (true, false, false) => (RAISED, TEXT),
            (true, false, true) => (0x333A50, TEXT),
        };
        self.rect(area, 9, bg);
        self.text(self.fonts.bold, fg, area, CENTER, label);
    }

    /// Interruptor de 40×22.
    pub fn toggle(&mut self, x: i32, y: i32, on: bool, action: Option<Action>) {
        let enabled = action.is_some();
        let hover = action.is_some_and(|a| self.clickable((x - 4, y - 4, 48, 30), a));
        let track = match (on, enabled) {
            (true, true) => {
                if hover {
                    0x9285FF
                } else {
                    ACCENT
                }
            }
            (true, false) => 0x4A4580,
            (false, _) => {
                if hover {
                    0x3A4158
                } else {
                    LINE
                }
            }
        };
        self.rect((x, y, 40, 22), 11, track);
        let knob = if on { x + 21 } else { x + 3 };
        self.dot(knob, y + 3, 16, if enabled { 0xFFFFFF } else { MUTED });
    }
}

/// Arranca GDI+; vive lo mismo que el programa.
pub fn init() {
    unsafe {
        let mut input: GdiplusStartupInput = zeroed();
        input.GdiplusVersion = 1;
        input.SuppressExternalCodecs = 1;
        let mut token = 0;
        GdiplusStartup(&mut token, &input, null_mut());
    }
}
