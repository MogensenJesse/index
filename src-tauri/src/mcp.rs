//! Index as an MCP server, so Claude can browse, see and edit photos in it. The tools run in the open app: what they
//! do shows in the grid at once, and what they write into photos goes through History like your own changes.
//! Claude starts `index.exe --mcp` (`bridge`), which answers the protocol's start itself, so a Claude session starting
//! doesn't open Index, and passes tool calls to the running Index over a local socket, starting Index when it isn't
//! open. The socket's port and a token are in `mcp.json` in the app's local data folder; a connection that doesn't send
//! the token first is closed.
use std::io::{BufRead, BufReader, Stdout, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::async_runtime::block_on;
use tauri::{AppHandle, Emitter, Manager};

use crate::{AppState, camera_raw, convert, export, fs, history, preview, stacks, xmp};

const PROTOCOL: &str = "2025-06-18";
const INSTRUCTIONS: &str = "Index is the user's photo browser (like Adobe Bridge) on Windows. Paths are full Windows paths. \
Tools that take `paths` work on the photos selected in Index when it's left out. Changes to photos (rating, label, \
Camera Raw settings, My Style) are recorded in Index's History: the undo tool, or Ctrl+Z in Index, takes them back. \
Export and DNG conversion make new files, which undo doesn't remove.";
/// The labels Index offers, as Bridge names them.
const LABELS: &[&str] = &["Select", "Second", "Approved", "Review", "To Do"];
/// Photos `view_photos` shows at once: small (512 px) and large (about 1024 px).
const MAX_SMALL: usize = 16;
const MAX_LARGE: usize = 4;
/// The answer from Index that a bridge is talking to it, not to whatever took over a stale port.
const HELLO: &str = "index";

/// What Index shows, sent by the page when it changes (`mcp_view`): tools without paths take its selection, and export
/// and convert its settings.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    folder: Option<String>,
    selected: Vec<String>,
    /// The Export panel's rows as export_photos takes them; empty when one's size can't be read.
    export_rows: Value,
    export_dest: Option<String>,
    dng_compression: Option<convert::Compression>,
}

static VIEW: Mutex<View> =
    Mutex::new(View { folder: None, selected: Vec::new(), export_rows: Value::Null, export_dest: None, dng_compression: None });
static PORT: AtomicU16 = AtomicU16::new(0);
static CLIENTS: AtomicUsize = AtomicUsize::new(0);

pub fn set_view(view: View) {
    *VIEW.lock().unwrap() = view;
}

/// The port Index listens on (0: not listening) and the bridges connected, for Diagnostics.
pub fn status() -> (u16, usize) {
    (PORT.load(Ordering::Relaxed), CLIENTS.load(Ordering::Relaxed))
}

/// The answer to one JSON-RPC message, none for a notification: the protocol's own methods here, tool calls by `call`.
fn answer(msg: &Value, call: impl FnOnce(&str, &Value) -> Result<Vec<Value>, String>) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg["method"].as_str().unwrap_or_default();
    let result = match method {
        "initialize" => json!({
            "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or(PROTOCOL),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "index", "version": env!("CARGO_PKG_VERSION") },
            "instructions": INSTRUCTIONS,
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => match call(msg["params"]["name"].as_str().unwrap_or_default(), &msg["params"]["arguments"]) {
            Ok(content) => json!({ "content": content }),
            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
        },
        _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("Unknown method {method}") } })),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn tool(name: &str, description: &str, read_only: bool, properties: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties },
        "annotations": { "readOnlyHint": read_only, "destructiveHint": false },
    })
}

fn tools() -> Value {
    let paths = json!({ "type": "array", "items": { "type": "string" }, "description": "Full paths of photos; leave out for the photos selected in Index" });
    let labels: Vec<&str> = [LABELS, &[""]].concat();
    let sliders: Vec<String> = xmp::SLIDERS.iter().map(|(n, lo, hi)| format!("{n} ({lo} to {hi})")).collect();
    json!([
        tool("current_view", "The folder open in Index and the photos selected there, and whether Index makes fresh previews of Camera Raw edits on this PC.", true, json!({})),
        tool("list_folders", "A folder's subfolders; without a path, the drives and the user's known folders (Pictures, Desktop...).", true, json!({
            "path": { "type": "string" },
        })),
        tool("list_photos", "The photos and videos in a folder (default: the one open in Index), in pages: name, path, rating (-1 is rejected), label, size, camera, lens, exposure, date taken, whether Camera Raw must update its AI edits, online-only (not on this PC), and the stack it's in.", true, json!({
            "folder": { "type": "string" },
            "offset": { "type": "integer", "minimum": 0 },
            "limit": { "type": "integer", "minimum": 1, "maximum": 500, "description": "Default 200" },
        })),
        tool("view_photos", "Shows photos as images, to look at them: up to 16 small (512 px) or 4 large (about 1024 px). A photo whose Camera Raw settings Index changed shows Camera Raw's render when this PC makes them, else the photo's own preview.", true, json!({
            "paths": paths,
            "size": { "type": "string", "enum": ["small", "large"], "description": "Default small" },
        })),
        tool("get_settings", "A photo's Camera Raw settings (name and value; masks, curves and the like only by their part name), and the part names paste_settings takes.", true, json!({
            "path": { "type": "string" },
        })),
        tool("history", "What Index wrote into photos, newest first, with the id undo takes.", true, json!({
            "limit": { "type": "integer", "minimum": 1, "description": "Default 20" },
        })),
        tool("set_rating_label", "Sets the rating and/or the label of photos.", false, json!({
            "paths": paths,
            "rating": { "type": "integer", "minimum": -1, "maximum": 5, "description": "0 none, -1 rejected" },
            "label": { "type": "string", "enum": labels, "description": "\"\" removes the label" },
        })),
        tool("paste_settings", "Copies one photo's Camera Raw settings onto other photos: the named parts (see get_settings), or by default the ones Index pastes unless told (crop and masks aren't among them).", false, json!({
            "from": { "type": "string", "description": "The photo to copy from" },
            "paths": paths,
            "parts": { "type": "array", "items": { "type": "string" } },
        })),
        tool("set_settings", &format!("Sets Camera Raw sliders to these values on photos, as moving them in Camera Raw would; every other setting stays. Values are absolute (read them with get_settings to nudge). Sliders: {}. Temperature (kelvin) and Tint are for raw files and DNGs, the Incremental ones for JPEGs and TIFFs.", sliders.join(", ")), false, json!({
            "paths": paths,
            "values": { "type": "object", "additionalProperties": { "type": "number" }, "description": "e.g. {\"Exposure2012\": 0.5, \"Shadows2012\": 20}" },
        })),
        tool("reset_settings", "Puts photos back to Camera Raw's defaults, crop and masks included; rating, label and keywords stay.", false, json!({ "paths": paths })),
        tool("apply_my_style", "Applies the user's learned style (My Style) to photos that have no edits of their own yet, and reports what it did.", false, json!({ "paths": paths })),
        tool("undo", "Undoes the last change Index wrote into photos, or the History entry with this id. A photo changed since is left as it is.", false, json!({
            "id": { "type": "integer" },
        })),
        tool("redo", "Does again what the last undo took back.", false, json!({})),
        tool("stack", "Puts photos of one folder in one stack (taking them out of any other), as Ctrl+G in Index.", false, json!({ "paths": paths })),
        tool("unstack", "Takes apart the stacks these photos are in.", false, json!({ "paths": paths })),
        tool("export", "Exports photos as new files, once per row, and waits until done. Rows and the destination default to Index's Export panel; the destination's default is an Export folder next to the photos. Never overwrites a file.", false, json!({
            "paths": paths,
            "rows": { "type": "array", "items": { "type": "object", "properties": {
                "size": { "type": "object", "description": "{\"kind\": \"full\"}, or kind scale, width, height or edge (the long side, px) with a value", "properties": {
                    "kind": { "type": "string", "enum": ["full", "scale", "width", "height", "edge"] },
                    "value": { "type": "number" },
                } },
                "format": { "type": "string", "enum": ["jpg", "png", "webp", "avif"] },
                "quality": { "type": "integer", "minimum": 1, "maximum": 100 },
                "suffix": { "type": "string", "description": "Added to the name: \"-web\" makes photo-web.jpg" },
            }, "required": ["size", "format", "quality", "suffix"] } },
            "dest": { "type": "string", "description": "Folder to export into" },
        })),
        tool("convert_to_dng", "Converts raw files of one folder to DNG with Adobe DNG Converter and waits until done; the raw files move into an Originals subfolder. Compression defaults to Index's setting.", false, json!({
            "paths": paths,
            "compression": { "type": "string", "enum": ["rounded", "lossless", "classic"] },
        })),
        tool("image_processor", "Opens Photoshop's Image Processor with these photos; the user finishes in its dialog. Returns when the dialog closes.", false, json!({ "paths": paths })),
        tool("show", "Shows the user something in Index: opens the folder in a tab of its own (or the tab already on it) and selects these photos.", false, json!({
            "folder": { "type": "string", "description": "Default: the photos' folder" },
            "paths": { "type": "array", "items": { "type": "string" } },
        })),
    ])
}

/// Listens for bridges on a free local port, written with a fresh token into `mcp.json` in `dir`.
pub fn serve(app: AppHandle, dir: &Path) {
    let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else { return };
    let Ok(port) = listener.local_addr().map(|a| a.port()) else { return };
    let token = token();
    let info = json!({ "port": port, "token": token }).to_string();
    if std::fs::create_dir_all(dir).and_then(|_| fs::write_atomic(&dir.join("mcp.json"), info.as_bytes())).is_err() {
        return;
    }
    PORT.store(port, Ordering::Relaxed);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (app, token) = (app.clone(), token.clone());
            std::thread::spawn(move || {
                CLIENTS.fetch_add(1, Ordering::Relaxed);
                let _ = connection(&app, stream, &token);
                CLIENTS.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
}

/// 128 bits nobody else can guess: RandomState's keys come from Windows' random numbers.
fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    (0..2).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect()
}

/// One bridge: the token, then a JSON-RPC message per line, each answered in turn.
fn connection(app: &AppHandle, stream: TcpStream, token: &str) -> std::io::Result<()> {
    let mut out = stream.try_clone()?;
    let mut lines = BufReader::new(stream).lines();
    if lines.next().transpose()?.as_deref() != Some(token) {
        return Ok(());
    }
    writeln!(out, "{HELLO}")?;
    for line in lines {
        let Ok(msg) = serde_json::from_str::<Value>(&line?) else { continue };
        if let Some(reply) = answer(&msg, |name, args| call(app, name, args)) {
            writeln!(out, "{reply}")?;
        }
    }
    Ok(())
}

/// `index.exe --mcp`, Claude's end: answers the protocol's start itself and passes tool calls to the running Index
/// (whose data folder is `local_data`), starting Index for the first one when it isn't open.
pub fn bridge(local_data: PathBuf) {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let mut index: Option<(TcpStream, Arc<AtomicBool>)> = None;
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        if msg["method"] != "tools/call" {
            if let Some(reply) = answer(&msg, |_, _| Err("not here".into())) {
                say(&out, &reply.to_string());
            }
            continue;
        }
        if index.as_ref().is_some_and(|(_, alive)| !alive.load(Ordering::Relaxed)) {
            index = None; // Index was closed: the next call starts it again
        }
        if index.is_none() {
            index = connect(&local_data, &out);
        }
        let sent = index.as_mut().is_some_and(|(s, _)| writeln!(s, "{line}").is_ok());
        if !sent {
            index = None;
            if let Some(reply) = answer(&msg, |_, _| Err("Index didn't start, or was closed. Try again.".into())) {
                say(&out, &reply.to_string());
            }
        }
    }
}

fn say(out: &Mutex<Stdout>, line: &str) {
    let mut out = out.lock().unwrap();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// Connects to the running Index, starting it when it isn't (it takes some seconds the first time), and passes its
/// answers to `out` until it closes (`alive` then goes false).
fn connect(local_data: &Path, out: &Arc<Mutex<Stdout>>) -> Option<(TcpStream, Arc<AtomicBool>)> {
    let started = Instant::now();
    let mut launched = false;
    let stream = loop {
        if let Some(s) = open(local_data) {
            break s;
        }
        if !launched {
            launched = true;
            // Through the shell, which hands it none of Claude's pipes: Claude sees the bridge end when it ends.
            if !crate::win::shell_open(std::env::current_exe().ok()?, None) {
                return None;
            }
        }
        if started.elapsed() > Duration::from_secs(40) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let alive = Arc::new(AtomicBool::new(true));
    let (reader, out, gone) = (stream.try_clone().ok()?, out.clone(), alive.clone());
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            say(&out, &line);
        }
        gone.store(false, Ordering::Relaxed);
    });
    Some((stream, alive))
}

/// A connection to the Index whose `mcp.json` is in `local_data`, once it has said hello.
fn open(local_data: &Path) -> Option<TcpStream> {
    let info: Value = serde_json::from_slice(&std::fs::read(local_data.join("mcp.json")).ok()?).ok()?;
    let port = u16::try_from(info["port"].as_u64()?).ok()?;
    let mut stream = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(1)).ok()?;
    writeln!(stream, "{}", info["token"].as_str()?).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut hello = String::new();
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    reader.read_line(&mut hello).ok()?;
    stream.set_read_timeout(None).ok()?;
    (hello.trim_end() == HELLO).then_some(stream)
}

fn text(s: impl Into<String>) -> Value {
    json!({ "type": "text", "text": s.into() })
}

fn data(v: impl serde::Serialize) -> Result<Vec<Value>, String> {
    Ok(vec![text(serde_json::to_string(&v).map_err(|e| e.to_string())?)])
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// The photos a tool works on: `paths`, else the files selected in Index. Only files on this PC.
fn photos(args: &Value) -> Result<Vec<String>, String> {
    let given: Vec<String> = args.get("paths").and_then(|p| serde_json::from_value(p.clone()).ok()).unwrap_or_default();
    let paths = if given.is_empty() {
        VIEW.lock().unwrap().selected.iter().filter(|p| Path::new(p).is_file()).cloned().collect()
    } else {
        given
    };
    if paths.is_empty() {
        return Err("No photos: pass paths, or select photos in Index.".into());
    }
    for p in &paths {
        let path = Path::new(p);
        if !path.is_file() {
            return Err(format!("{p} isn't a file."));
        }
        if !fs::is_local(path) {
            return Err(format!("{p} is online-only: it isn't on this PC yet."));
        }
    }
    Ok(paths)
}

/// The folder all these photos are in.
fn one_folder(paths: &[String]) -> Result<PathBuf, String> {
    let folder = Path::new(&paths[0]).parent().ok_or("not in a folder")?;
    if paths.iter().any(|p| Path::new(p).parent() != Some(folder)) {
        return Err("Pick photos from one folder.".into());
    }
    Ok(folder.to_path_buf())
}

/// A photo's name as stacks keep it (stemOf in format.ts): without the extension, in lower case.
fn stem(path: &str) -> String {
    Path::new(path).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Tells the page what Claude did (a notice, with Undo when History has it, and the folder reloads), and Claude the
/// same with what failed.
fn did(app: &AppHandle, what: String, failed: &[String], undo: bool) -> Result<Vec<Value>, String> {
    let _ = app.emit("mcp-did", json!({ "text": what, "undo": undo }));
    let mut said = what;
    if !failed.is_empty() {
        said += &format!(". Not done on {}: {}", plural(failed.len(), "photo"), failed.join("; "));
    }
    if undo {
        said += ". The undo tool or Ctrl+Z in Index takes it back.";
    }
    Ok(vec![text(said)])
}

fn call(app: &AppHandle, name: &str, args: &Value) -> Result<Vec<Value>, String> {
    let state = app.state::<AppState>();
    match name {
        "current_view" => {
            let v = VIEW.lock().unwrap();
            data(json!({ "folder": v.folder, "selected": v.selected, "freshPreviews": camera_raw::active() }))
        }
        "list_folders" => match args["path"].as_str() {
            Some(p) => data(fs::subfolders(Path::new(p)).map_err(|e| e.to_string())?),
            None => data(block_on(crate::places(app.clone()))),
        },
        "list_photos" => {
            let folder = args["folder"].as_str().map(String::from).or_else(|| VIEW.lock().unwrap().folder.clone());
            let folder = folder.ok_or("No folder: pass one, or open one in Index.")?;
            let files = fs::list(Path::new(&folder), state.meta).map_err(|e| e.to_string())?;
            let stacks = stacks::load(Path::new(&folder)).unwrap_or_default();
            let media: Vec<_> = files.iter().filter(|f| f.media).collect();
            let offset = args["offset"].as_u64().unwrap_or(0) as usize;
            let limit = args["limit"].as_u64().unwrap_or(200).clamp(1, 500) as usize;
            let page: Vec<Value> = media
                .iter()
                .skip(offset)
                .take(limit)
                .map(|f| {
                    let (m, e) = (&f.meta, &f.meta.exif);
                    let stack = stacks.iter().position(|s| s.contains(&stem(&f.name))).map(|i| i + 1);
                    let mut v = json!({
                        "name": f.name, "path": f.path, "rating": m.rating, "label": m.label, "video": f.video.then_some(true),
                        "width": m.width, "height": m.height, "taken": e.created, "camera": e.camera, "lens": e.lens,
                        "iso": e.iso, "shutter": e.shutter, "aperture": e.aperture, "focalLength": e.focal_length,
                        "aiEditsToUpdate": m.ai_update.then_some(true), "onlineOnly": f.online.then_some(true), "stack": stack,
                    });
                    if let Value::Object(o) = &mut v {
                        o.retain(|_, x| !x.is_null());
                    }
                    v
                })
                .collect();
            data(json!({ "folder": folder, "total": media.len(), "offset": offset, "photos": page }))
        }
        "view_photos" => {
            let paths = photos(args)?;
            let large = args["size"].as_str() == Some("large");
            let most = if large { MAX_LARGE } else { MAX_SMALL };
            if paths.len() > most {
                return Err(format!("At most {most} photos at once at this size."));
            }
            let mut content = Vec::new();
            for p in &paths {
                let url = format!("{}/{}", if large { "medium" } else { "thumb" }, utf8_percent_encode(p, NON_ALPHANUMERIC));
                match preview::serve(&state.thumbs, &url) {
                    // A PNG or WebP is served as it is: a big one stays out.
                    Some((bytes, mime)) if bytes.len() <= 5 << 20 => {
                        content.push(text(fs::name(Path::new(p))));
                        content.push(json!({ "type": "image", "data": base64::engine::general_purpose::STANDARD.encode(bytes), "mimeType": mime }));
                    }
                    _ => content.push(text(format!("{}: no preview to show", fs::name(Path::new(p))))),
                }
            }
            Ok(content)
        }
        "get_settings" => {
            let path = args["path"].as_str().ok_or("Pass path.")?;
            let x = xmp::read(Path::new(path))?.unwrap_or_default();
            let settings = if x.is_empty() { Vec::new() } else { xmp::develop(&x)? };
            let values: serde_json::Map<String, Value> = settings
                .iter()
                .filter_map(|p| match p {
                    xmp::Prop::Attr(n, v) if !n.starts_with("crs:Table_") => Some((n.trim_start_matches("crs:").to_string(), json!(v))),
                    _ => None,
                })
                .collect();
            let parts: Vec<String> = xmp::parts(&settings).into_iter().map(|p| p.1).collect();
            data(json!({ "settings": values, "parts": parts }))
        }
        "history" => data(history::list().into_iter().take(args["limit"].as_u64().unwrap_or(20) as usize).collect::<Vec<_>>()),
        "set_rating_label" => {
            let paths = photos(args)?;
            let (rating, label) = (args["rating"].as_i64(), args["label"].as_str().map(String::from));
            let mut what = Vec::new();
            match rating {
                None => {}
                Some(-1) => what.push("Rejected".to_string()),
                Some(r) if (0..=5).contains(&r) => what.push(format!("Rating {}", "★".repeat(r as usize))),
                Some(r) => return Err(format!("Rating {r} is out of range: -1 to 5.")),
            }
            match label.as_deref() {
                None => {}
                Some("") => what.push("No label".into()),
                Some(l) if LABELS.contains(&l) => what.push(format!("Label {l}")),
                Some(l) => return Err(format!("{l} isn't a label: {}.", LABELS.join(", "))),
            }
            if what.is_empty() {
                return Err("Pass a rating, a label or both.".into());
            }
            let failed = block_on(crate::set_meta(paths.clone(), rating, label))?;
            did(app, format!("{} on {}", what.join(", "), plural(paths.len(), "photo")), &failed, true)
        }
        "paste_settings" => {
            let from = args["from"].as_str().ok_or("Pass from: the photo to copy settings from.")?;
            let x = xmp::read(Path::new(from))?.unwrap_or_default();
            let settings = if x.is_empty() { Vec::new() } else { xmp::develop(&x)? };
            if settings.is_empty() {
                return Err("That photo has no Camera Raw settings to copy.".into());
            }
            let parts = xmp::parts(&settings);
            let chosen: Vec<String> = match args.get("parts").and_then(|p| serde_json::from_value::<Vec<String>>(p.clone()).ok()) {
                Some(asked) => {
                    if let Some(no) = asked.iter().find(|a| !parts.iter().any(|p| &p.1 == *a)) {
                        let names: Vec<&str> = parts.iter().map(|p| p.1.as_str()).collect();
                        return Err(format!("{no} isn't among that photo's settings: {}.", names.join(", ")));
                    }
                    asked
                }
                None => parts.iter().filter(|p| p.2).map(|p| p.1.clone()).collect(),
            };
            let paths: Vec<String> = photos(args)?.into_iter().filter(|p| p != from).collect();
            let failed = crate::paste_onto(paths.clone(), &settings, &chosen)?;
            did(app, format!("Pasted {} from {} onto {}", chosen.join(", "), fs::name(Path::new(from)), plural(paths.len(), "photo")), &failed, true)
        }
        "set_settings" => {
            let paths = photos(args)?;
            let values = args["values"].as_object().ok_or("Pass values, e.g. {\"Exposure2012\": 0.5}.")?;
            let values: Vec<(String, f64)> = values.iter().map(|(k, v)| Ok((k.clone(), v.as_f64().ok_or(format!("{k}: give a number"))?))).collect::<Result<_, String>>()?;
            if values.is_empty() {
                return Err("Pass the sliders to set.".into());
            }
            let sliders = xmp::sliders(&values)?;
            let raw_only = values.iter().any(|(n, _)| n == "Temperature" || n == "Tint");
            if let Some(p) = paths.iter().find(|p| raw_only && !(fs::is_raw(Path::new(p)) || fs::ext(Path::new(p)) == "dng")) {
                return Err(format!("{} isn't a raw file or DNG: set IncrementalTemperature and IncrementalTint instead.", fs::name(Path::new(p))));
            }
            let said: Vec<String> = sliders.iter().map(|p| match p {
                xmp::Prop::Attr(n, v) | xmp::Prop::Elem(n, v) => format!("{} {v}", n.trim_start_matches("crs:")),
            }).collect();
            let failed = {
                let _op = history::begin(format!("Set {}", said.join(", ")));
                crate::each(&paths, |p| xmp::develops(p).and_then(|_| xmp::update(p, |x| xmp::set_develop(x, &sliders))))
            };
            camera_raw::queue(paths.iter().map(PathBuf::from));
            did(app, format!("Set {} on {}", said.join(", "), plural(paths.len(), "photo")), &failed, true)
        }
        "reset_settings" => {
            let paths = photos(args)?;
            let failed = block_on(crate::reset_develop(paths.clone()))?;
            did(app, format!("Reset {} to Camera Raw's defaults", plural(paths.len(), "photo")), &failed, true)
        }
        "apply_my_style" => {
            let paths = photos(args)?;
            let report = block_on(crate::run_style("apply".into(), paths, app.clone(), app.state()))?;
            did(app, format!("Applied My Style: {report}"), &[], true)
        }
        "undo" | "redo" => {
            let u = block_on(crate::undo(args["id"].as_u64(), true, name == "redo"))?;
            let mut said = format!("{} {} on {}", if u.redo { "Redid" } else { "Undid" }, u.label, plural(u.restored.len(), "photo"));
            if !u.changed.is_empty() {
                said += &format!("; {} changed since, left as they are", plural(u.changed.len(), "photo"));
            }
            did(app, said, &u.failed, false)
        }
        "stack" | "unstack" => {
            let paths = photos(args)?;
            let folder = one_folder(&paths)?;
            let mut mine: Vec<String> = paths.iter().map(|p| stem(p)).collect();
            mine.dedup();
            let mut all = stacks::load(&folder)?;
            let before = all.len();
            if name == "stack" {
                if mine.len() < 2 {
                    return Err("Stack two or more photos.".into());
                }
                all = all.into_iter().map(|s| s.into_iter().filter(|x| !mine.contains(x)).collect::<Vec<_>>()).filter(|s| s.len() > 1).collect();
                all.push(mine);
            } else {
                all.retain(|s| !s.iter().any(|x| mine.contains(x)));
            }
            stacks::save(&folder, &all)?;
            let said = if name == "stack" { format!("Stacked {}", plural(paths.len(), "photo")) } else { format!("Took apart {}", plural(before - all.len(), "stack")) };
            did(app, said, &[], false)
        }
        "export" => {
            let paths = photos(args)?;
            let (rows, dest) = {
                let v = VIEW.lock().unwrap();
                (args.get("rows").cloned().unwrap_or_else(|| v.export_rows.clone()), args["dest"].as_str().map(String::from).or(v.export_dest.clone()))
            };
            let rows: Vec<export::Row> = serde_json::from_value(rows).unwrap_or_default();
            if rows.is_empty() {
                return Err("Pass rows (sizes and formats), or set up Index's Export panel.".into());
            }
            let dest = dest.unwrap_or_else(|| one_folder(&paths[..1]).map(|f| f.join("Export").to_string_lossy().into_owned()).unwrap_or_default());
            if state.exporting.swap(true, Ordering::SeqCst) {
                return Err("An export is already running.".into());
            }
            let last = Mutex::new(export::Progress::default());
            let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            export::run(convert::converter().as_deref(), &files, &rows, Path::new(&dest), |p| {
                let _ = app.emit("export-progress", p);
                *last.lock().unwrap() = p.clone();
            });
            state.exporting.store(false, Ordering::SeqCst);
            crate::folder_changed(app);
            let p = last.into_inner().unwrap();
            did(app, format!("Exported {} of {} to {}", p.done, plural(p.total, "photo"), p.dest), &p.failed, false)
        }
        "convert_to_dng" => {
            let exe = convert::converter().ok_or(convert::MISSING)?;
            let paths: Vec<String> = photos(args)?.into_iter().filter(|p| fs::is_raw(Path::new(p))).collect();
            if paths.is_empty() {
                return Err("None of these are raw files.".into());
            }
            one_folder(&paths)?;
            let compression = match args.get("compression").filter(|c| !c.is_null()) {
                Some(c) => serde_json::from_value(c.clone()).map_err(|e| e.to_string())?,
                None => VIEW.lock().unwrap().dng_compression.unwrap_or_default(),
            };
            if state.converting.swap(true, Ordering::SeqCst) {
                return Err("A conversion is already running.".into());
            }
            let last = Mutex::new(convert::Progress::default());
            let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            convert::run(&exe, &files, compression, |p| {
                let _ = app.emit("convert-progress", p);
                crate::folder_changed(app);
                *last.lock().unwrap() = p.clone();
            });
            state.converting.store(false, Ordering::SeqCst);
            let p = last.into_inner().unwrap();
            let mut said = format!("Converted {} of {} to DNG; the raw files are in the Originals folder", p.done, plural(p.total, "file"));
            if !p.ai.is_empty() {
                said += &format!(". {} had AI edits Camera Raw must update", plural(p.ai.len(), "photo"));
            }
            did(app, said, &p.failed, false)
        }
        "image_processor" => {
            let paths = photos(args)?;
            block_on(crate::image_processor(paths.clone()))?;
            Ok(vec![text(format!("Photoshop's Image Processor opened with {} and is closed again.", plural(paths.len(), "photo")))])
        }
        "show" => {
            let paths: Vec<String> = args.get("paths").and_then(|p| serde_json::from_value(p.clone()).ok()).unwrap_or_default();
            let folder = args["folder"].as_str().map(PathBuf::from).or_else(|| paths.first().and_then(|p| Path::new(p).parent().map(Path::to_path_buf)));
            let folder = folder.filter(|f| f.is_dir()).ok_or("Pass a folder, or photos in one.")?;
            let _ = app.emit("mcp-show", json!({ "folder": folder, "paths": paths }));
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
            Ok(vec![text(format!("Index shows {} with {} selected.", folder.display(), plural(paths.len(), "photo")))])
        }
        _ => Err(format!("Unknown tool {name}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_protocol_is_answered_here_and_tools_by_call() {
        let init = answer(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } }), |_, _| unreachable!()).unwrap();
        assert_eq!((init["id"].clone(), init["result"]["protocolVersion"].as_str()), (json!(1), Some("2025-03-26")));
        assert!(answer(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), |_, _| unreachable!()).is_none());
        let list = answer(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), |_, _| unreachable!()).unwrap();
        let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"view_photos") && names.contains(&"set_settings") && !names.iter().any(|n| n.contains("delete")));
        let failed = answer(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "nope", "arguments": {} } }), |n, _| Err(format!("Unknown tool {n}."))).unwrap();
        assert_eq!((failed["result"]["isError"].clone(), failed["result"]["content"][0]["text"].as_str()), (json!(true), Some("Unknown tool nope.")));
        let unknown = answer(&json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/list" }), |_, _| unreachable!()).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
    }
}
