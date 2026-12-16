//! A device in a window of its own, as Apple's Simulator shows each device: `#/float/<id>` (route.rs Float), the
//! screen, its frame and its buttons without the hub around them (PhoneView `float`), the window fitted to them. Opened
//! by the device toolbar's "Detach window" and the More menus' "Open in own window"; several devices can float at once,
//! one window each. The window's toolbar has "Reattach to main window" in the same place.
//!
//! The hub's windows in this browser say which devices float over a BroadcastChannel (same origin only): while a
//! device's window is open, its page in the main window shows a placeholder (route.rs Phone, phone::Floated) and
//! streams nothing, and takes the screen back when that window closes or is sent back. A window that loads asks the
//! others ("who"), so a reload on either side finds the same state again.
//!
//! Messages: `{t: "open" | "closed", id, w}` (window `w` floats that device / no longer does), `{t: "who"}` (the
//! floating windows answer "open"), `{t: "dock", id}` (back into the main window: that device's windows close). `w` is
//! a token each window makes when it loads, so a window that closes as a new one opens for the same device (Show
//! window right after Return, a reload) takes only itself off the list.
use crate::api::{self, Phone};
use crate::hub;
use crate::ui::toast_err;
use dioxus::prelude::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

const CHANNEL: &str = "x86sim-float";

thread_local!(static CHAN: RefCell<Option<web_sys::BroadcastChannel>> = const { RefCell::new(None) });
// the windows this page opened, by device: Reattach closes them itself (a window still loading hears no "dock")
thread_local!(static OPENED: RefCell<Vec<(String, web_sys::Window)>> = const { RefCell::new(vec![]) });

fn post(m: Value) {
    CHAN.with(|c| {
        if let Some(c) = c.borrow().as_ref() {
            let _ = c.post_message(&js_sys::JSON::parse(&m.to_string()).unwrap_or(JsValue::NULL));
        }
    });
}

/// A device's id as the device list has it (a route may name it by its name)
fn canon(phones: &[Phone], x: &str) -> String {
    phones.iter().find(|p| p.id == x || p.name == x).map(|p| p.id.clone()).unwrap_or_else(|| x.to_string())
}

/// The devices that float, as their windows say: (device, window token); the token is empty from the click that opened
/// the window until the window says "open"
pub type Floating = Vec<(String, String)>;

/// The channel and its listener, for the page's lifetime (Root keeps it)
pub struct Listener {
    _on: Closure<dyn Fn(web_sys::MessageEvent)>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        CHAN.with(|c| {
            if let Some(c) = c.borrow_mut().take() {
                c.set_onmessage(None);
                c.close();
            }
        });
    }
}

/// Joins the channel and asks which devices float now (Root, once)
pub fn listen(h: crate::Hub) -> Option<Listener> {
    let chan = web_sys::BroadcastChannel::new(CHANNEL).ok()?;
    let (floating, float_of, phones) = (h.floating, h.float_of, h.phones);
    let on = Closure::<dyn Fn(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        let mut floating = floating;
        let m: Value = js_sys::JSON::stringify(&e.data()).ok().and_then(|s| s.as_string()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
        let id = m["id"].as_str().unwrap_or_default().to_string();
        let w = m["w"].as_str().unwrap_or_default().to_string();
        let mine = float_of.peek().clone();
        match m["t"].as_str().unwrap_or_default() {
            "open" if !id.is_empty() && !w.is_empty() => {
                let list = phones.peek();
                let key = canon(&list, &id);
                // it takes the place of the click that opened it
                floating.write().retain(|(x, t)| *t != w && !(t.is_empty() && canon(&list, x) == key));
                floating.write().push((id, w));
            }
            "closed" if !w.is_empty() => floating.write().retain(|(_, t)| *t != w),
            "who" => {
                if let Some((me, tok)) = mine {
                    post(json!({"t": "open", "id": me, "w": tok}));
                }
            }
            "dock" => {
                let list = phones.peek();
                let key = canon(&list, &id);
                floating.write().retain(|(x, _)| canon(&list, x) != key);
                if mine.is_some_and(|(me, _)| canon(&list, &me) == key) {
                    let _ = api::window().close();
                }
            }
            _ => {}
        }
    });
    chan.set_onmessage(Some(on.as_ref().unchecked_ref()));
    CHAN.with(|c| *c.borrow_mut() = Some(chan));
    post(json!({"t": "who"}));
    Some(Listener { _on: on })
}

/// Whether a device (by id or name) is in a window of its own now
pub fn floats(id: &str) -> bool {
    let h = hub();
    let list = h.phones.read();
    let key = canon(&list, id);
    let on = h.floating.read().iter().any(|(x, _)| canon(&list, x) == key);
    on
}

/// The window's name for a device: opening it again shows the same window
fn window_name(id: &str) -> String {
    format!("x86sim-{id}")
}

/// The window's first inner size (fit_window makes it exact): the screen in a box 820 high (upright) or 960 wide, the
/// tools beside it, the header above
fn window_size(p: &Phone) -> (i32, i32) {
    let (sw, sh) = match p.screen.as_slice() {
        [w, h, ..] if *w > 0.0 && *h > 0.0 => (*w, *h),
        _ => (1206.0, 2622.0),
    };
    let a = sw / sh;
    let (bw, bh) = if a < 1.0 { (820.0 * a, 820.0) } else { (960.0, 960.0 / a) };
    // a paired device's small screen beside it
    let pair = if p.pair.as_ref().is_some_and(|x| x.peer.is_some()) { 240.0 } else { 0.0 };
    // on the wide side: a window too narrow would shrink the screen, and fit_window then the window
    ((bw + 160.0 + pair).round() as i32, (bh + 72.0).round() as i32)
}

/// A device's own window fitted to what its stage shows (the screen in its bezel, the pair, the tools): the window
/// grows or shrinks by the stage's empty room, keeping a margin for the bezel's ring
pub fn fit_window(stage: &web_sys::HtmlElement) {
    const MARGIN: f64 = 14.0;
    let w = api::window();
    let kids = stage.children();
    let (mut l, mut t, mut r, mut b) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for i in 0..kids.length() {
        let Some(k) = kids.item(i) else { continue };
        let rc = k.get_bounding_client_rect();
        // sr-only text is a pixel
        if rc.width() <= 2.0 || rc.height() <= 2.0 {
            continue;
        }
        (l, t, r, b) = (l.min(rc.left()), t.min(rc.top()), r.max(rc.right()), b.max(rc.bottom()));
    }
    let num = |v: Result<JsValue, JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
    let (iw, ih) = (num(w.inner_width()), num(w.inner_height()));
    if r <= l || b <= t || iw <= 0.0 || ih <= 0.0 {
        return;
    }
    let dx = (r - l + 2.0 * MARGIN - stage.client_width() as f64).round() as i32;
    let dy = (b - t + 2.0 * MARGIN - stage.client_height() as f64).round() as i32;
    if dx.abs() > 4 || dy.abs() > 4 {
        let _ = w.resize_by(dx, dy);
    }
}

/// Opens (or shows again) a device's own window; this window's page for it becomes a placeholder
pub fn pop_out(p: &Phone) {
    let (w, h) = window_size(p);
    let url = format!("#/float/{}", api::enc(&p.id));
    match api::window().open_with_url_and_target_and_features(&url, &window_name(&p.id), &format!("popup,width={w},height={h}")) {
        Ok(Some(win)) => {
            let _ = win.focus();
            OPENED.with(|o| {
                let mut o = o.borrow_mut();
                o.retain(|(x, w)| *x != p.id && !w.closed().unwrap_or(true));
                o.push((p.id.clone(), win.clone()));
            });
            let mut f = hub().floating;
            if !f.peek().iter().any(|(x, _)| *x == p.id) {
                f.write().push((p.id.clone(), String::new()));
                // a window closed before its page loaded says nothing: watched until it says "open" (spawn_forever:
                // the button that opened it is gone with the screen)
                let id = p.id.clone();
                dioxus::dioxus_core::spawn_forever(async move {
                    loop {
                        gloo_timers::future::TimeoutFuture::new(500).await;
                        if !f.peek().iter().any(|(x, t)| *x == id && t.is_empty()) {
                            break;
                        }
                        if win.closed().unwrap_or(true) {
                            f.write().retain(|(x, t)| !(*x == id && t.is_empty()));
                            break;
                        }
                    }
                });
            }
        }
        _ => toast_err("The browser blocked the window · allow pop-ups for this page"),
    }
}

/// Back into the main window (the placeholder's button): the device's window closes
pub fn dock(id: &str) {
    let h = hub();
    let list = h.phones.peek().clone();
    let key = canon(&list, id);
    let mut f = h.floating;
    f.write().retain(|(x, _)| canon(&list, x) != key);
    post(json!({"t": "dock", "id": key}));
    OPENED.with(|o| {
        o.borrow_mut().retain(|(x, w)| {
            if canon(&list, x) == key {
                let _ = w.close();
                false
            } else {
                true
            }
        })
    });
}

/// The hub's main windows' name (the Shell names its window so): the device's own window finds the main window by it
pub const MAIN: &str = "x86sim-main";

/// Back into the main window (the device window's button): the main window shows the device again, in front (restored
/// when minimized), or a new one opens on the device's page when it was closed; then this window closes. Opening the
/// device's page in the window named MAIN does both: the browser reuses that window when there is one (a move within
/// the page, no reload) and focuses it, as this click allows. Blocked: this window becomes the device's page.
pub fn return_from_window(id: &str) {
    let h = hub();
    let key = canon(&h.phones.peek(), id);
    post(json!({"t": "dock", "id": key}));
    let w = api::window();
    let loc = w.location();
    let url = format!("{}{}#/phone/{}", loc.pathname().unwrap_or_else(|_| "/".into()), loc.search().unwrap_or_default(), api::enc(&key));
    match w.open_with_url_and_target_and_features(&url, MAIN, "popup,width=1360,height=880") {
        Ok(Some(main)) => {
            let _ = main.focus();
            // after the focus has gone over (a Wayland desktop's activation asks with this window's surface)
            dioxus::dioxus_core::spawn_forever(async move {
                gloo_timers::future::TimeoutFuture::new(300).await;
                let _ = api::window().close();
            });
        }
        _ => crate::go(crate::Route::phone(&key)),
    }
}

/// The device's own window (route.rs Float): says so to the hub's other windows while it shows the device
pub fn use_window(id: String) {
    let h = hub();
    let keep = use_hook(move || {
        let tok = format!("{:x}", (js_sys::Math::random() * 2f64.powi(52)) as u64);
        let mut f = h.float_of;
        f.set(Some((id.clone(), tok.clone())));
        post(json!({"t": "open", "id": id, "w": tok}));
        // closed (or reloaded): the main window takes the screen back
        let gone_msg = json!({"t": "closed", "id": id, "w": tok});
        let gone = Closure::<dyn Fn()>::new(move || post(gone_msg.clone()));
        let _ = api::window().add_event_listener_with_callback("pagehide", gone.as_ref().unchecked_ref());
        Rc::new((json!({"t": "closed", "id": id, "w": tok}), gone))
    });
    use_drop(move || {
        let (msg, gone) = &*keep;
        let _ = api::window().remove_event_listener_with_callback("pagehide", gone.as_ref().unchecked_ref());
        post(msg.clone());
        let mut f = h.float_of;
        if let Ok(mut w) = f.try_write() {
            *w = None;
        };
    });
}
