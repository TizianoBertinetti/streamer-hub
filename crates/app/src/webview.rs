//! Muestra los overlays dentro de la ventana con WebView2, el navegador que trae Windows.
//!
//! WebView2 necesita un hilo con su propio bucle de mensajes: corre aparte para no meterse en el de
//! CreamUI y recién arranca la primera vez que se abre una vista previa. Hay un solo panel web: la
//! pantalla que lo quiere pone un [`WebPane::slot`] y, si ninguna lo pide, se esconde.

use crate::theme::pal;
use crate::win;
use creamui_core::layout::{Dimension, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Painter, Rect, Widget};
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use std::cell::{Cell, RefCell};
use std::num::NonZeroIsize;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW, TranslateMessage, MSG, PM_NOREMOVE, WM_APP, WM_USER};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

const WM_ORDER: u32 = WM_APP + 7;
const BLANK: &str = "about:blank";

/// WebView2 no se pudo abrir en esta PC.
static FAILED: AtomicBool = AtomicBool::new(false);

type Bounds = [i32; 4];
type Rgba = (u8, u8, u8, u8);

enum Order {
    Show { url: String, bounds: Bounds, background: Rgba },
    Hide,
}

/// El panel solo abre el marco propio (WebView2 lo carga como `data:`) y el servidor local de la app.
fn allowed(url: &str) -> bool {
    url == BLANK || url.starts_with("data:text/html") || url.starts_with("http://127.0.0.1:")
}

/// El tamaño de la fuente de OBS: 1920×1080, o el que pida la dirección con `#frame=ANCHOxALTO`.
fn frame_size(url: &str) -> (u32, u32) {
    let asked = url.rsplit_once("#frame=").and_then(|(_, size)| size.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    asked.filter(|(w, h): &(u32, u32)| (100..=3840).contains(w) && (100..=2160).contains(h)).unwrap_or((1920, 1080))
}

/// Los overlays se abren en un marco del tamaño de su fuente de OBS y se achican enteros hasta entrar
/// en el panel, así se ven igual que en OBS.
/// Lo que sobra alrededor del marco va del color del panel: transparente, WebView2 lo pinta de negro.
fn framed(url: &str, background: Rgba) -> String {
    let (w, h) = frame_size(url);
    let (r, g, b, _) = background;
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><style>
html,body{{margin:0;height:100%;overflow:hidden;background:rgb({r},{g},{b})}}
iframe{{position:absolute;width:{w}px;height:{h}px;border:0;transform-origin:0 0}}
</style></head><body><iframe src="{url}" allow="autoplay"></iframe><script>
const frame=document.querySelector('iframe');
function fit(){{const k=Math.min(innerWidth/{w},innerHeight/{h});frame.style.transform='scale('+k+')';frame.style.left=(innerWidth-{w}*k)/2+'px';frame.style.top=(innerHeight-{h}*k)/2+'px'}}
addEventListener('resize',fit);fit();
</script></body></html>"#
    )
}

struct Parent(NonZeroIsize);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(self.0));
        // SAFETY: la ventana principal vive mientras dura este hilo.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

fn area(bounds: Bounds) -> wry::Rect {
    wry::Rect { position: PhysicalPosition::new(bounds[0], bounds[1]).into(), size: PhysicalSize::new(bounds[2], bounds[3]).into() }
}

fn build(context: &mut WebContext, url: &str, bounds: Bounds, background: Rgba) -> Result<WebView, String> {
    let handle = win::main_window().and_then(|window| NonZeroIsize::new(window.0 as isize)).ok_or("la ventana todavía no está lista")?;
    WebViewBuilder::new_with_web_context(context)
        .with_html(framed(url, background))
        .with_bounds(area(bounds))
        .with_background_color(background)
        .with_autoplay(true)
        .with_focused(false)
        .with_navigation_handler(|url| allowed(&url))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .build_as_child(&Parent(handle))
        .map_err(|e| e.to_string())
}

struct Browser {
    context: WebContext,
    view: Option<WebView>,
    current: String,
    background: Rgba,
}

impl Browser {
    fn apply(&mut self, order: Order) {
        match order {
            Order::Hide => {
                if let Some(view) = &self.view {
                    let _ = view.set_visible(false);
                    // Sin esto, el overlay escondido seguiría sonando
                    let _ = view.load_url(BLANK);
                }
                self.current.clear();
            }
            Order::Show { url, bounds, background } => {
                if let Some(view) = &self.view {
                    let _ = view.set_background_color(background);
                    let _ = view.set_bounds(area(bounds));
                    if self.current != url {
                        let _ = view.load_html(&framed(&url, background));
                    } else if self.background != background {
                        // Cambió el tema: se repinta el borde sin recargar el overlay
                        let (r, g, b, _) = background;
                        let _ = view.evaluate_script(&format!("document.body.style.background='rgb({r},{g},{b})'"));
                    }
                    let _ = view.set_visible(true);
                } else {
                    match build(&mut self.context, &url, bounds, background) {
                        Ok(view) => self.view = Some(view),
                        Err(e) => {
                            FAILED.store(true, Ordering::Relaxed);
                            tracing::warn!("No se pudo abrir la vista previa: {e}");
                        }
                    }
                }
                self.current = url;
                self.background = background;
            }
        }
    }
}

fn run(orders: Receiver<Order>, ready: Sender<u32>, folder: PathBuf) {
    let mut message = MSG::default();
    // SAFETY: crea la cola de mensajes de este hilo antes de avisar quién es.
    let id = unsafe {
        let _ = PeekMessageW(&raw mut message, None, WM_USER, WM_USER, PM_NOREMOVE);
        GetCurrentThreadId()
    };
    let _ = ready.send(id);
    let mut browser = Browser { context: WebContext::new(Some(folder)), view: None, current: String::new(), background: (0, 0, 0, 0) };
    // SAFETY: es el bucle de mensajes común de un hilo de Windows.
    unsafe {
        while GetMessageW(&raw mut message, None, 0, 0).as_bool() {
            if message.message == WM_ORDER && message.hwnd.is_invalid() {
                while let Ok(order) = orders.try_recv() {
                    browser.apply(order);
                }
                continue;
            }
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
}

struct Worker {
    orders: Sender<Order>,
    thread: u32,
}

/// El panel web de la ventana.
#[derive(Clone)]
pub struct WebPane {
    worker: Rc<RefCell<Option<Worker>>>,
    claimed: Rc<Cell<bool>>,
    placed: Rc<RefCell<Option<(String, Bounds)>>>,
}

impl WebPane {
    pub fn new() -> Self {
        WebPane { worker: Rc::new(RefCell::new(None)), claimed: Rc::new(Cell::new(false)), placed: Rc::new(RefCell::new(None)) }
    }

    fn send(&self, order: Order) {
        let mut worker = self.worker.borrow_mut();
        if worker.is_none() {
            let (orders, inbox) = channel();
            let (ready, thread) = channel();
            let folder = hub::store::data_dir().join("webview");
            std::thread::spawn(move || run(inbox, ready, folder));
            let Ok(thread) = thread.recv() else { return };
            *worker = Some(Worker { orders, thread });
        }
        let Some(worker) = worker.as_ref() else { return };
        if worker.orders.send(order).is_ok() {
            // SAFETY: el hilo ya creó su cola de mensajes antes de dar su número.
            let _ = unsafe { PostThreadMessageW(worker.thread, WM_ORDER, WPARAM(0), LPARAM(0)) };
        }
    }

    fn place(&self, url: &str, rect: Rect) {
        let Some(window) = win::main_window() else { return };
        // SAFETY: es una consulta sobre una ventana de este proceso.
        let scale = unsafe { GetDpiForWindow(window) } as f32 / 96.0;
        let bounds = [rect.x, rect.y, rect.width, rect.height].map(|value| (value * scale).round() as i32);
        if bounds[2] <= 0 || bounds[3] <= 0 {
            return;
        }
        let spot = (url.to_string(), bounds);
        if self.placed.borrow().as_ref() == Some(&spot) {
            return;
        }
        *self.placed.borrow_mut() = Some(spot);
        let color = pal().field_ro;
        self.send(Order::Show { url: url.to_string(), bounds, background: (color.r, color.g, color.b, 255) });
    }

    /// Antes de armar la ventana: todavía nadie pidió el panel.
    pub fn begin(&self) {
        self.claimed.set(false);
    }

    /// Después de armarla: si ninguna pantalla lo pidió, se esconde.
    pub fn finish(&self) {
        if !self.claimed.get() && self.placed.borrow_mut().take().is_some() {
            self.send(Order::Hide);
        }
    }

    /// El lugar donde se ve esa página: ocupa lo que le deje la pantalla.
    pub fn slot(&self, url: String) -> BoxedWidget {
        if FAILED.load(Ordering::Relaxed) {
            return crate::kit::note("No se pudo abrir la vista previa: esta PC no tiene WebView2. Se instala desde la página de Microsoft.");
        }
        self.claimed.set(true);
        let style = Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) },
            ..Default::default()
        };
        Box::new(WebSlot { style: style.into(), pane: self.clone(), url })
    }
}

struct WebSlot {
    style: creamui_core::Style,
    pane: WebPane,
    url: String,
}

impl Widget for WebSlot {
    fn style(&self) -> creamui_core::Style {
        self.style.clone()
    }

    fn paint(&self, _painter: &mut dyn Painter, _rect: Rect) {}

    fn reports_layout(&self) -> bool {
        true
    }

    fn on_layout(&self, rect: Rect) -> bool {
        self.pane.place(&self.url, rect);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_marco_abre_el_overlay_en_tamano_de_obs() {
        let page = framed("http://127.0.0.1:3002/?preview=1", (1, 2, 3, 255));
        assert!(page.contains("background:rgb(1,2,3)"));
        assert!(page.contains(r#"<iframe src="http://127.0.0.1:3002/?preview=1""#));
        assert!(page.contains("width:1920px;height:1080px"));
    }

    #[test]
    fn el_marco_puede_tener_el_tamano_de_otra_fuente() {
        assert_eq!(frame_size("http://127.0.0.1:3000/?preview=1#frame=600x900"), (600, 900));
        assert_eq!(frame_size("http://127.0.0.1:3000/?preview=1#frame=9x9"), (1920, 1080));
        assert_eq!(frame_size("http://127.0.0.1:3000/"), (1920, 1080));
        assert!(framed("http://127.0.0.1:3000/#frame=600x900", (0, 0, 0, 255)).contains("width:600px;height:900px"));
    }

    #[test]
    fn solo_abre_el_servidor_local() {
        assert!(allowed("http://127.0.0.1:3002/?preview=1"));
        assert!(allowed(BLANK));
        assert!(!allowed("https://kick.com/"));
        assert!(!allowed("http://127.0.0.1.ejemplo.com/"));
        assert!(!allowed("file:///C:/Windows/win.ini"));
    }
}
