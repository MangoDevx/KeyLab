//! An HSV colour wheel: angle picks the hue, distance from the centre picks saturation.
//! Values use QMK's 0–255 scale so they go to the keyboard unchanged.

use std::cell::Cell;
use std::f32::consts::TAU;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

/// Rendered wheel size in logical pixels.
const SIZE: f32 = 232.0;
/// Bitmap resolution (2× for sharp edges on HiDPI screens).
const PIXELS: u32 = 464;

pub enum ColorWheelEvent {
    /// The user is dragging; send a live preview.
    Change { h: u8, s: u8 },
    /// The user let go; commit the colour.
    Release { h: u8, s: u8 },
}

pub struct ColorWheel {
    pub h: u8,
    pub s: u8,
    /// Brightness, only used to tint the marker.
    pub v: u8,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    dragging: bool,
}

impl EventEmitter<ColorWheelEvent> for ColorWheel {}

impl ColorWheel {
    pub fn new(h: u8, s: u8, v: u8) -> Self {
        Self {
            h,
            s,
            v,
            bounds: Rc::default(),
            dragging: false,
        }
    }

    /// Updates the marker without emitting events (for changes made elsewhere).
    pub fn set(&mut self, h: u8, s: u8, cx: &mut Context<Self>) {
        if (self.h, self.s) != (h, s) {
            self.h = h;
            self.s = s;
            cx.notify();
        }
    }

    pub fn set_value(&mut self, v: u8, cx: &mut Context<Self>) {
        if self.v != v {
            self.v = v;
            cx.notify();
        }
    }

    fn pick(&mut self, position: Point<Pixels>, release: bool, cx: &mut Context<Self>) {
        let b = self.bounds.get();
        let r = f32::from(b.size.width) / 2.0;
        if r <= 0.0 {
            return;
        }
        let dx = f32::from(position.x - b.origin.x) - r;
        let dy = f32::from(position.y - b.origin.y) - r;
        let angle = (-dy).atan2(dx).rem_euclid(TAU);
        let h = (angle / TAU * 255.0).round() as u8;
        let s = ((dx * dx + dy * dy).sqrt() / r).min(1.0);
        let s = (s * 255.0).round() as u8;
        self.h = h;
        self.s = s;
        cx.emit(if release {
            ColorWheelEvent::Release { h, s }
        } else {
            ColorWheelEvent::Change { h, s }
        });
        cx.notify();
    }
}

/// The wheel bitmap, built once.
fn wheel_image() -> Arc<RenderImage> {
    static IMAGE: OnceLock<Arc<RenderImage>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let n = PIXELS;
            let r = n as f32 / 2.0;
            let mut buf = image::RgbaImage::new(n, n);
            for (x, y, px) in buf.enumerate_pixels_mut() {
                let dx = x as f32 + 0.5 - r;
                let dy = y as f32 + 0.5 - r;
                let d = (dx * dx + dy * dy).sqrt();
                // One pixel of anti-aliasing at the rim.
                let alpha = (r - d).clamp(0.0, 1.0);
                if alpha == 0.0 {
                    continue;
                }
                let hue = (-dy).atan2(dx).rem_euclid(TAU) / TAU;
                let sat = (d / r).min(1.0);
                let (red, green, blue) = hsv_to_rgb(hue, sat, 1.0);
                // GPUI expects BGRA.
                *px = image::Rgba([blue, green, red, (alpha * 255.0) as u8]);
            }
            Arc::new(RenderImage::new(vec![image::Frame::new(buf)]))
        })
        .clone()
}

/// HSV (each 0–1) to 8-bit RGB.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    (
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    )
}

/// `#RRGGBB` for a QMK HSV colour.
pub fn hex(h: u8, s: u8, v: u8) -> String {
    let (r, g, b) = hsv_to_rgb(h as f32 / 255.0, s as f32 / 255.0, v as f32 / 255.0);
    format!("#{r:02X}{g:02X}{b:02X}")
}

impl Render for ColorWheel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let angle = self.h as f32 / 255.0 * TAU;
        let dist = self.s as f32 / 255.0 * SIZE / 2.0;
        let (mx, my) = (
            SIZE / 2.0 + dist * angle.cos(),
            SIZE / 2.0 - dist * angle.sin(),
        );
        let marker = super::keyboard::qmk_hsv(self.h, self.s, self.v.max(60));
        let bounds = self.bounds.clone();
        div()
            .id("color-wheel")
            .relative()
            .size(px(SIZE))
            .flex_shrink_0()
            .rounded_full()
            .cursor_crosshair()
            .shadow_lg()
            .child(img(ImageSource::Render(wheel_image())).size_full())
            .child(
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .left(px(mx - 9.0))
                    .top(px(my - 9.0))
                    .size(px(18.))
                    .rounded_full()
                    .border_2()
                    .border_color(gpui_kit::white())
                    .bg(marker)
                    .shadow_md(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.dragging = true;
                    this.pick(ev.position, false, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.dragging && ev.pressed_button == Some(MouseButton::Left) {
                    this.pick(ev.position, false, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _, cx| {
                    if this.dragging {
                        this.dragging = false;
                        this.pick(ev.position, true, cx);
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.dragging {
                        this.dragging = false;
                        let (h, s) = (this.h, this.s);
                        cx.emit(ColorWheelEvent::Release { h, s });
                    }
                }),
            )
            .border_1()
            .border_color(theme.border)
    }
}

#[cfg(test)]
mod tests {
    use super::hex;

    #[test]
    fn hex_formats_rgb() {
        assert_eq!(hex(0, 255, 255), "#FF0000");
        assert_eq!(hex(0, 0, 255), "#FFFFFF");
    }
}
