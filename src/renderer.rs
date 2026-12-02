//! Direct2D / DirectWrite renderer — hand-rolled COM vtables.
//!
//! windows-sys 0.59 does not expose usable Direct2D/DirectWrite COM
//! interface methods (the supplied prompt code dereferenced vtbl
//! structs that do not exist in windows-sys), so — following the
//! working pattern in PromptForge v2's platform crate — the handful
//! of interfaces needed here are called by vtable index against the
//! SDK headers (d2d1.h / dwrite.h), with all pointers as *mut c_void.
//!
//! Vtable indices — counted directly from the SDK headers
//! (mingw-w64 `d2d1.h`, `typedef struct ID2D1RenderTargetVtbl`, and
//! `dwrite.h`). IUnknown is always 0 = QueryInterface, 1 = AddRef,
//! 2 = Release; ID2D1Resource adds 3 = GetFactory.
//!
//! ID2D1RenderTarget: 4 = CreateBitmap, 5 = CreateBitmapFromWicBitmap,
//! 6 = CreateSharedBitmap, 7 = CreateBitmapBrush,
//! 8 = CreateSolidColorBrush, 9 = CreateGradientStopCollection,
//! 10 = CreateLinearGradientBrush, 11 = CreateRadialGradientBrush,
//! 12 = CreateCompatibleRenderTarget, 13 = CreateLayer, 14 = CreateMesh,
//! 15 = DrawLine, 16 = DrawRectangle, 17 = FillRectangle,
//! 18 = DrawRoundedRectangle, 19 = FillRoundedRectangle,
//! 20 = DrawEllipse, 21 = FillEllipse, 22 = DrawGeometry,
//! 23 = FillGeometry, 24 = FillMesh, 25 = FillOpacityMask,
//! 26 = DrawBitmap, 27 = DrawText, 28 = DrawTextLayout,
//! 29 = DrawGlyphRun, 30 = SetTransform, 31 = GetTransform,
//! 32 = SetAntialiasMode, 33 = GetAntialiasMode,
//! 34 = SetTextAntialiasMode, 35 = GetTextAntialiasMode,
//! 36 = SetTextRenderingParams, 37 = GetTextRenderingParams,
//! 38 = SetTags, 39 = GetTags, 40 = PushLayer, 41 = PopLayer, 42 = Flush,
//! 43 = SaveDrawingState, 44 = RestoreDrawingState,
//! 45 = PushAxisAlignedClip, 46 = PopAxisAlignedClip, 47 = Clear,
//! 48 = BeginDraw, 49 = EndDraw, 50 = GetPixelFormat, 51 = SetDpi,
//! 52 = GetDpi, 53 = GetSize, 54 = GetPixelSize,
//! 55 = GetMaximumBitmapSize, 56 = IsSupported.
//! ID2D1HwndRenderTarget adds 57 = CheckWindowState, 58 = Resize,
//! 59 = GetHwnd.
//! ID2D1Factory 14 = CreateHwndRenderTarget.
//! IDWriteFactory 15 = CreateTextFormat.
//! IDWriteTextFormat 3 = SetTextAlignment.
//!
//! The trap both earlier maps missed: PushAxisAlignedClip (45) and
//! PopAxisAlignedClip (46) sit between RestoreDrawingState and Clear.
//! v0.1.1 used Clear 45 / BeginDraw 46 / EndDraw 47 — EndDraw was really
//! Clear, so the popup painted solid black. v0.1.2/v0.1.3 "corrected" to
//! DrawText 28 / Clear 46 / BeginDraw 47 / EndDraw 48 — DrawText was
//! really DrawTextLayout fed a string pointer, so v0.1.3 crashed with an
//! access violation at the first frame. Fixed in v0.1.4 with the map
//! above (DrawText 27, Clear 47, BeginDraw 48, EndDraw 49).
//!
//! Resize is done by recreating the render target, so no
//! ID2D1HwndRenderTarget-specific slot is needed. Clipping is done
//! by skipping bubbles outside the chat area, so no clip slot is
//! needed either.

use crate::client::ChatMessage;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::ValidateRect;
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const IID_ID2D1_FACTORY: Guid = Guid {
    data1: 0x0615_2247,
    data2: 0x6f50,
    data3: 0x465a,
    data4: [0x92, 0x45, 0x11, 0x8b, 0xfd, 0x3b, 0x60, 0x07],
};
const IID_IDWRITE_FACTORY: Guid = Guid {
    data1: 0xb859_ee5a,
    data2: 0xd838,
    data3: 0x4b5b,
    data4: [0xa2, 0xe8, 0x1a, 0xdc, 0x7d, 0x93, 0xdb, 0x48],
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ColorF {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point2F {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RoundedRect {
    rect: RectF,
    radius_x: f32,
    radius_y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SizeU {
    width: u32,
    height: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PixelFormat {
    format: u32,
    alpha_mode: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RenderTargetProps {
    ty: u32,
    pixel_format: PixelFormat,
    dpi_x: f32,
    dpi_y: f32,
    usage: u32,
    min_level: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HwndRenderTargetProps {
    hwnd: isize,
    pixel_size: SizeU,
    present_options: u32,
}

const DXGI_FORMAT_B8G8R8A8_UNORM: u32 = 87;
const D2D1_ALPHA_MODE_IGNORE: u32 = 0;

#[link(name = "d2d1")]
extern "system" {
    fn D2D1CreateFactory(
        factory_type: u32,
        riid: &Guid,
        options: *const c_void,
        factory: *mut *mut c_void,
    ) -> i32;
}

#[link(name = "dwrite")]
extern "system" {
    fn DWriteCreateFactory(factory_type: u32, riid: &Guid, factory: *mut *mut c_void) -> i32;
}

unsafe fn slot<F>(obj: *mut c_void, idx: usize) -> F {
    let vtbl = *(obj as *const *const *const c_void);
    std::mem::transmute_copy(&*vtbl.add(idx))
}

unsafe fn release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = slot(obj, 2);
        f(obj);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UiHitBoxes {
    pub collapse_btn: RectF,
    pub input_box: RectF,
    pub send_btn: RectF,
    pub chat_area: RectF,
}

/// v0.1.7 pointer-feedback hover targets (stored in AppState as u8).
pub const HOVER_NONE: u8 = 0;
pub const HOVER_COLLAPSE: u8 = 1;
pub const HOVER_INPUT: u8 = 2;
pub const HOVER_SEND: u8 = 3;

/// v0.1.7 pointer/caret feedback passed into `paint`: which element
/// the pointer hovers, whether Send is visually pressed, and the
/// caret blink phase.
#[derive(Debug, Clone, Copy, Default)]
pub struct UiFeedback {
    pub hover: u8,
    pub pressed_send: bool,
    pub caret_on: bool,
}

/// Estimated total height (px) of the rendered chat history: each
/// message costs its bubble height plus the 10 px gap. Pure — used by
/// `paint` for the scroll-to-bottom sentinel and by the WM_MOUSEWHEEL
/// handler to convert the sentinel into an effective scroll offset.
pub fn estimate_content_height(messages: &[ChatMessage]) -> f32 {
    let mut total = 0.0f32;
    for msg in messages {
        let lines = ((msg.content.len() as f32) / 36.0).ceil().max(1.0);
        total += (lines * 20.0 + 18.0).clamp(38.0, 260.0) + 10.0;
    }
    total
}

pub fn compute_hitboxes(width: f32, height: f32) -> UiHitBoxes {
    let pad = 12.0;
    let header_h = 40.0;
    let footer_h = 56.0;
    let send_w = 68.0;
    let gap = 8.0;

    let collapse_btn = RectF {
        left: width - 38.0,
        top: 6.0,
        right: width - 8.0,
        bottom: 34.0,
    };
    let input_bottom = height - pad;
    let input_top = height - footer_h + 6.0;
    let input_box = RectF {
        left: pad,
        top: input_top,
        right: width - pad - send_w - gap,
        bottom: input_bottom,
    };
    let send_btn = RectF {
        left: width - pad - send_w,
        top: input_top,
        right: width - pad,
        bottom: input_bottom,
    };
    let chat_area = RectF {
        left: pad,
        top: header_h + 6.0,
        right: width - pad,
        bottom: height - footer_h - 4.0,
    };
    UiHitBoxes {
        collapse_btn,
        input_box,
        send_btn,
        chat_area,
    }
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> ColorF {
    ColorF {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

pub struct Renderer {
    d2d_factory: *mut c_void,
    dwrite_factory: *mut c_void,
    render_target: *mut c_void,
    fmt_title: *mut c_void,
    fmt_body: *mut c_void,
    fmt_body_right: *mut c_void,
    fmt_btn: *mut c_void,
    fmt_small: *mut c_void,
    /// Set once the first successful EndDraw has been logged, so the
    /// log proves frames present without logging every frame.
    paint_logged: bool,
}

impl Renderer {
    pub fn new(hwnd: HWND) -> Result<Self, String> {
        match Self::build(hwnd) {
            Ok(r) => {
                crate::log::info("renderer created ok");
                Ok(r)
            }
            Err(e) => {
                crate::log::error(&format!("renderer creation failed: {e}"));
                Err(e)
            }
        }
    }

    fn build(hwnd: HWND) -> Result<Self, String> {
        let mut d2d_factory: *mut c_void = null_mut();
        let hr = unsafe {
            D2D1CreateFactory(
                0, // D2D1_FACTORY_TYPE_SINGLE_THREADED
                &IID_ID2D1_FACTORY,
                std::ptr::null(),
                &mut d2d_factory,
            )
        };
        if hr < 0 || d2d_factory.is_null() {
            return Err(format!("D2D1CreateFactory failed: 0x{hr:08X}"));
        }
        let mut dwrite_factory: *mut c_void = null_mut();
        let hr = unsafe { DWriteCreateFactory(0, &IID_IDWRITE_FACTORY, &mut dwrite_factory) };
        if hr < 0 || dwrite_factory.is_null() {
            unsafe { release(d2d_factory) };
            return Err(format!("DWriteCreateFactory failed: 0x{hr:08X}"));
        }
        // DWRITE_TEXT_ALIGNMENT_LEADING = 0, TRAILING = 1
        // weights: SEMI_BOLD = 600, REGULAR = 400, MEDIUM = 500
        let fmt_title = create_format(dwrite_factory, 15.0, 600, 0)?;
        let fmt_body = create_format(dwrite_factory, 13.5, 400, 0)?;
        let fmt_body_right = create_format(dwrite_factory, 13.5, 400, 1)?;
        let fmt_btn = create_format(dwrite_factory, 13.5, 500, 0)?;
        let fmt_small = create_format(dwrite_factory, 11.5, 400, 0)?;
        let mut renderer = Self {
            d2d_factory,
            dwrite_factory,
            render_target: null_mut(),
            fmt_title,
            fmt_body,
            fmt_body_right,
            fmt_btn,
            fmt_small,
            paint_logged: false,
        };
        renderer.ensure_render_target(hwnd)?;
        Ok(renderer)
    }

    fn ensure_render_target(&mut self, hwnd: HWND) -> Result<(), String> {
        if !self.render_target.is_null() {
            return Ok(());
        }
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(hwnd, &mut rc) };
        let w = (rc.right - rc.left).max(1) as u32;
        let h = (rc.bottom - rc.top).max(1) as u32;
        let rt_props = RenderTargetProps {
            ty: 0, // D2D1_RENDER_TARGET_TYPE_HARDWARE (falls back internally)
            pixel_format: PixelFormat {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alpha_mode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpi_x: 0.0,
            dpi_y: 0.0,
            usage: 0,
            min_level: 0,
        };
        let hwnd_props = HwndRenderTargetProps {
            hwnd: hwnd as isize,
            pixel_size: SizeU {
                width: w,
                height: h,
            },
            present_options: 0,
        };
        let mut rt: *mut c_void = null_mut();
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const RenderTargetProps,
                *const HwndRenderTargetProps,
                *mut *mut c_void,
            ) -> i32 = slot(self.d2d_factory, 14);
            f(self.d2d_factory, &rt_props, &hwnd_props, &mut rt)
        };
        if hr < 0 || rt.is_null() {
            let e = format!("CreateHwndRenderTarget failed: 0x{hr:08X}");
            crate::log::error(&format!("render target creation failed: {e}"));
            return Err(e);
        }
        self.render_target = rt;
        crate::log::info(&format!("render target created ({w}x{h})"));
        Ok(())
    }

    /// Recreate-on-resize: avoids relying on the HwndRenderTarget
    /// Resize vtable slot; the next paint rebuilds at the new size.
    pub fn resize(&mut self, _width: u32, _height: u32) {
        if !self.render_target.is_null() {
            unsafe { release(self.render_target) };
            self.render_target = null_mut();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        hwnd: HWND,
        messages: &[ChatMessage],
        input_text: &str,
        sending: bool,
        status_msg: Option<&str>,
        scroll_offset: f32,
        input_focused: bool,
        feedback: UiFeedback,
    ) {
        if let Err(e) = self.ensure_render_target(hwnd) {
            crate::log::error(&format!("paint skipped, no render target: {e}"));
            unsafe { ValidateRect(hwnd, null_mut()) };
            return;
        }
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(hwnd, &mut rc) };
        let width = (rc.right - rc.left).max(1) as f32;
        let height = (rc.bottom - rc.top).max(1) as f32;
        let boxes = compute_hitboxes(width, height);
        let rt = self.render_target;

        let bg_charcoal = rgba(0x18, 0x19, 0x1C, 1.0);
        let bubble_bg = rgba(0x23, 0x25, 0x2B, 1.0);
        let crimson = rgba(0xD9, 0x38, 0x48, 1.0);
        // v0.1.7: brighter crimson for Send hover/pressed feedback.
        let crimson_hot = rgba(0xE8, 0x4A, 0x5C, 1.0);
        let crimson_border = rgba(0x9E, 0x26, 0x34, 1.0);
        let text_bright = rgba(0xEA, 0xEC, 0xEF, 1.0);
        let text_muted = rgba(0x9A, 0xA0, 0xA8, 1.0);
        let divider_col = rgba(0x32, 0x35, 0x3D, 1.0);

        unsafe {
            begin_draw(rt);
            clear(rt, &bg_charcoal);
            let brush_bubble = make_brush(rt, bubble_bg);
            let brush_crimson = make_brush(rt, crimson);
            let brush_crimson_hot = make_brush(rt, crimson_hot);
            let brush_border = make_brush(rt, crimson_border);
            let brush_text = make_brush(rt, text_bright);
            let brush_muted = make_brush(rt, text_muted);
            let brush_divider = make_brush(rt, divider_col);

            // Header
            let title_rect = RectF {
                left: 14.0,
                top: 9.0,
                right: width - 44.0,
                bottom: 34.0,
            };
            draw_text(
                rt,
                "ChatJimmy AI",
                self.fmt_title,
                &title_rect,
                brush_crimson,
            );
            draw_text(
                rt,
                if sending { "..." } else { "^" },
                self.fmt_title,
                &boxes.collapse_btn,
                // v0.1.7: chevron brightens while hovered.
                if feedback.hover == HOVER_COLLAPSE {
                    brush_text
                } else {
                    brush_muted
                },
            );
            draw_line(
                rt,
                Point2F { x: 0.0, y: 40.0 },
                Point2F { x: width, y: 40.0 },
                brush_divider,
            );

            // Chat history (manual clip: skip bubbles fully outside)
            //
            // v0.1.9: the scroll-to-bottom sentinel (>= 1e5) anchors to
            // the bottom ONLY when the content overflows the view.
            // Before, `y` started at `top + 6 - 1e6` and was only
            // re-anchored on overflow, so any conversation that fit the
            // view painted every bubble ~1e6 px above the clip test and
            // the chat area looked blank from the first send onward.
            let mut y = boxes.chat_area.top + 6.0;
            if scroll_offset >= 1e5 {
                let total = estimate_content_height(messages);
                let view_h = boxes.chat_area.bottom - boxes.chat_area.top - 12.0;
                if total > view_h {
                    y = boxes.chat_area.bottom - 6.0 - total;
                }
            } else {
                y -= scroll_offset;
            }
            for msg in messages {
                let is_user = msg.role == "user";
                let lines = ((msg.content.len() as f32) / 36.0).ceil().max(1.0);
                let bubble_h = (lines * 20.0 + 18.0).clamp(38.0, 260.0);
                let bubble_w = (boxes.chat_area.right - boxes.chat_area.left) * 0.84;
                let rect = if is_user {
                    RectF {
                        left: boxes.chat_area.right - bubble_w,
                        top: y,
                        right: boxes.chat_area.right,
                        bottom: y + bubble_h,
                    }
                } else {
                    RectF {
                        left: boxes.chat_area.left,
                        top: y,
                        right: boxes.chat_area.left + bubble_w,
                        bottom: y + bubble_h,
                    }
                };
                if rect.bottom >= boxes.chat_area.top && rect.top <= boxes.chat_area.bottom {
                    let rrect = RoundedRect {
                        rect,
                        radius_x: 10.0,
                        radius_y: 10.0,
                    };
                    fill_rounded(rt, &rrect, brush_bubble);
                    draw_rounded(rt, &rrect, brush_border);
                    let inner = RectF {
                        left: rect.left + 12.0,
                        top: rect.top + 8.0,
                        right: rect.right - 12.0,
                        bottom: rect.bottom - 8.0,
                    };
                    let fmt = if is_user {
                        self.fmt_body_right
                    } else {
                        self.fmt_body
                    };
                    draw_text(rt, &msg.content, fmt, &inner, brush_text);
                }
                y += bubble_h + 10.0;
            }
            if messages.is_empty() {
                let hint = RectF {
                    left: boxes.chat_area.left + 4.0,
                    top: boxes.chat_area.top + 10.0,
                    right: boxes.chat_area.right - 4.0,
                    bottom: boxes.chat_area.top + 34.0,
                };
                draw_text(
                    rt,
                    "Ask Jimmy anything...",
                    self.fmt_small,
                    &hint,
                    brush_muted,
                );
            }
            if let Some(err) = status_msg {
                let err_rect = RectF {
                    left: boxes.chat_area.left,
                    top: boxes.chat_area.bottom - 26.0,
                    right: boxes.chat_area.right,
                    bottom: boxes.chat_area.bottom - 4.0,
                };
                draw_text(rt, err, self.fmt_small, &err_rect, brush_crimson);
            }

            // Footer divider
            let footer_y = height - 56.0;
            draw_line(
                rt,
                Point2F {
                    x: 0.0,
                    y: footer_y,
                },
                Point2F {
                    x: width,
                    y: footer_y,
                },
                brush_divider,
            );

            // Input box
            let input_rrect = RoundedRect {
                rect: boxes.input_box,
                radius_x: 8.0,
                radius_y: 8.0,
            };
            fill_rounded(rt, &input_rrect, brush_bubble);
            draw_rounded(
                rt,
                &input_rrect,
                // v0.1.7: focused crimson stays strongest; hover alone
                // brightens the border to the text color.
                if input_focused {
                    brush_crimson
                } else if feedback.hover == HOVER_INPUT {
                    brush_text
                } else {
                    brush_border
                },
            );
            let input_inner = RectF {
                left: boxes.input_box.left + 10.0,
                top: boxes.input_box.top + 8.0,
                right: boxes.input_box.right - 10.0,
                bottom: boxes.input_box.bottom - 6.0,
            };
            if input_text.is_empty() {
                if input_focused {
                    // v0.1.6: visible caret in the empty focused state,
                    // so clicking into the box has visible feedback (in
                    // v0.1.5 the click set an already-true flag and the
                    // empty state drew nothing new). Placeholder shifts
                    // right to make room for the caret.
                    // v0.1.7: the caret blinks (TIMER_CARET phase).
                    if feedback.caret_on {
                        draw_text(rt, "|", self.fmt_btn, &input_inner, brush_text);
                    }
                    let placeholder_rect = RectF {
                        left: input_inner.left + 9.0,
                        top: input_inner.top,
                        right: input_inner.right,
                        bottom: input_inner.bottom,
                    };
                    draw_text(
                        rt,
                        "Type a message...",
                        self.fmt_btn,
                        &placeholder_rect,
                        brush_muted,
                    );
                } else {
                    draw_text(
                        rt,
                        "Type a message...",
                        self.fmt_btn,
                        &input_inner,
                        brush_muted,
                    );
                }
            } else {
                let display = if input_focused && feedback.caret_on {
                    format!("{input_text}|")
                } else {
                    input_text.to_string()
                };
                draw_text(rt, &display, self.fmt_btn, &input_inner, brush_text);
            }

            // Send button
            let send_rrect = RoundedRect {
                rect: boxes.send_btn,
                radius_x: 8.0,
                radius_y: 8.0,
            };
            // v0.1.7: brighter fill while hovered or pressed.
            fill_rounded(
                rt,
                &send_rrect,
                if feedback.pressed_send || feedback.hover == HOVER_SEND {
                    brush_crimson_hot
                } else {
                    brush_crimson
                },
            );
            let send_text_rect = RectF {
                left: boxes.send_btn.left + 16.0,
                top: boxes.send_btn.top + 8.0,
                right: boxes.send_btn.right - 8.0,
                bottom: boxes.send_btn.bottom - 6.0,
            };
            draw_text(
                rt,
                if sending { "..." } else { "Send" },
                self.fmt_btn,
                &send_text_rect,
                brush_text,
            );

            release(brush_bubble);
            release(brush_crimson);
            release(brush_crimson_hot);
            release(brush_border);
            release(brush_text);
            release(brush_muted);
            release(brush_divider);

            let hr = end_draw(rt);
            if hr < 0 {
                crate::log::error(&format!("EndDraw failed: 0x{hr:08X}"));
                release(self.render_target);
                self.render_target = null_mut();
            } else if !self.paint_logged {
                self.paint_logged = true;
                crate::log::info(&format!("first paint presented ok (EndDraw hr=0x{hr:08X})"));
            }
        }
        unsafe { ValidateRect(hwnd, null_mut()) };
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            release(self.fmt_title);
            release(self.fmt_body);
            release(self.fmt_body_right);
            release(self.fmt_btn);
            release(self.fmt_small);
            release(self.render_target);
            release(self.dwrite_factory);
            release(self.d2d_factory);
        }
    }
}

// SAFETY: Renderer is only used on the UI thread.
unsafe impl Send for Renderer {}
unsafe impl Sync for Renderer {}

fn create_format(
    factory: *mut c_void,
    size: f32,
    weight: u32,
    align: u32,
) -> Result<*mut c_void, String> {
    let family: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
    let locale: Vec<u16> = "en-us\0".encode_utf16().collect();
    let mut fmt: *mut c_void = null_mut();
    let hr = unsafe {
        let f: unsafe extern "system" fn(
            *mut c_void,
            *const u16,
            *mut c_void,
            u32,
            u32,
            u32,
            f32,
            *const u16,
            *mut *mut c_void,
        ) -> i32 = slot(factory, 15);
        f(
            factory,
            family.as_ptr(),
            null_mut(),
            weight,
            0, // DWRITE_FONT_STYLE_NORMAL
            5, // DWRITE_FONT_STRETCH_NORMAL
            size,
            locale.as_ptr(),
            &mut fmt,
        )
    };
    if hr < 0 || fmt.is_null() {
        return Err(format!("CreateTextFormat failed: 0x{hr:08X}"));
    }
    unsafe {
        let set_align: unsafe extern "system" fn(*mut c_void, u32) -> i32 = slot(fmt, 3);
        let _ = set_align(fmt, align);
    }
    Ok(fmt)
}

unsafe fn make_brush(rt: *mut c_void, color: ColorF) -> *mut c_void {
    let mut brush: *mut c_void = null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const ColorF,
        *const c_void,
        *mut *mut c_void,
    ) -> i32 = slot(rt, 8);
    let hr = f(rt, &color, std::ptr::null(), &mut brush);
    if hr < 0 {
        null_mut()
    } else {
        brush
    }
}

unsafe fn begin_draw(rt: *mut c_void) {
    let f: unsafe extern "system" fn(*mut c_void) = slot(rt, 48);
    f(rt);
}

unsafe fn end_draw(rt: *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut u64, *mut u64) -> i32 = slot(rt, 49);
    f(rt, null_mut(), null_mut())
}

unsafe fn clear(rt: *mut c_void, color: &ColorF) {
    let f: unsafe extern "system" fn(*mut c_void, *const ColorF) = slot(rt, 47);
    f(rt, color);
}

unsafe fn draw_line(rt: *mut c_void, a: Point2F, b: Point2F, brush: *mut c_void) {
    if brush.is_null() {
        return;
    }
    let f: unsafe extern "system" fn(*mut c_void, Point2F, Point2F, *mut c_void, f32, *mut c_void) =
        slot(rt, 15);
    f(rt, a, b, brush, 1.0, null_mut());
}

unsafe fn fill_rounded(rt: *mut c_void, rrect: &RoundedRect, brush: *mut c_void) {
    if brush.is_null() {
        return;
    }
    let f: unsafe extern "system" fn(*mut c_void, *const RoundedRect, *mut c_void) = slot(rt, 19);
    f(rt, rrect, brush);
}

unsafe fn draw_rounded(rt: *mut c_void, rrect: &RoundedRect, brush: *mut c_void) {
    if brush.is_null() {
        return;
    }
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const RoundedRect,
        *mut c_void,
        f32,
        *mut c_void,
    ) = slot(rt, 18);
    f(rt, rrect, brush, 1.0, null_mut());
}

unsafe fn draw_text(
    rt: *mut c_void,
    text: &str,
    fmt: *mut c_void,
    rect: &RectF,
    brush: *mut c_void,
) {
    if brush.is_null() || fmt.is_null() || text.is_empty() {
        return;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        u32,
        *mut c_void,
        *const RectF,
        *mut c_void,
        u32,
        u32,
    ) = slot(rt, 27);
    f(rt, wide.as_ptr(), wide.len() as u32, fmt, rect, brush, 0, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(content: &str) -> ChatMessage {
        ChatMessage {
            role: "user".to_string(),
            content: content.to_string(),
        }
    }

    #[test]
    fn estimate_content_height_empty_is_zero() {
        assert_eq!(estimate_content_height(&[]), 0.0);
    }

    #[test]
    fn estimate_content_height_one_short_message_is_48() {
        // One line: (1 * 20 + 18).clamp(38, 260) = 38, plus 10 gap.
        assert_eq!(estimate_content_height(&[msg("Hello")]), 48.0);
    }
}
