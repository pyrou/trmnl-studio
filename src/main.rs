mod devices;
mod ha;
mod render;
use axum::{
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    net::SocketAddr,
    path::{Path as FsPath, PathBuf},
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::sync::{Mutex, Semaphore};
#[derive(Clone, Serialize, Deserialize)]
struct Screen {
    id: String,
    name: String,
    script: String,
    enabled: bool,
    #[serde(default)]
    refresh_minutes: Option<u64>,
}
#[derive(Default, Serialize, Deserialize)]
struct Data {
    screens: Vec<Screen>,
}
#[derive(Deserialize)]
struct Options {
    base_url: String,
    #[serde(default = "minutes")]
    refresh_minutes: u64,
}
fn minutes() -> u64 {
    15
}
#[derive(Default)]
struct Playback {
    next: usize,
    current: Option<CurrentScreen>,
}
#[derive(Clone, Serialize)]
struct CurrentScreen {
    id: String,
    requested_at: u64,
}
struct App {
    dir: PathBuf,
    data: Mutex<Data>,
    playback: Mutex<Playback>,
    devices: Mutex<devices::Devices>,
    publish_gate: Arc<Mutex<()>>,
    render_gate: Arc<Semaphore>,
    token: String,
    options: Options,
    ha: ha::HomeAssistant,
}
fn fail(msg: impl ToString) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"error":msg.to_string()})),
    )
        .into_response()
}
fn save(dir: &FsPath, data: &Data) -> Result<(), String> {
    let temp = dir.join("screens.json.tmp");
    let bytes = serde_json::to_vec_pretty(data).map_err(|e| e.to_string())?;
    fs::write(&temp, bytes)
        .and_then(|_| fs::rename(temp, dir.join("screens.json")))
        .map_err(|e| e.to_string())
}
fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && !s.starts_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}
fn init(dir: &FsPath, templates: &FsPath) -> Result<Data, String> {
    fs::create_dir_all(dir.join("assets")).map_err(|e| e.to_string())?;
    let file = dir.join("screens.json");
    if file.exists() {
        return serde_json::from_slice(&fs::read(file).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string());
    }
    let mut data = Data::default();
    for (id, name) in [
        ("calendar", "Calendrier"),
        ("energy", "Énergie"),
        ("weather", "Météo"),
    ] {
        let script =
            fs::read_to_string(templates.join(format!("{id}.rhai"))).map_err(|e| e.to_string())?;
        data.screens.push(Screen {
            id: id.into(),
            name: name.into(),
            script,
            enabled: true,
            refresh_minutes: None,
        });
    }
    for item in fs::read_dir(templates.join("assets")).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let target = dir.join("assets").join(item.file_name());
        if !target.exists() {
            fs::copy(item.path(), target).map_err(|e| e.to_string())?;
        }
    }
    save(dir, &data)?;
    Ok(data)
}
fn token(dir: &FsPath) -> Result<String, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let p = dir.join("device_token");
    if !p.exists() {
        let mut b = [0u8; 24];
        rand::rngs::OsRng.fill_bytes(&mut b);
        let s: String = b.iter().map(|b| format!("{b:02x}")).collect();
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&p)
            .map_err(|e| e.to_string())?;
        f.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
    }
    fs::read_to_string(p)
        .map(|s| s.trim().to_owned())
        .map_err(|e| e.to_string())
}
async fn ingress_only(
    axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<SocketAddr>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if addr.ip().to_string() != "172.30.32.2"
        && !(addr.ip().is_loopback() && std::env::var("ALLOW_LOCAL_ADMIN").as_deref() == Ok("1"))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(request).await
}
async fn index() -> Html<&'static str> {
    Html(include_str!("index.html"))
}
async fn list(State(a): State<Arc<App>>) -> Json<Vec<Screen>> {
    Json(a.data.lock().await.screens.clone())
}
async fn settings(State(a): State<Arc<App>>) -> Json<serde_json::Value> {
    Json(json!({"default_refresh_minutes": a.options.refresh_minutes.max(5)}))
}
async fn list_devices(State(a): State<Arc<App>>) -> Json<Vec<devices::Device>> {
    Json(a.devices.lock().await.values().cloned().collect())
}
#[derive(Deserialize)]
struct DeviceName {
    name: String,
}
async fn rename_device(
    State(a): State<Arc<App>>,
    Path(id): Path<String>,
    Json(input): Json<DeviceName>,
) -> Response {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return fail("Nom d’appareil invalide");
    }
    let mut all = a.devices.lock().await;
    let Some(device) = all.get_mut(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    device.name = name.to_owned();
    let device = device.clone();
    if let Err(e) = devices::save(&a.dir, &all) {
        return fail(e);
    }
    drop(all);
    publish_device(a, device);
    StatusCode::NO_CONTENT.into_response()
}
fn publish_device(a: Arc<App>, device: devices::Device) {
    tokio::spawn(async move {
        let _gate = a.publish_gate.lock().await;
        let Some(device) = a.devices.lock().await.get(&device.id).cloned() else {
            return;
        };
        let ha = a.ha.clone();
        if let Ok(Err(e)) =
            tokio::task::spawn_blocking(move || devices::publish(&ha, &device)).await
        {
            eprintln!("[Appareils] Publication MQTT impossible : {e}");
        }
    });
}
async fn current_screen(State(a): State<Arc<App>>) -> Json<Option<CurrentScreen>> {
    Json(a.playback.lock().await.current.clone())
}
async fn update(State(a): State<Arc<App>>, Json(screens): Json<Vec<Screen>>) -> Response {
    if screens.len() > 100 {
        return fail("Trop d'écrans");
    }
    let mut ids = std::collections::HashSet::new();
    for s in &screens {
        if !valid_name(&s.id)
            || !ids.insert(s.id.clone())
            || s.name.trim().is_empty()
            || s.refresh_minutes.is_some_and(|v| !(5..=1440).contains(&v))
            || s.script.len() > 200_000
        {
            return fail("Écran invalide ou identifiant en double");
        }
    }
    let mut data = a.data.lock().await;
    let new = Data { screens };
    if let Err(e) = save(&a.dir, &new) {
        return fail(e);
    }
    *data = new;
    StatusCode::NO_CONTENT.into_response()
}
async fn assets(State(a): State<Arc<App>>) -> Response {
    match fs::read_dir(a.dir.join("assets")) {
        Ok(rd) => {
            let mut files: Vec<String> = rd
                .filter_map(|x| x.ok())
                .filter_map(|x| x.file_name().into_string().ok())
                .collect();
            files.sort();
            Json(files).into_response()
        }
        Err(e) => fail(e),
    }
}
async fn asset_image(State(a): State<Arc<App>>, Path(name): Path<String>) -> Response {
    if !valid_name(&name) || !name.to_lowercase().ends_with(".png") {
        return StatusCode::NOT_FOUND.into_response();
    }
    match fs::read(a.dir.join("assets").join(name)) {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
async fn upload(State(a): State<Arc<App>>, mut multipart: Multipart) -> Response {
    while let Ok(Some(field)) = multipart.next_field().await {
        let Some(name) = field.file_name().map(str::to_owned) else {
            continue;
        };
        if !valid_name(&name)
            || !(["png", "ttf", "otf"]
                .iter()
                .any(|ext| name.to_lowercase().ends_with(&format!(".{ext}"))))
        {
            return fail("Nom ou type de fichier invalide");
        }
        let bytes = match field.bytes().await {
            Ok(b) => b,
            Err(e) => return fail(e),
        };
        if bytes.len() > 8_000_000 {
            return fail("Fichier trop volumineux (8 Mo maximum)");
        }
        if name.to_lowercase().ends_with(".png")
            && image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).is_err()
        {
            return fail("PNG invalide");
        }
        if !name.to_lowercase().ends_with(".png")
            && fontdue::Font::from_bytes(bytes.to_vec(), fontdue::FontSettings::default()).is_err()
        {
            return fail("Police invalide");
        }
        let path = a.dir.join("assets").join(name);
        if path.exists() {
            return fail("Ce fichier existe déjà");
        }
        if let Err(e) = fs::write(path, bytes) {
            return fail(e);
        }
        return StatusCode::NO_CONTENT.into_response();
    }
    fail("Fichier manquant")
}
async fn remove_asset(State(a): State<Arc<App>>, Path(name): Path<String>) -> Response {
    if !valid_name(&name) {
        return fail("Nom invalide");
    }
    match fs::remove_file(a.dir.join("assets").join(name)) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => fail(e),
    }
}
async fn preview(State(a): State<Arc<App>>, Json(body): Json<serde_json::Value>) -> Response {
    let Some(script) = body["script"].as_str() else {
        return fail("Script manquant");
    };
    if script.len() > 200_000 {
        return fail("Script trop volumineux");
    }
    render_image(a, script.to_owned()).await
}
async fn render_image(a: Arc<App>, script: String) -> Response {
    let permit = match Arc::clone(&a.render_gate).acquire_owned().await {
        Ok(permit) => permit,
        Err(e) => return fail(e),
    };
    let dir = a.dir.clone();
    let ha = a.ha.clone();
    match tokio::task::spawn_blocking(move || {
        // Keep the permit until the blocking work ends, even if the client disconnects.
        let _permit = permit;
        render::render(&script, &dir, ha)
    })
    .await
    {
        Ok(Ok(b)) => Response::builder()
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CACHE_CONTROL, "no-store")
            .body(Body::from(b))
            .unwrap(),
        Ok(Err(e)) => fail(e),
        Err(e) => fail(e),
    }
}
async fn setup(State(a): State<Arc<App>>) -> Json<serde_json::Value> {
    Json(
        json!({"status":200,"api_key":a.token,"friendly_id":"trmnl-studio","image_url":format!("{}/screen/current.png",a.options.base_url.trim_end_matches('/')),"message":""}),
    )
}
async fn device_request_log(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let started = Instant::now();
    let method = request.method().to_string();
    // Do not log query strings, credentials, device IDs or arbitrary headers.
    let path = request.uri().path().to_owned();
    let metadata: serde_json::Map<String, serde_json::Value> = [
        "update-source",
        "fw-version",
        "model",
        "image-cached",
        "width",
        "height",
        "special_function",
    ]
    .into_iter()
    .filter_map(|name| {
        let value = request.headers().get(name)?.to_str().ok()?;
        if value.len() > 64
            || !value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || " ._-".contains(c))
        {
            return None;
        }
        Some((name.to_owned(), json!(value)))
    })
    .collect();
    let response = next.run(request).await;
    eprintln!(
        "[BYOS] {}",
        json!({"method": method, "path": path, "status": response.status().as_u16(), "duration_ms": started.elapsed().as_millis(), "device": metadata})
    );
    response
}

async fn device_logs(body: Bytes) -> StatusCode {
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&body) {
        if let Some(logs) = value.get("logs").and_then(|v| v.as_array()) {
            // Firmware messages may include headers, URLs or screen contents.
            let errors = logs
                .iter()
                .filter(|entry| {
                    matches!(
                        entry.get("level").and_then(|v| v.as_str()),
                        Some("error" | "fatal")
                    )
                })
                .count();
            let wake_reasons: Vec<_> = logs
                .iter()
                .filter_map(|entry| entry.get("wake_reason").and_then(|v| v.as_i64()))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            eprintln!(
                "[BYOS appareil] {}",
                json!({"entries": logs.len(), "errors": errors, "wake_reasons": wake_reasons})
            );
        }
    }
    StatusCode::NO_CONTENT
}
async fn display(State(a): State<Arc<App>>, h: HeaderMap) -> Response {
    let given = h
        .get("Access-Token")
        .and_then(|x| x.to_str().ok())
        .unwrap_or("");
    if !bool::from(given.as_bytes().ct_eq(a.token.as_bytes())) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    {
        let mut all = a.devices.lock().await;
        if let Some(device) = devices::observe(&mut all, &h) {
            if let Err(e) = devices::save(&a.dir, &all) {
                eprintln!("[Appareils] Enregistrement impossible : {e}");
            }
            publish_device(a.clone(), device);
        }
    }
    let screens: Vec<_> = a
        .data
        .lock()
        .await
        .screens
        .iter()
        .filter(|s| s.enabled)
        .cloned()
        .collect();
    if screens.is_empty() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":"Aucun écran actif"})),
        )
            .into_response();
    }
    let mut playback = a.playback.lock().await;
    let rewind = h.get("special_function").and_then(|v| v.to_str().ok()) == Some("rewind");
    let index = if rewind {
        playback
            .current
            .as_ref()
            .and_then(|current| screens.iter().position(|s| s.id == current.id))
            .map(|i| (i + screens.len() - 1) % screens.len())
            .unwrap_or(0)
    } else {
        playback.next % screens.len()
    };
    let s = &screens[index];
    playback.next = (index + 1) % screens.len();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    playback.current = Some(CurrentScreen {
        id: s.id.clone(),
        requested_at: stamp,
    });
    eprintln!(
        "[BYOS] écran sélectionné id={:?} position={}/{}",
        s.id,
        index + 1,
        screens.len()
    );
    let mut result = json!({"status":0,"image_url":format!("{}/screen/{}.png?v={stamp}",a.options.base_url.trim_end_matches('/'),s.id),"filename":format!("{}-{stamp}.png",s.id),"refresh_rate":s.refresh_minutes.unwrap_or(a.options.refresh_minutes.max(5))*60,"update_firmware":false,"reset_firmware":false});
    if rewind {
        result["action"] = json!("guest_mode");
    }
    Json(result).into_response()
}
async fn screen(State(a): State<Arc<App>>, Path(id): Path<String>) -> Response {
    let id = id.strip_suffix(".png").unwrap_or("");
    let s = {
        let data = a.data.lock().await;
        if id == "current" {
            data.screens.iter().find(|s| s.enabled).cloned()
        } else {
            data.screens
                .iter()
                .find(|s| s.id == id && s.enabled)
                .cloned()
        }
    };
    match s {
        Some(s) => render_image(a, s.script).await,
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::var("DATA_DIR").unwrap_or("/data".into()));
    let templates = PathBuf::from(
        std::env::var("TEMPLATES_DIR").unwrap_or("/usr/share/trmnl-studio/templates".into()),
    );
    let options: Options = serde_json::from_slice(&fs::read(
        std::env::var("OPTIONS_PATH").unwrap_or("/data/options.json".into()),
    )?)?;
    let data = init(&dir, &templates)?;
    let app = Arc::new(App {
        token: token(&dir)?,
        dir: dir.clone(),
        data: Mutex::new(data),
        playback: Mutex::new(Playback::default()),
        devices: Mutex::new(devices::load(&dir)?),
        publish_gate: Arc::new(Mutex::new(())),
        render_gate: Arc::new(Semaphore::new(1)),
        options,
        ha: ha::HomeAssistant::new()?,
    });
    let publisher = app.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(300));
        loop {
            interval.tick().await;
            let known: Vec<_> = publisher.devices.lock().await.values().cloned().collect();
            for device in known {
                publish_device(publisher.clone(), device);
            }
        }
    });
    let admin = Router::new()
        .route("/", get(index))
        .route("/api/screens", get(list).put(update))
        .route("/api/devices", get(list_devices))
        .route("/api/devices/{id}", axum::routing::put(rename_device))
        .route("/api/current-screen", get(current_screen))
        .route("/api/settings", get(settings))
        .route("/api/preview", post(preview))
        .route("/api/assets", get(assets).post(upload))
        .route("/api/assets/{name}", get(asset_image).delete(remove_asset))
        .layer(DefaultBodyLimit::max(9_000_000))
        .layer(axum::middleware::from_fn(ingress_only))
        .with_state(app.clone());
    let device = Router::new()
        .route("/api/setup", get(setup))
        .route("/api/display", get(display))
        .route("/api/log", post(device_logs))
        .route("/screen/{id}", get(screen))
        .layer(axum::middleware::from_fn(device_request_log))
        .with_state(app);
    let admin_listener = tokio::net::TcpListener::bind("0.0.0.0:8104").await?;
    let device_listener = tokio::net::TcpListener::bind("0.0.0.0:8105").await?;
    tokio::try_join!(
        axum::serve(
            admin_listener,
            admin.into_make_service_with_connect_info::<SocketAddr>()
        ),
        axum::serve(device_listener, device)
    )?;
    Ok(())
}

#[cfg(test)]
mod playback_tests {
    use super::*;

    #[tokio::test]
    async fn current_screen_follows_authenticated_display_requests() {
        let screen = |id: &str, enabled| Screen {
            id: id.into(),
            name: id.into(),
            script: String::new(),
            enabled,
            refresh_minutes: None,
        };
        let app = Arc::new(App {
            dir: PathBuf::new(),
            data: Mutex::new(Data {
                screens: vec![
                    screen("one", true),
                    screen("disabled", false),
                    screen("two", true),
                ],
            }),
            playback: Mutex::new(Playback::default()),
            devices: Mutex::new(devices::Devices::new()),
            publish_gate: Arc::new(Mutex::new(())),
            render_gate: Arc::new(Semaphore::new(1)),
            token: "test-token".into(),
            options: Options {
                base_url: "http://localhost".into(),
                refresh_minutes: 15,
            },
            ha: ha::HomeAssistant::new().unwrap(),
        });
        assert!(current_screen(State(app.clone())).await.0.is_none());
        assert_eq!(
            display(State(app.clone()), HeaderMap::new()).await.status(),
            StatusCode::UNAUTHORIZED
        );
        assert!(current_screen(State(app.clone())).await.0.is_none());
        let mut headers = HeaderMap::new();
        let legacy: Screen = serde_json::from_value(
            json!({"id":"legacy","name":"Ancien","script":"","enabled":true}),
        )
        .unwrap();
        assert_eq!(legacy.refresh_minutes, None);
        let mut invalid = legacy.clone();
        invalid.refresh_minutes = Some(4);
        assert_eq!(
            update(State(app.clone()), Json(vec![invalid]))
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
        headers.insert("Access-Token", "test-token".parse().unwrap());
        app.data.lock().await.screens[2].refresh_minutes = Some(30);
        let response = display(State(app.clone()), headers.clone()).await;
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["refresh_rate"], 900);
        let first = current_screen(State(app.clone())).await.0.unwrap();
        assert_eq!(first.id, "one");
        assert!(first.requested_at > 0);
        let response = display(State(app.clone()), headers.clone()).await;
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["refresh_rate"], 1800);
        assert_eq!(
            current_screen(State(app.clone())).await.0.unwrap().id,
            "two"
        );
        let mut rewind_headers = headers.clone();
        rewind_headers.insert("special_function", "rewind".parse().unwrap());
        let response = display(State(app.clone()), rewind_headers).await;
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["action"], "guest_mode");
        assert_eq!(
            current_screen(State(app.clone())).await.0.unwrap().id,
            "one"
        );
        display(State(app.clone()), headers.clone()).await;
        assert_eq!(
            current_screen(State(app.clone())).await.0.unwrap().id,
            "two"
        );
        app.data.lock().await.screens.clear();
        assert_eq!(
            display(State(app.clone()), headers).await.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(current_screen(State(app)).await.0.unwrap().id, "two");
    }
}
