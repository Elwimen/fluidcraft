//! FluidCraft in the browser: the same `fluidcraft-ui-egui` front end as the desktop app,
//! with Open using the browser's file picker, Save downloading the circuit, and the
//! current circuit kept in the browser's local storage between visits.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::RefCell;
    use std::rc::Rc;

    use fluidcraft_ui_egui::{FileAction, FluidApp};
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};

    const CANVAS_ID: &str = "fluidcraft_canvas";
    const LOADING_ID: &str = "fluidcraft_loading";
    const AUTOSAVE_KEY: &str = "fluidcraft.autosave";
    const AUTOSAVE_NAME_KEY: &str = "fluidcraft.autosave.name";
    /// Same limit as the desktop app's file reader.
    const MAX_FILE_BYTES: f64 = 32.0 * 1024.0 * 1024.0;
    /// Seconds of quiet after an edit before the circuit is written to local storage.
    const AUTOSAVE_DELAY: f64 = 1.0;

    /// A picked file's name and text, handed from the browser callback to the next frame.
    type Inbox = Rc<RefCell<Option<Result<(String, String), String>>>>;

    struct Shell {
        fluid: FluidApp,
        inbox: Inbox,
        title: String,
        saved_revision: u64,
        changed_at: Option<f64>,
    }

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok().flatten()
    }

    fn js_error(e: JsValue) -> String {
        e.as_string()
            .or_else(|| {
                e.dyn_ref::<js_sys::Error>()
                    .map(|e| String::from(e.message()))
            })
            .unwrap_or_else(|| "browser error".into())
    }

    /// Show the browser's file picker; the result arrives in `inbox`.
    fn pick_file(inbox: &Inbox, ctx: &egui::Context) -> Result<(), String> {
        let document = web_sys::window()
            .and_then(|w| w.document())
            .ok_or("no document")?;
        let input: web_sys::HtmlInputElement = document
            .create_element("input")
            .map_err(js_error)?
            .dyn_into()
            .map_err(|_| "cannot create a file input")?;
        input.set_type("file");
        input.set_accept(".json,application/json");
        let inbox = inbox.clone();
        let ctx = ctx.clone();
        let target = input.clone();
        let on_change = Closure::once_into_js(move || {
            let Some(file) = target.files().and_then(|f| f.get(0)) else {
                return;
            };
            if file.size() > MAX_FILE_BYTES {
                *inbox.borrow_mut() = Some(Err("file is too large to be a circuit".into()));
                ctx.request_repaint();
                return;
            }
            let name = file.name();
            wasm_bindgen_futures::spawn_local(async move {
                let text = wasm_bindgen_futures::JsFuture::from(file.text()).await;
                let result = match text {
                    Ok(v) => v
                        .as_string()
                        .map(|t| (name, t))
                        .ok_or_else(|| "file is not text".to_string()),
                    Err(e) => Err(js_error(e)),
                };
                *inbox.borrow_mut() = Some(result);
                ctx.request_repaint();
            });
        });
        input.set_onchange(Some(on_change.unchecked_ref()));
        input.click();
        Ok(())
    }

    /// Download `text` as a file called `name` with media type `mime`.
    fn download(name: &str, text: &str, mime: &str) -> Result<(), String> {
        let document = web_sys::window()
            .and_then(|w| w.document())
            .ok_or("no document")?;
        let parts = js_sys::Array::of1(&JsValue::from_str(text));
        let options = web_sys::BlobPropertyBag::new();
        options.set_type(mime);
        let blob =
            web_sys::Blob::new_with_str_sequence_and_options(&parts, &options).map_err(js_error)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js_error)?;
        let anchor: web_sys::HtmlAnchorElement = document
            .create_element("a")
            .map_err(js_error)?
            .dyn_into()
            .map_err(|_| "cannot create a link")?;
        anchor.set_href(&url);
        anchor.set_download(name);
        anchor.click();
        let _ = web_sys::Url::revoke_object_url(&url);
        Ok(())
    }

    /// Open `html` in a new tab. False when the browser refused (a pop-up blocker).
    /// A blob of `bytes` with media type `mime`.
    fn blob(bytes: &[u8], mime: &str) -> Result<web_sys::Blob, String> {
        let array = js_sys::Uint8Array::from(bytes);
        let parts = js_sys::Array::of1(&array);
        let options = web_sys::BlobPropertyBag::new();
        options.set_type(mime);
        web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options).map_err(js_error)
    }

    fn download_bytes(name: &str, bytes: &[u8], mime: &str) -> Result<(), String> {
        let document = web_sys::window()
            .and_then(|w| w.document())
            .ok_or("no document")?;
        let url =
            web_sys::Url::create_object_url_with_blob(&blob(bytes, mime)?).map_err(js_error)?;
        let anchor: web_sys::HtmlAnchorElement = document
            .create_element("a")
            .map_err(js_error)?
            .dyn_into()
            .map_err(|_| "cannot create a link")?;
        anchor.set_href(&url);
        anchor.set_download(name);
        anchor.click();
        let _ = web_sys::Url::revoke_object_url(&url);
        Ok(())
    }

    /// Open a PDF in a new tab. False when the browser refused (a pop-up blocker).
    fn open_tab(bytes: &[u8]) -> Result<bool, String> {
        let window = web_sys::window().ok_or("no window")?;
        let url = web_sys::Url::create_object_url_with_blob(&blob(bytes, "application/pdf")?)
            .map_err(js_error)?;
        // The tab still needs the document: the URL is not revoked here.
        let opened = window
            .open_with_url_and_target(&url, "_blank")
            .map_err(js_error)?;
        Ok(opened.is_some())
    }

    fn file_name(fluid: &FluidApp) -> String {
        match fluid.doc_name() {
            Some(n) if n.ends_with(".json") => n.to_string(),
            Some(n) => format!("{}.fluidcraft.json", n.replace(['/', '\\'], "_")),
            None => "circuit.fluidcraft.json".into(),
        }
    }

    impl Shell {
        fn autosave(&mut self, now: f64) {
            let rev = self.fluid.revision();
            if rev == self.saved_revision {
                self.changed_at = None;
                return;
            }
            let since = *self.changed_at.get_or_insert(now);
            if now - since < AUTOSAVE_DELAY {
                return;
            }
            if let (Some(s), Some(json)) = (storage(), self.fluid.circuit_json()) {
                let _ = s.set_item(AUTOSAVE_KEY, &json);
                let _ = s.set_item(AUTOSAVE_NAME_KEY, &file_name(&self.fluid));
            }
            self.saved_revision = rev;
            self.changed_at = None;
        }
    }

    impl eframe::App for Shell {
        fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
            let ctx = ui.ctx().clone();
            if let Some(result) = self.inbox.borrow_mut().take() {
                match result.and_then(|(name, text)| {
                    self.fluid.open_document(&text, name.clone()).map(|()| name)
                }) {
                    Ok(name) => self.fluid.set_status(format!("Opened {name}.")),
                    Err(e) => self.fluid.set_status(format!("Cannot open: {e}")),
                }
            }
            match self.fluid.ui(ui) {
                Some(FileAction::Open) => {
                    if let Err(e) = pick_file(&self.inbox, &ctx) {
                        self.fluid.set_status(format!("Cannot open: {e}"));
                    }
                }
                Some(FileAction::Save { json, .. }) => {
                    let name = file_name(&self.fluid);
                    match download(&name, &json, "application/json") {
                        Ok(()) => self.fluid.mark_saved(name),
                        Err(e) => self.fluid.set_status(format!("Cannot save: {e}")),
                    }
                }
                Some(FileAction::SavePdf { file_name, bytes }) => {
                    match download_bytes(&file_name, &bytes, "application/pdf") {
                        Ok(()) => self.fluid.set_status(format!("Downloaded {file_name}.")),
                        Err(e) => self.fluid.set_status(format!("Cannot save: {e}")),
                    }
                }
                Some(FileAction::PrintPdf {
                    file_name, bytes, ..
                }) => {
                    // The browser's PDF viewer prints; where it blocks the tab, download.
                    match open_tab(&bytes) {
                        Ok(true) => self
                            .fluid
                            .set_status("Opened the PDF: print it from the browser."),
                        Ok(false) => match download_bytes(&file_name, &bytes, "application/pdf") {
                            Ok(()) => self
                                .fluid
                                .set_status(format!("Downloaded {file_name}: open it to print.")),
                            Err(e) => self.fluid.set_status(format!("Cannot print: {e}")),
                        },
                        Err(e) => self.fluid.set_status(format!("Cannot print: {e}")),
                    }
                }
                Some(FileAction::Export { file_name, text }) => {
                    match download(&file_name, &text, "text/csv") {
                        Ok(()) => self.fluid.set_status(format!("Downloaded {file_name}.")),
                        Err(e) => self.fluid.set_status(format!("Cannot export: {e}")),
                    }
                }
                None => {}
            }
            let now = ctx.input(|i| i.time);
            self.autosave(now);
            if self.changed_at.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(300));
            }
            let title = self.fluid.title();
            if title != self.title {
                if let Some(d) = web_sys::window().and_then(|w| w.document()) {
                    d.set_title(&title);
                }
                self.title = title;
            }
        }

        fn save(&mut self, storage: &mut dyn eframe::Storage) {
            storage.set_string(fluidcraft_ui_egui::PREFS_KEY, self.fluid.preferences());
        }
    }

    pub fn start() {
        wasm_bindgen_futures::spawn_local(async {
            let Some(document) = web_sys::window().and_then(|w| w.document()) else {
                return;
            };
            let Some(canvas) = document
                .get_element_by_id(CANVAS_ID)
                .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            else {
                return;
            };
            let mut options = eframe::WebOptions::default();
            // `?webgl` draws with WebGL2 where WebGPU is missing or misbehaves.
            let query = web_sys::window()
                .and_then(|w| w.location().search().ok())
                .unwrap_or_default();
            if query.contains("webgl")
                && let eframe::egui_wgpu::WgpuSetup::CreateNew(create) =
                    &mut options.wgpu_options.wgpu_setup
            {
                create.instance_descriptor.backends = eframe::wgpu::Backends::GL;
            }
            let result = eframe::WebRunner::new()
                .start(
                    canvas,
                    options,
                    Box::new(|cc| {
                        let mut fluid = FluidApp::new();
                        if let Some(text) = cc
                            .storage
                            .and_then(|s| s.get_string(fluidcraft_ui_egui::PREFS_KEY))
                        {
                            fluid.apply_preferences(&text);
                        }
                        if let Some(s) = storage()
                            && let Ok(Some(text)) = s.get_item(AUTOSAVE_KEY)
                        {
                            let name = s
                                .get_item(AUTOSAVE_NAME_KEY)
                                .ok()
                                .flatten()
                                .unwrap_or_else(|| "circuit.fluidcraft.json".into());
                            match fluid.open_document(&text, name) {
                                Ok(()) => fluid
                                    .set_status("Restored your last circuit from this browser."),
                                Err(_) => {
                                    let _ = s.remove_item(AUTOSAVE_KEY);
                                }
                            }
                        }
                        let saved_revision = fluid.revision();
                        Ok(Box::new(Shell {
                            fluid,
                            inbox: Rc::default(),
                            title: String::new(),
                            saved_revision,
                            changed_at: None,
                        }))
                    }),
                )
                .await;
            if let Some(el) = document.get_element_by_id(LOADING_ID) {
                match result {
                    Ok(()) => el.remove(),
                    Err(e) => el.set_text_content(Some(&format!(
                        "FluidCraft failed to start: {}. A browser with WebGPU or WebGL2 is required (try adding ?webgl to the address).",
                        js_error(e)
                    ))),
                }
            }
        });
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    web::start();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!(
        "fluidcraft-web only runs in the browser: build it with `trunk build --release` in apps/fluidcraft-web"
    );
}
