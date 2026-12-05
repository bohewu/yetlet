//! Each mount owns one tracker and its click listener.
#![cfg(target_arch = "wasm32")]

use wasm_bindgen::{JsCast, closure::Closure, prelude::*};
use web_sys::{Element, HtmlButtonElement};
use yetlet_browser::{Element as ViewElement, View, dom};

#[wasm_bindgen]
pub struct Tracker {
    button: HtmlButtonElement,
    click: Closure<dyn FnMut()>,
}

#[wasm_bindgen]
impl Tracker {
    /// Consume this handle and detach the listener before the owner clears the target.
    pub fn dispose(self) {}
}

impl Drop for Tracker {
    fn drop(&mut self) {
        let _ = self
            .button
            .remove_event_listener_with_callback("click", self.click.as_ref().unchecked_ref());
    }
}

#[wasm_bindgen]
pub fn mount(target: Element, count: u32) -> Result<Tracker, JsValue> {
    if count > 12 {
        return Err(JsValue::from_str("Count exceeds the inventory size"));
    }
    let progress = |reviewed| format!("{reviewed} of {count} reviewed");
    let view = ViewElement::new("div")
        .child(
            ViewElement::new("p")
                .attribute("role", "status")
                .child(View::text(progress(0))),
        )
        .child(
            ViewElement::new("button")
                .attribute("type", "button")
                .child(View::text("Mark one reviewed")),
        )
        .into();
    dom::mount(&target, &view)?;
    let status = target.query_selector("p")?.ok_or("Missing progress")?;
    let button: HtmlButtonElement = target
        .query_selector("button")?
        .ok_or("Missing review button")?
        .dyn_into()?;
    button.set_disabled(count == 0);
    let control = button.clone();
    let mut reviewed = 0;
    let click = Closure::new(move || {
        if reviewed < count {
            reviewed += 1;
            status.set_text_content(Some(&format!("{reviewed} of {count} reviewed")));
            control.set_disabled(reviewed == count);
        }
    });
    button.add_event_listener_with_callback("click", click.as_ref().unchecked_ref())?;
    Ok(Tracker { button, click })
}
