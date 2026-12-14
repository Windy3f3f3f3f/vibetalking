//! The recording indicator: a small animated pill shown at the place the text will go (the text caret of the
//! focused input, else the input box itself, else the mouse pointer) while Fn is held, then a "transcribing"
//! state until the text is pasted.
//!
//! The window never takes focus and ignores the mouse, so the paste still lands in the app the user was typing in.
//! Its page (`indicator.html`) only draws; the mode comes from the `indicator-mode` event.

use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

const LABEL: &str = "indicator";
/// Size of the pill, in logical points (indicator.html draws to fill it).
const W: f64 = 64.0;
const H: f64 = 26.0;
/// Gap between the caret and the pill.
const CARET_GAP: f64 = 8.0;
/// Offset from the mouse pointer when no input is found.
const POINTER_OFFSET: (f64, f64) = (18.0, 22.0);

/// Build the (hidden) window at startup, so the first Fn press shows it without waiting for the page to load.
pub fn build(app: &AppHandle) -> tauri::Result<()> {
    if app.get_webview_window(LABEL).is_some() {
        return Ok(());
    }
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("indicator.html".into()))
        .title("VibeTalking")
        .inner_size(W, H)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .focused(false)
        .focusable(false)
        .visible(false)
        .build()?;
    let _ = w.set_ignore_cursor_events(true);
    Ok(())
}

/// Fn pressed: place the pill at the input and show the listening animation.
pub fn show_recording(app: &AppHandle) {
    let Some(w) = app.get_webview_window(LABEL) else { return };
    let _ = app.emit_to(LABEL, "indicator-mode", "recording");
    let found = place(app);
    let _ = w.show();
    if !found {
        // Electron / Chromium apps build their accessibility tree only once asked (place() asks); look again shortly.
        let app = app.clone();
        std::thread::spawn(move || {
            for delay in [150, 350] {
                std::thread::sleep(std::time::Duration::from_millis(delay));
                if !is_visible(&app) || place(&app) {
                    break;
                }
            }
        });
    }
}

/// Fn released: keep the pill where it is and switch to the transcribing animation.
pub fn show_processing(app: &AppHandle) {
    if is_visible(app) {
        let _ = app.emit_to(LABEL, "indicator-mode", "processing");
    }
}

pub fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.hide();
    }
}

fn is_visible(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

/// A rectangle in global screen coordinates, logical points, origin at the top-left of the main screen (what macOS
/// accessibility reports, and what `LogicalPosition` means on macOS).
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub enum Anchor {
    /// The text caret (zero width).
    Caret(Rect),
    /// The focused input box, when it has no caret to report.
    Input(Rect),
}

/// Where the pill's top-left corner goes for an anchor, in the same coordinates.
fn pill_origin(anchor: Anchor) -> (f64, f64) {
    match anchor {
        Anchor::Caret(r) => (r.x + r.w + CARET_GAP, r.y + r.h / 2.0 - H / 2.0),
        Anchor::Input(r) => {
            let y = if r.h <= 60.0 { r.y + r.h / 2.0 - H / 2.0 } else { r.y + 8.0 };
            (r.x + r.w - W - 8.0, y)
        }
    }
}

/// Move the window to the input; falls back to the mouse pointer. Returns whether an input was found.
fn place(app: &AppHandle) -> bool {
    let Some(w) = app.get_webview_window(LABEL) else { return false };
    let _ = w.set_size(LogicalSize::new(W, H));
    if let Some(anchor) = locate::focused_input() {
        let (x, y) = pill_origin(anchor);
        let (x, y) = clamp_to_screen(app, x, y);
        let _ = w.set_position(LogicalPosition::new(x, y));
        return true;
    }
    if let Ok(p) = app.cursor_position() {
        let scale = app
            .monitor_from_point(p.x, p.y)
            .ok()
            .flatten()
            .map(|m| m.scale_factor())
            .unwrap_or(1.0);
        let _ = w.set_position(PhysicalPosition::new(
            p.x + POINTER_OFFSET.0 * scale,
            p.y + POINTER_OFFSET.1 * scale,
        ));
    }
    false
}

/// Keep the pill on the screen that holds (x, y): a caret at the right edge puts it on the caret's left.
fn clamp_to_screen(app: &AppHandle, x: f64, y: f64) -> (f64, f64) {
    let Ok(monitors) = app.available_monitors() else { return (x, y) };
    for m in monitors {
        let s = m.scale_factor();
        let (mx, my) = (m.position().x as f64 / s, m.position().y as f64 / s);
        let (mw, mh) = (m.size().width as f64 / s, m.size().height as f64 / s);
        if x >= mx && x < mx + mw && y >= my && y < my + mh {
            let x = if x + W > mx + mw { x - W - 2.0 * CARET_GAP } else { x };
            return (x.clamp(mx, mx + mw - W), y.clamp(my, my + mh - H));
        }
    }
    (x, y)
}

#[cfg(target_os = "macos")]
mod locate {
    //! The focused input's caret through the macOS accessibility API (VibeTalking already holds the Accessibility
    //! permission for its Fn event tap).

    use super::{Anchor, Rect};
    use core_foundation::base::{CFRelease, CFTypeRef, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::string::{CFString, CFStringRef};
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::sync::Mutex;

    type AXUIElementRef = *const c_void;
    type AXError = i32;
    const AX_OK: AXError = 0;
    const AX_CGPOINT: u32 = 1;
    const AX_CGSIZE: u32 = 2;
    const AX_CGRECT: u32 = 3;
    const AX_CFRANGE: u32 = 4;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct CGPoint { x: f64, y: f64 }
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct CGSize { w: f64, h: f64 }
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct CGRect { o: CGPoint, s: CGSize }
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct CFRange { location: isize, length: isize }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXUIElementCreateSystemWide() -> AXUIElementRef;
        fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
        fn AXUIElementCopyAttributeValue(el: AXUIElementRef, attr: CFStringRef, out: *mut CFTypeRef) -> AXError;
        fn AXUIElementCopyParameterizedAttributeValue(
            el: AXUIElementRef,
            attr: CFStringRef,
            param: CFTypeRef,
            out: *mut CFTypeRef,
        ) -> AXError;
        fn AXUIElementSetAttributeValue(el: AXUIElementRef, attr: CFStringRef, value: CFTypeRef) -> AXError;
        fn AXUIElementSetMessagingTimeout(el: AXUIElementRef, seconds: f32) -> AXError;
        fn AXUIElementGetPid(el: AXUIElementRef, pid: *mut i32) -> AXError;
        fn AXValueCreate(kind: u32, value: *const c_void) -> CFTypeRef;
        fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
    }

    /// An owned CF object, released on drop.
    struct Owned(CFTypeRef);
    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) }
            }
        }
    }

    fn attr(el: AXUIElementRef, name: &'static str) -> Option<Owned> {
        let name = CFString::from_static_string(name);
        let mut out: CFTypeRef = std::ptr::null();
        let err = unsafe { AXUIElementCopyAttributeValue(el, name.as_concrete_TypeRef(), &mut out) };
        (err == AX_OK && !out.is_null()).then_some(Owned(out))
    }

    fn value<T: Default>(v: &Owned, kind: u32) -> Option<T> {
        let mut out = T::default();
        unsafe { AXValueGetValue(v.0, kind, &mut out as *mut T as *mut c_void) }.then_some(out)
    }

    /// Bounds of a text range: a usable line box, or None (many apps answer with an empty rect at the origin).
    fn bounds(el: AXUIElementRef, range: CFRange) -> Option<CGRect> {
        let param = Owned(unsafe { AXValueCreate(AX_CFRANGE, &range as *const CFRange as *const c_void) });
        if param.0.is_null() {
            return None;
        }
        let name = CFString::from_static_string("AXBoundsForRange");
        let mut out: CFTypeRef = std::ptr::null();
        let err = unsafe {
            AXUIElementCopyParameterizedAttributeValue(el, name.as_concrete_TypeRef(), param.0, &mut out)
        };
        if err != AX_OK || out.is_null() {
            return None;
        }
        let r: CGRect = value(&Owned(out), AX_CGRECT)?;
        (r.s.h > 0.0 && r.s.h < 200.0 && (r.o.x != 0.0 || r.o.y != 0.0)).then_some(r)
    }

    fn caret(el: AXUIElementRef) -> Option<Rect> {
        let sel: CFRange = value(&attr(el, "AXSelectedTextRange")?, AX_CFRANGE)?;
        let line = |x: f64, r: CGRect| Rect { x, y: r.o.y, w: 0.0, h: r.s.h };
        if let Some(r) = bounds(el, sel) {
            return Some(line(if sel.length > 0 { r.o.x + r.s.w } else { r.o.x }, r));
        }
        // An empty selection often has no bounds: measure the character before the caret, or the one after it.
        if sel.location > 0 {
            if let Some(r) = bounds(el, CFRange { location: sel.location - 1, length: 1 }) {
                return Some(line(r.o.x + r.s.w, r));
            }
        }
        bounds(el, CFRange { location: sel.location, length: 1 }).map(|r| line(r.o.x, r))
    }

    fn frame(el: AXUIElementRef) -> Option<Rect> {
        let p: CGPoint = value(&attr(el, "AXPosition")?, AX_CGPOINT)?;
        let s: CGSize = value(&attr(el, "AXSize")?, AX_CGSIZE)?;
        (s.w > 20.0 && s.h > 10.0).then_some(Rect { x: p.x, y: p.y, w: s.w, h: s.h })
    }

    /// Apps already asked to expose their accessibility tree.
    static ASKED: Mutex<Option<HashSet<i32>>> = Mutex::new(None);

    /// Chromium and Electron apps (Chrome, VS Code, Slack, WeChat's web views…) expose text fields only after an
    /// assistive app sets `AXManualAccessibility`; other apps ignore it.
    fn ask_for_tree(app: AXUIElementRef, pid: i32) {
        let mut asked = ASKED.lock().unwrap();
        if asked.get_or_insert_with(HashSet::new).insert(pid) {
            let name = CFString::from_static_string("AXManualAccessibility");
            unsafe {
                AXUIElementSetAttributeValue(app, name.as_concrete_TypeRef(), CFBoolean::true_value().as_CFTypeRef());
            }
        }
    }

    pub fn focused_input() -> Option<Anchor> {
        let system = Owned(unsafe { AXUIElementCreateSystemWide() });
        unsafe { AXUIElementSetMessagingTimeout(system.0, 0.15) };
        let front = attr(system.0, "AXFocusedApplication")?;
        let mut pid = 0;
        if unsafe { AXUIElementGetPid(front.0, &mut pid) } != AX_OK || pid == std::process::id() as i32 {
            return None;
        }
        let app = Owned(unsafe { AXUIElementCreateApplication(pid) });
        unsafe { AXUIElementSetMessagingTimeout(app.0, 0.15) };
        ask_for_tree(app.0, pid);
        let el = attr(app.0, "AXFocusedUIElement")?;
        if let Some(r) = caret(el.0) {
            return Some(Anchor::Caret(r));
        }
        let r = frame(el.0)?;
        // A focused element as big as a window is a page or a canvas, not an input box: use the pointer instead.
        (r.w < 1200.0 || r.h < 500.0).then_some(Anchor::Input(r))
    }
}

#[cfg(not(target_os = "macos"))]
mod locate {
    /// Not implemented outside macOS yet: the pill follows the mouse pointer.
    pub fn focused_input() -> Option<super::Anchor> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_sits_after_the_caret_centred_on_the_line() {
        let (x, y) = pill_origin(Anchor::Caret(Rect { x: 100.0, y: 50.0, w: 0.0, h: 20.0 }));
        assert_eq!(x, 100.0 + CARET_GAP);
        assert_eq!(y, 60.0 - H / 2.0);
    }

    #[test]
    fn pill_sits_inside_the_right_end_of_an_input_box() {
        let (x, y) = pill_origin(Anchor::Input(Rect { x: 0.0, y: 0.0, w: 400.0, h: 40.0 }));
        assert_eq!(x, 400.0 - W - 8.0);
        assert_eq!(y, 20.0 - H / 2.0);
        // a tall box (a chat composer): top-right corner
        let (_, y) = pill_origin(Anchor::Input(Rect { x: 0.0, y: 0.0, w: 400.0, h: 200.0 }));
        assert_eq!(y, 8.0);
    }
}
