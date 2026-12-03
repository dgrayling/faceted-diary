//! Pointer-based drag and drop for reordering lists. It uses pointer events rather than the
//! HTML5 drag API, so it works the same with a mouse and with touch on a phone.
//!
//! Markup contract:
//! - a list's element carries `data-list="<List::key>"`;
//! - its items sit directly inside the first descendant marked `data-items` (or inside the list
//!   element itself, if that element is marked `data-items`), each with `data-item="<id>"`;
//! - the region you can grab (the whole item, or a column's header) carries
//!   `data-drag="<List::key>"` and `data-drag-id="<id>"`.
//!
//! With a mouse, a drag starts once the pointer moves a few pixels, so clicks still work.
//! With touch, it starts after a short press and hold, so swiping still scrolls.
use std::{cell::RefCell, time::Duration};

use leptos::prelude::*;
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::{AddEventListenerOptions, Element, HtmlElement, PointerEvent};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TodoList {
    Quadrant { urgent: bool, important: bool },
    Done,
    Skipped,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum List {
    Notes,
    /// The posts of one topic column.
    Posts(i64),
    /// The topic columns on the board.
    Columns,
    Todos(TodoList),
}

impl List {
    pub fn key(self) -> String {
        match self {
            List::Notes => "notes".into(),
            List::Posts(id) => format!("posts:{id}"),
            List::Columns => "columns".into(),
            List::Todos(TodoList::Quadrant { urgent, important }) => {
                format!("todos:q:{}:{}", urgent as u8, important as u8)
            }
            List::Todos(TodoList::Done) => "todos:done".into(),
            List::Todos(TodoList::Skipped) => "todos:skipped".into(),
        }
    }

    fn parse(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split(':').collect();
        Some(match parts.as_slice() {
            ["notes"] => List::Notes,
            ["columns"] => List::Columns,
            ["posts", id] => List::Posts(id.parse().ok()?),
            ["todos", "done"] => List::Todos(TodoList::Done),
            ["todos", "skipped"] => List::Todos(TodoList::Skipped),
            ["todos", "q", u, i] => List::Todos(TodoList::Quadrant { urgent: *u == "1", important: *i == "1" }),
            _ => return None,
        })
    }

    /// Items can only be dropped into a list of the same group.
    fn group(self) -> u8 {
        match self {
            List::Notes => 0,
            List::Posts(_) => 1,
            List::Columns => 2,
            List::Todos(_) => 3,
        }
    }

    fn horizontal(self) -> bool {
        self == List::Columns
    }
}

/// A finished drag: put item `id` (from list `from`) into list `to`, at `index` among
/// that list's other items.
pub struct Drop {
    pub id: i64,
    pub from: List,
    pub to: List,
    pub index: usize,
}

struct Target {
    list: List,
    el: Element,
    index: usize,
}

struct Active {
    id: i64,
    from: List,
    start_index: usize,
    source: Element,
    ghost: HtmlElement,
    line: HtmlElement,
    /// Pointer offset inside the dragged item.
    dx: f64,
    dy: f64,
    x: f64,
    y: f64,
    target: Option<Target>,
}

type DropHandler = Box<dyn Fn(Drop)>;

/// A press on a draggable region that has not turned into a drag (yet).
struct Pending {
    list: List,
    id: i64,
    handle: Element,
    x: f64,
    y: f64,
    touch: bool,
    timer: Option<TimeoutHandle>,
}

/// Mouse movement (px) before a press becomes a drag.
const MOUSE_SLOP: f64 = 5.0;
/// Finger movement (px) that means "scrolling", cancelling a pending touch drag.
const TOUCH_SLOP: f64 = 10.0;
/// How long to hold a finger still before a touch drag starts.
const HOLD: Duration = Duration::from_millis(300);

/// Things inside an item that keep their own behaviour instead of starting a drag.
const INTERACTIVE: &str = "button, input, textarea, select, a, label, [contenteditable], .menu";

thread_local! {
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
    /// Set when a drag ends, to swallow the click the browser fires after it.
    static SUPPRESS_CLICK: RefCell<bool> = const { RefCell::new(false) };
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
    static ON_DROP: RefCell<Option<DropHandler>> = const { RefCell::new(None) };
}

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn px(el: &HtmlElement, prop: &str, v: f64) {
    let _ = el.style().set_property(prop, &format!("{v}px"));
}

/// Install the window listeners. Call once; `on_drop` runs for every completed move.
pub fn init(on_drop: impl Fn(Drop) + 'static) {
    ON_DROP.with(|d| *d.borrow_mut() = Some(Box::new(on_drop)));
    let _ = window_event_listener(leptos::ev::pointerdown, |ev| pressed(&ev));
    let _ = window_event_listener(leptos::ev::pointermove, |ev| {
        let (x, y) = (ev.client_x() as f64, ev.client_y() as f64);
        if ACTIVE.with(|a| a.borrow().is_some()) {
            ev.prevent_default();
            moved(x, y);
        } else {
            pending_moved(x, y);
        }
    });
    let _ = window_event_listener(leptos::ev::pointerup, |_| {
        clear_pending();
        finish(true)
    });
    let _ = window_event_listener(leptos::ev::pointercancel, |_| {
        clear_pending();
        finish(false)
    });
    // Long-pressing an item on a phone must not open the context menu.
    let _ = window_event_listener(leptos::ev::contextmenu, |ev| {
        let busy = ACTIVE.with(|a| a.borrow().is_some()) || PENDING.with(|p| p.borrow().as_ref().is_some_and(|p| p.touch));
        if busy {
            ev.prevent_default();
        }
    });
    let window = web_sys::window().unwrap();
    // While dragging by touch, stop the page from scrolling under the finger. This needs a
    // non-passive listener, which `window_event_listener` does not give.
    let touchmove = Closure::<dyn Fn(web_sys::Event)>::new(|ev: web_sys::Event| {
        if ACTIVE.with(|a| a.borrow().is_some()) {
            ev.prevent_default();
        }
    });
    let opts = AddEventListenerOptions::new();
    opts.set_passive(false);
    let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
        "touchmove",
        touchmove.as_ref().unchecked_ref(),
        &opts,
    );
    touchmove.forget();
    // Swallow the click that follows a drag (e.g. on a column title, which opens its timeline).
    let click = Closure::<dyn Fn(web_sys::Event)>::new(|ev: web_sys::Event| {
        if SUPPRESS_CLICK.with(|s| s.replace(false)) {
            ev.prevent_default();
            ev.stop_propagation();
        }
    });
    let _ = window.add_event_listener_with_callback_and_bool("click", click.as_ref().unchecked_ref(), true);
    click.forget();
    let _ = window_event_listener(leptos::ev::keydown, |ev| {
        if ev.key() == "Escape" {
            finish(false);
        }
    });
    // Scroll lists and the page while the pointer rests near an edge.
    set_interval(autoscroll, Duration::from_millis(16));
}

/// A press anywhere: remember it if it landed on a draggable region.
fn pressed(ev: &PointerEvent) {
    clear_pending();
    if ev.button() != 0 || !ev.is_primary() || ACTIVE.with(|a| a.borrow().is_some()) {
        return;
    }
    let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else { return };
    if target.closest(INTERACTIVE).ok().flatten().is_some() {
        return;
    }
    let Ok(Some(handle)) = target.closest("[data-drag]") else { return };
    let list = handle.get_attribute("data-drag").and_then(|s| List::parse(&s));
    let id = handle.get_attribute("data-drag-id").and_then(|s| s.parse().ok());
    let (Some(list), Some(id)) = (list, id) else { return };
    let (x, y) = (ev.client_x() as f64, ev.client_y() as f64);
    let touch = ev.pointer_type() == "touch";
    let timer = if touch {
        set_timeout_with_handle(
            || {
                if let Some(p) = PENDING.with(|p| p.borrow_mut().take()) {
                    start(&p.handle, p.list, p.id, p.x, p.y);
                }
            },
            HOLD,
        )
        .ok()
    } else {
        None
    };
    PENDING.with(|p| *p.borrow_mut() = Some(Pending { list, id, handle, x, y, touch, timer }));
}

fn pending_moved(x: f64, y: f64) {
    let Some(p) = PENDING.with(|p| p.borrow_mut().take()) else { return };
    let dist = (x - p.x).hypot(y - p.y);
    if p.touch {
        if dist > TOUCH_SLOP {
            // the finger is scrolling, not holding
            if let Some(t) = p.timer {
                t.clear();
            }
        } else {
            PENDING.with(|s| *s.borrow_mut() = Some(p));
        }
    } else if dist > MOUSE_SLOP {
        start(&p.handle, p.list, p.id, p.x, p.y);
        moved(x, y);
    } else {
        PENDING.with(|s| *s.borrow_mut() = Some(p));
    }
}

fn clear_pending() {
    if let Some(Pending { timer: Some(t), .. }) = PENDING.with(|p| p.borrow_mut().take()) {
        t.clear();
    }
}

/// Begin dragging the `[data-item]` element that contains `handle`, grabbed at (`x`, `y`).
fn start(handle: &Element, from: List, id: i64, x: f64, y: f64) {
    if ACTIVE.with(|a| a.borrow().is_some()) {
        return;
    }
    let Ok(Some(source)) = handle.closest("[data-item]") else { return };
    let doc = document();
    let body = doc.body().unwrap();
    // a mouse press may have begun selecting text
    if let Ok(Some(sel)) = web_sys::window().unwrap().get_selection() {
        let _ = sel.remove_all_ranges();
    }
    let rect = source.get_bounding_client_rect();

    let ghost: HtmlElement = source.clone_node_with_deep(true).unwrap().unchecked_into();
    let _ = ghost.class_list().add_1("drag-ghost");
    let _ = ghost.remove_attribute("data-item");
    let _ = ghost.remove_attribute("data-list");
    let _ = ghost.remove_attribute("data-drag");
    px(&ghost, "width", rect.width());
    px(&ghost, "left", rect.left());
    px(&ghost, "top", rect.top());
    let _ = body.append_child(&ghost);

    let line: HtmlElement = doc.create_element("div").unwrap().unchecked_into();
    line.set_class_name("drop-line");
    let _ = body.append_child(&line);

    let _ = source.class_list().add_1("drag-src");
    let _ = body.class_list().add_1("dragging");

    let start_index = source
        .parent_element()
        .map(|p| items(&p).iter().take_while(|e| !e.is_same_node(Some(&source))).count())
        .unwrap_or(0);
    ACTIVE.with(|a| {
        *a.borrow_mut() = Some(Active {
            id,
            from,
            start_index,
            source,
            ghost,
            line,
            dx: x - rect.left(),
            dy: y - rect.top(),
            x,
            y,
            target: None,
        })
    });
    moved(x, y);
}

fn items(container: &Element) -> Vec<Element> {
    let Ok(list) = container.query_selector_all(":scope > [data-item]") else { return vec![] };
    (0..list.length())
        .filter_map(|i| list.item(i).and_then(|n| n.dyn_into::<Element>().ok()))
        .collect()
}

fn container_of(list_el: &Element) -> Element {
    if list_el.has_attribute("data-items") {
        return list_el.clone();
    }
    list_el
        .query_selector("[data-items]")
        .ok()
        .flatten()
        .unwrap_or_else(|| list_el.clone())
}

fn moved(x: f64, y: f64) {
    ACTIVE.with(|a| {
        let mut a = a.borrow_mut();
        let Some(a) = a.as_mut() else { return };
        a.x = x;
        a.y = y;
        px(&a.ghost, "left", x - a.dx);
        px(&a.ghost, "top", y - a.dy);
        retarget(a);
    });
}

/// Work out which list and position the pointer is over, and draw the drop line there.
fn retarget(a: &mut Active) {
    let doc = document();
    let mut found = None;
    let mut cur = doc
        .element_from_point(a.x as f32, a.y as f32)
        .and_then(|e| e.closest("[data-list]").ok().flatten());
    while let Some(el) = cur {
        if let Some(list) = el.get_attribute("data-list").and_then(|s| List::parse(&s)) {
            if list.group() == a.from.group() {
                found = Some((list, el));
                break;
            }
        }
        cur = el.parent_element().and_then(|p| p.closest("[data-list]").ok().flatten());
    }

    if let Some(t) = &a.target {
        if found.as_ref().is_none_or(|(_, el)| !el.is_same_node(Some(&t.el))) {
            let _ = t.el.class_list().remove_1("drop-target");
        }
    }
    let Some((list, el)) = found else {
        a.target = None;
        let _ = a.line.style().set_property("display", "none");
        return;
    };
    let _ = el.class_list().add_1("drop-target");

    let container = container_of(&el);
    let others: Vec<Element> = items(&container)
        .into_iter()
        .filter(|e| !e.is_same_node(Some(&a.source)))
        .collect();
    let horizontal = list.horizontal();
    let pos = if horizontal { a.x } else { a.y };
    let index = others
        .iter()
        .take_while(|e| {
            let r = e.get_bounding_client_rect();
            let mid = if horizontal { r.left() + r.width() / 2.0 } else { r.top() + r.height() / 2.0 };
            mid < pos
        })
        .count();

    // Draw the line in the gap before item `index` (or after the last item).
    let c = container.get_bounding_client_rect();
    let line = &a.line;
    let _ = line.style().set_property("display", "block");
    if horizontal {
        let (left, top, height) = match (others.get(index), others.last()) {
            (Some(e), _) => {
                let r = e.get_bounding_client_rect();
                (r.left() - 9.0, r.top(), r.height().min(c.height()))
            }
            (None, Some(e)) => {
                let r = e.get_bounding_client_rect();
                (r.right() + 7.0, r.top(), r.height().min(c.height()))
            }
            (None, None) => (c.left() + 4.0, c.top() + 20.0, 200.0),
        };
        px(line, "left", left);
        px(line, "top", top);
        px(line, "width", 3.0);
        px(line, "height", height);
    } else {
        let y = match (others.get(index), others.last()) {
            (Some(e), _) => e.get_bounding_client_rect().top() - 5.0,
            (None, Some(e)) => e.get_bounding_client_rect().bottom() + 3.0,
            (None, None) => c.top() + 4.0,
        };
        // keep the line inside the visible part of a scrolled list
        let y = y.clamp(c.top(), (c.bottom() - 3.0).max(c.top()));
        px(line, "left", c.left());
        px(line, "top", y);
        px(line, "width", c.width());
        px(line, "height", 3.0);
    }
    a.target = Some(Target { list, el, index });
}

fn finish(commit: bool) {
    let Some(a) = ACTIVE.with(|a| a.borrow_mut().take()) else { return };
    SUPPRESS_CLICK.with(|s| *s.borrow_mut() = true);
    // if no click follows (e.g. released over another element), forget about it
    set_timeout(|| SUPPRESS_CLICK.with(|s| *s.borrow_mut() = false), Duration::from_millis(0));
    a.ghost.remove();
    a.line.remove();
    let _ = a.source.class_list().remove_1("drag-src");
    if let Some(body) = document().body() {
        let _ = body.class_list().remove_1("dragging");
    }
    let Some(t) = a.target else { return };
    let _ = t.el.class_list().remove_1("drop-target");
    if !commit || (t.list == a.from && t.index == a.start_index) {
        return;
    }
    let drop = Drop { id: a.id, from: a.from, to: t.list, index: t.index };
    ON_DROP.with(|d| {
        if let Some(f) = d.borrow().as_ref() {
            f(drop)
        }
    });
}

const EDGE: f64 = 48.0;

/// Speed (px per tick) for a pointer at `p` within a span `lo..hi`; negative scrolls back.
fn edge_speed(p: f64, lo: f64, hi: f64) -> f64 {
    let edge = EDGE.min((hi - lo) / 3.0);
    if p < lo + edge {
        -((lo + edge - p) / edge * 18.0).ceil()
    } else if p > hi - edge {
        ((p - (hi - edge)) / edge * 18.0).ceil()
    } else {
        0.0
    }
}

fn scrollable(el: &Element, vertical: bool) -> bool {
    let fits = if vertical {
        el.scroll_height() <= el.client_height() + 1
    } else {
        el.scroll_width() <= el.client_width() + 1
    };
    if fits {
        return false;
    }
    let Ok(Some(style)) = web_sys::window().unwrap().get_computed_style(el) else { return false };
    let o = style
        .get_property_value(if vertical { "overflow-y" } else { "overflow-x" })
        .unwrap_or_default();
    o == "auto" || o == "scroll"
}

fn autoscroll() {
    ACTIVE.with(|a| {
        let mut a = a.borrow_mut();
        let Some(a) = a.as_mut() else { return };
        let (x, y) = (a.x, a.y);
        let mut scrolled = false;
        let mut cur = document().element_from_point(x as f32, y as f32);
        while let Some(el) = cur {
            let r = el.get_bounding_client_rect();
            for vertical in [true, false] {
                if !scrollable(&el, vertical) {
                    continue;
                }
                let s = if vertical { edge_speed(y, r.top(), r.bottom()) } else { edge_speed(x, r.left(), r.right()) };
                if s == 0.0 {
                    continue;
                }
                let before = if vertical { el.scroll_top() } else { el.scroll_left() };
                if vertical {
                    el.set_scroll_top(before + s as i32);
                    scrolled |= el.scroll_top() != before;
                } else {
                    el.set_scroll_left(before + s as i32);
                    scrolled |= el.scroll_left() != before;
                }
            }
            if scrolled {
                break;
            }
            cur = el.parent_element();
        }
        if !scrolled {
            let w = web_sys::window().unwrap();
            let h = w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
            let s = edge_speed(y, 0.0, h);
            if s != 0.0 {
                let before = w.scroll_y().unwrap_or(0.0);
                w.scroll_by_with_x_and_y(0.0, s);
                scrolled = w.scroll_y().unwrap_or(0.0) != before;
            }
        }
        if scrolled {
            retarget(a);
        }
    });
}
