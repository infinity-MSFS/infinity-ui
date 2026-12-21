//! Fetching what the map is drawn from: base-map tiles as bytes, street
//! map and terrain tiles as images. Each arrives in an inbox the frame
//! reads, and marks the globe to be drawn again.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::HtmlImageElement;

use super::basetile::{self, BaseTile};

/// Which raster a tile is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Raster {
    Street,
    Terrain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RasterKey {
    pub raster: Raster,
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

pub enum Arrival {
    /// `None` if it could not be had.
    Base { tx: u16, ty: u16, tile: Option<BaseTile> },
    Image { key: RasterKey, url: String, image: Option<HtmlImageElement> },
}

/// Where fetches deliver.
#[derive(Clone)]
pub struct Inbox {
    arrivals: Rc<RefCell<Vec<Arrival>>>,
    changed: Rc<Cell<bool>>,
}

impl Inbox {
    pub fn new(changed: Rc<Cell<bool>>) -> Self {
        Self {
            arrivals: Rc::default(),
            changed,
        }
    }

    fn deliver(&self, a: Arrival) {
        self.arrivals.borrow_mut().push(a);
        self.changed.set(true);
    }

    pub fn take(&self) -> Vec<Arrival> {
        std::mem::take(&mut *self.arrivals.borrow_mut())
    }

    /// Fetch a base-map tile.
    pub fn base(&self, url: String, tx: u16, ty: u16) {
        let inbox = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let tile = fetch_bytes(&url).await.and_then(|b| basetile::decode(tx, ty, &b));
            inbox.deliver(Arrival::Base { tx, ty, tile });
        });
    }

    /// Load a raster tile as an image.
    pub fn image(&self, url: String, key: RasterKey) {
        let Ok(img) = HtmlImageElement::new() else {
            self.deliver(Arrival::Image { key, url, image: None });
            return;
        };
        img.set_cross_origin(Some("anonymous"));
        let done: Rc<Cell<bool>> = Rc::default();
        let on = |ok: bool| {
            let inbox = self.clone();
            let img = img.clone();
            let url = url.clone();
            let done = done.clone();
            Closure::once_into_js(move || {
                if done.replace(true) {
                    return;
                }
                img.set_onload(None);
                img.set_onerror(None);
                inbox.deliver(Arrival::Image {
                    key,
                    url,
                    image: ok.then_some(img),
                });
            })
        };
        img.set_onload(Some(on(true).unchecked_ref()));
        img.set_onerror(Some(on(false).unchecked_ref()));
        img.set_src(&url);
    }
}

async fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    let window = web_sys::window()?;
    let response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(url)).await.ok()?;
    let response: web_sys::Response = response.dyn_into().ok()?;
    if !response.ok() {
        return None;
    }
    let buffer = wasm_bindgen_futures::JsFuture::from(response.array_buffer().ok()?).await.ok()?;
    Some(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// A raster tile's address from a template with `{z}`, `{x}` and `{y}`.
pub fn tile_url(template: &str, z: u8, x: u32, y: u32) -> String {
    template
        .replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_a_template() {
        assert_eq!(tile_url("http://vmap.localhost/osm/{z}/{x}/{y}", 7, 20, 49), "http://vmap.localhost/osm/7/20/49");
    }
}
