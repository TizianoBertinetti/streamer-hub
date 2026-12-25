//! Imágenes de la ventana: emotes, insignias, portadas, miniaturas y la foto de perfil.
//!
//! Las de internet se piden al hilo de red y se decodifican una sola vez; mientras tanto se dibuja lo
//! que haya en su lugar (un nombre, un sello).

use crate::settings_page::NetCommand;
use base64::Engine as _;
use creamui_core::layout::Style;
use creamui_core::{BoxedWidget, Styled as _};
use creamui_image::{Image, ImageData, ImageFit};
use creamui_reactive::Signal;
use creamui_widgets::layout::fixed;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

/// Al llegar a esta cantidad se vacía el caché: lo que siga en pantalla se vuelve a pedir.
const MAX_CACHED: usize = 800;
const RETRY: Duration = Duration::from_secs(60);
/// Cada cuánto se mira si un archivo de la compu cambió: la ventana puede redibujarse muchas veces por segundo.
const CHECK_FILE: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub struct Images {
    cache: Rc<RefCell<HashMap<String, Option<ImageData>>>>,
    asked: Rc<RefCell<HashSet<String>>>,
    /// Las que no se pudieron bajar, y cuándo: se vuelven a pedir al rato.
    failed: Rc<RefCell<HashMap<String, Instant>>>,
    /// Con qué nombre quedó guardado cada archivo, y cuándo se miró por última vez.
    files: Rc<RefCell<HashMap<PathBuf, (Instant, String)>>>,
    net: UnboundedSender<NetCommand>,
    version: Signal<u64>,
}

impl Images {
    pub fn new(net: UnboundedSender<NetCommand>) -> Self {
        Images { cache: Rc::default(), asked: Rc::default(), failed: Rc::default(), files: Rc::default(), net, version: Signal::new(0) }
    }

    fn store(&self, key: String, data: Option<ImageData>) -> Option<ImageData> {
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= MAX_CACHED {
            cache.clear();
            self.asked.borrow_mut().clear();
            self.failed.borrow_mut().clear();
            self.files.borrow_mut().clear();
        }
        cache.insert(key, data.clone());
        data
    }

    fn cached(&self, key: &str) -> Option<Option<ImageData>> {
        self.cache.borrow().get(key).cloned()
    }

    /// Una imagen de internet: la primera vez la pide y devuelve `None` hasta que llega.
    pub fn url(&self, url: &str) -> Option<ImageData> {
        let _ = self.version.get();
        let retry = self.failed.borrow().get(url).is_some_and(|at| at.elapsed() >= RETRY);
        if let Some(found) = self.cached(url).filter(|_| !retry) {
            return found;
        }
        if url.starts_with("https://") && self.asked.borrow_mut().insert(url.to_string()) {
            let _ = self.net.send(NetCommand::FetchImage(url.to_string()));
        }
        None
    }

    /// Llegó una imagen pedida (`None`: no se pudo bajar).
    pub fn loaded(&self, url: String, bytes: Option<&[u8]>) {
        self.asked.borrow_mut().remove(&url);
        let data = bytes.and_then(|b| ImageData::from_bytes(b).ok());
        if data.is_some() {
            self.failed.borrow_mut().remove(&url);
        } else {
            self.failed.borrow_mut().insert(url.clone(), Instant::now());
        }
        self.store(url, data);
        self.version.update(|v| *v += 1);
    }

    /// Un archivo de la compu. Si el archivo cambia, se vuelve a leer.
    pub fn file(&self, path: &Path) -> Option<ImageData> {
        let recent = self.files.borrow().get(path).filter(|(at, _)| at.elapsed() < CHECK_FILE).map(|(_, key)| key.clone());
        if let Some(found) = recent.and_then(|key| self.cached(&key)) {
            return found;
        }
        let stamp = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
        let key = format!("{}|{stamp:?}", path.display());
        if let Some(found) = self.cached(&key) {
            self.files.borrow_mut().insert(path.to_path_buf(), (Instant::now(), key));
            return found;
        }
        let data = self.store(key.clone(), ImageData::from_path(path).ok());
        self.files.borrow_mut().insert(path.to_path_buf(), (Instant::now(), key));
        data
    }

    /// Una imagen que ya viene adentro del texto (`data:image/png;base64,...`).
    pub fn inline(&self, key: &str, data_url: &str) -> Option<ImageData> {
        if let Some(found) = self.cached(key) {
            return found;
        }
        let encoded = data_url.split_once("base64,")?.1;
        let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
        self.store(key.to_string(), ImageData::from_bytes(&bytes).ok())
    }
}

/// Dibuja una imagen en un recuadro fijo.
pub fn picture(data: ImageData, width: f32, height: f32, fit: ImageFit) -> BoxedWidget {
    let style = Style { size: fixed(width, height), flex_shrink: 0.0, ..Default::default() };
    Box::new(Image::new(data).fit(fit).layout(style))
}
