//! See main.rs. The page reaches the program through one command, `call(name, args)`, and an `encodes` address
//! for its files and pixels.

use image::encode::encode_png;
use image::files::{collect, IMAGE_EXTS};
use image::px::View;
use inspector::web::{root, App, Response};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use tauri::{DragDropEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tauri_runtime::ResizeDirection;

struct Shell {
    app: App,
    window: OnceLock<WebviewWindow>,
    /// the page's top bar is the title bar
    frameless: bool,
    maximized: AtomicBool,
}

pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let files: Vec<String> = args.iter().filter(|a| !a.starts_with("--")).cloned().collect();
    let (debug, native_frame) = (has("--debug"), has("--native-frame"));
    let exe = std::env::current_exe().unwrap_or_default();
    let shell = Arc::new(Shell {
        app: App::new(&root(&exe), &files),
        window: OnceLock::new(),
        frameless: cfg!(windows) && !native_frame,
        maximized: AtomicBool::new(false),
    });

    let (pages, events) = (shell.clone(), shell.clone());
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(shell.clone())
        .register_asynchronous_uri_scheme_protocol("encodes", move |_, request, responder| {
            let shell = pages.clone();
            let target = request.uri().path_and_query().map(|p| p.to_string()).unwrap_or_default();
            let is_get = request.method() == tauri::http::Method::GET;
            std::thread::spawn(move || {
                let r = if is_get { shell.app.get(&target) } else { Response::text(501, "only GET") };
                let response = tauri::http::Response::builder().status(r.status).header("Content-Type", r.mime).header("Cache-Control", r.cache_control());
                responder.respond(response.body(r.body).unwrap());
            });
        })
        .invoke_handler(tauri::generate_handler![call])
        .setup(move |app| {
            // WebView2 has custom addresses as http://<name>.localhost/, the others as <name>://localhost/.
            // WebKit already uses the name "inspector"
            let url = if cfg!(windows) { "http://encodes.localhost/" } else { "encodes://localhost/" };
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::CustomProtocol(url.parse()?))
                .title("Encode Inspector")
                .inner_size(1560.0, 940.0)
                .min_inner_size(1080.0, 640.0)
                .decorations(!shell.frameless)
                .background_color(tauri::window::Color(0x23, 0x23, 0x26, 0xff))
                .build()?;
            if debug {
                window.open_devtools();
            }
            let _ = shell.window.set(window);
            Ok(())
        })
        .on_window_event(move |_, event| events.window_event(event))
        .run(tauri::generate_context!())
        .expect("the window could not start");
}

/// Runs off the window's own thread, because an encode can take long.
#[tauri::command]
async fn call(shell: tauri::State<'_, Arc<Shell>>, name: String, args: Vec<Value>) -> Result<Value, String> {
    let shell = shell.inner().clone();
    tauri::async_runtime::spawn_blocking(move || shell.call(&name, &args)).await.map_err(|e| e.to_string())
}

impl Shell {
    fn call(&self, name: &str, args: &[Value]) -> Value {
        let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or_default();
        let Some(window) = self.window.get() else { return self.app.call(name, args) };
        let done = |result: tauri::Result<()>| result.map_or_else(|e| json!({"error": e.to_string()}), |_| Value::Null);
        match name {
            "window" => json!({"frameless": self.frameless, "maximized": window.is_maximized().unwrap_or(false)}),
            // moves or resizes the window while the mouse button is down
            "window_drag" if self.frameless => done(match direction(text(0)) {
                Some(d) => window.as_ref().window().start_resize_dragging(d),
                None => window.start_dragging(),
            }),
            "window_maximize" => done(if window.is_maximized().unwrap_or(false) { window.unmaximize() } else { window.maximize() }),
            "window_minimize" => done(window.minimize()),
            "window_close" => done(window.close()),
            "pick_files" => {
                let extensions: Vec<&str> = IMAGE_EXTS.iter().map(|e| e.trim_start_matches('.')).collect();
                let picked = window.dialog().file().set_parent(window).add_filter("Images", &extensions).blocking_pick_files();
                images(picked.unwrap_or_default().into_iter().filter_map(|p| p.into_path().ok()))
            }
            "pick_folder" => images(window.dialog().file().set_parent(window).blocking_pick_folder().and_then(|p| p.into_path().ok())),
            "paste" => paste(),
            "reveal" => {
                reveal(text(0));
                Value::Null
            }
            _ => self.app.call(name, args),
        }
    }

    fn js(&self, code: &str) {
        if let Some(window) = self.window.get() {
            let _ = window.eval(code);
        }
    }

    fn window_event(&self, event: &WindowEvent) {
        match event {
            WindowEvent::DragDrop(DragDropEvent::Enter { .. }) => self.js("Bridge.emit('drag', true)"),
            WindowEvent::DragDrop(DragDropEvent::Leave) => self.js("Bridge.emit('drag', false)"),
            WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
                self.js(&format!("Bridge.emit('drag', false); Bridge.emit('files', {})", images(paths.iter().cloned())));
            }
            WindowEvent::Resized(_) => {
                let now = self.window.get().is_some_and(|w| w.is_maximized().unwrap_or(false));
                if self.maximized.swap(now, Ordering::Relaxed) != now {
                    self.js(&format!("Bridge.emit('maximized', {now})"));
                }
            }
            _ => {}
        }
    }
}

fn images(paths: impl IntoIterator<Item = PathBuf>) -> Value {
    json!(collect(&paths.into_iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>()))
}

/// The images on the clipboard: files copied in Explorer, or a copied picture, which is saved in Pictures first.
fn paste() -> Value {
    let error = |e: String| json!({ "error": e });
    let mut clipboard = match arboard::Clipboard::new() {
        Ok(c) => c,
        Err(e) => return error(e.to_string()),
    };
    if let Ok(files) = clipboard.get().file_list() {
        if !files.is_empty() {
            return images(files);
        }
    }
    let Ok(picture) = clipboard.get_image() else { return error("There is no image on the clipboard".into()) };
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    let folder = home.join("Pictures").join("Encode Inspector");
    let png = encode_png(View::new(picture.width, picture.height, 4, &picture.bytes), None);
    let saved = png.map_err(|e| e.message).and_then(|png| {
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let path = (1..).map(|n| folder.join(format!("Pasted {n}.png"))).find(|p| !p.exists()).unwrap();
        std::fs::write(&path, png).map_err(|e| e.to_string())?;
        Ok(path)
    });
    saved.map_or_else(error, |path| json!([path]))
}

fn direction(edge: &str) -> Option<ResizeDirection> {
    Some(match edge {
        "left" => ResizeDirection::West,
        "right" => ResizeDirection::East,
        "top" => ResizeDirection::North,
        "bottom" => ResizeDirection::South,
        "topleft" => ResizeDirection::NorthWest,
        "topright" => ResizeDirection::NorthEast,
        "bottomleft" => ResizeDirection::SouthWest,
        "bottomright" => ResizeDirection::SouthEast,
        _ => return None,
    })
}

/// Shows a file in Explorer, or a folder.
fn reveal(path: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let select = if Path::new(path).is_dir() { "" } else { "/select," };
        let _ = std::process::Command::new("explorer").raw_arg(format!("{select}\"{}\"", path.replace('/', "\\"))).spawn();
    }
    #[cfg(not(windows))]
    {
        let path = Path::new(path);
        let folder = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
        let _ = std::process::Command::new("xdg-open").arg(folder).spawn();
    }
}
