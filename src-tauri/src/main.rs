#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adapters;
mod config;
mod platform;
mod quota;
mod server;
mod skins;
mod state;

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WebviewWindow,
};
use tauri_plugin_dialog::DialogExt;

use adapters::{
    antigravity, claude, codex, deepseek,
    logs::{LogAdapter, LogSession, LogStatus},
    mock::{MockAction, MockAdapter, MockRequest},
    AdapterEvent, AgentAdapter,
};
use config::Config;
use platform::{FocusResult, PlatformOps, WindowHint};
use skins::{Skin, SkinLibrary};
use state::{Pet, Task, TaskManager};

#[cfg(target_os = "linux")]
use platform::linux_instance as instance;
#[cfg(target_os = "windows")]
use platform::windows_instance as instance;

const SNAPSHOT_EVENT: &str = "mopet:snapshot";

struct AppState {
    data_dir: PathBuf,
    bundled_skins: Option<PathBuf>,
    dev_assets: Option<PathBuf>,
    platform: Box<dyn PlatformOps>,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    instance_cleanup: Mutex<Option<instance::InstanceCleanup>>,
    #[cfg(target_os = "windows")]
    overlay_input: std::sync::Arc<platform::windows_overlay::OverlayInput>,
    runtime: Mutex<Runtime>,
    quota_poller: quota::Poller,
}

struct Runtime {
    config: Config,
    skins: SkinLibrary,
    tasks: TaskManager,
    mock: MockAdapter,
    suppress_pets: bool,
    adapters: AdapterStatus,
    quotas: quota::Quotas,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    config: Config,
    skins: Vec<Skin>,
    tasks: Vec<Task>,
    pets: Vec<Pet>,
    suppress_pets: bool,
    autostart: bool,
    adapters: AdapterStatus,
    quotas: quota::Quotas,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdapterStatus {
    antigravity: SourceStatus,
    codex: SourceStatus,
    claude: SourceStatus,
    deepseek: SourceStatus,
    http_address: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize)]
struct SourceStatus {
    status: LogStatus,
    active: usize,
}

impl Runtime {
    fn snapshot(&self, autostart: bool) -> Snapshot {
        Snapshot {
            config: self.config.clone(),
            skins: self.skins.skins().to_vec(),
            tasks: self.tasks.tasks().cloned().collect(),
            pets: self.tasks.visible_pets(&self.config, &self.skins),
            suppress_pets: self.suppress_pets,
            autostart,
            adapters: self.adapters.clone(),
            quotas: self.quotas.clone(),
        }
    }

    fn publish(&self, app: &AppHandle, autostart: bool) -> Result<(), String> {
        app.emit(SNAPSHOT_EVENT, self.snapshot(autostart))
            .map_err(string_error)
    }

    fn apply_event(&mut self, event: AdapterEvent) -> bool {
        match event {
            AdapterEvent::Upsert(task) => self.tasks.apply(*task, &self.config, &self.skins),
            AdapterEvent::Remove(id) => self.tasks.remove(&id),
        }
    }

    fn submit_mock(&mut self, request: MockRequest) -> Result<(), String> {
        self.mock.submit(request, &self.tasks)?;
        while let Some(event) = self.mock.next_event() {
            self.apply_event(event);
        }
        Ok(())
    }
}

fn string_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn allow_skin_files(app: &AppHandle, skins: &SkinLibrary) -> Result<(), String> {
    let scope = app.asset_protocol_scope();
    for skin in skins.skins() {
        for path in [
            &skin.frames.idle,
            &skin.frames.work,
            &skin.frames.wait,
            &skin.frames.xd,
            &skin.frames.grin,
        ] {
            scope.allow_file(path).map_err(string_error)?;
        }
    }
    Ok(())
}

#[tauri::command]
fn get_snapshot(state: State<'_, AppState>) -> Result<Snapshot, String> {
    let autostart = state.platform.autostart_enabled();
    Ok(state.runtime.lock().map_err(string_error)?.snapshot(autostart))
}

fn merge_patch(target: &mut Value, patch: Value) {
    match (target, patch) {
        (Value::Object(target), Value::Object(patch)) => {
            for (key, value) in patch {
                merge_patch(target.entry(key).or_insert(Value::Null), value);
            }
        }
        (target, patch) => *target = patch,
    }
}

#[tauri::command]
fn update_config(app: AppHandle, state: State<'_, AppState>, patch: Value) -> Result<(), String> {
    let mut runtime = state.runtime.lock().map_err(string_error)?;
    let mut value = serde_json::to_value(&runtime.config).map_err(string_error)?;
    merge_patch(&mut value, patch);
    let mut config: Config = serde_json::from_value(value).map_err(string_error)?;
    config.normalize();
    config
        .save(&state.data_dir.join("config.json"))
        .map_err(string_error)?;
    if runtime.config.mock_enabled && !config.mock_enabled {
        runtime.submit_mock(MockRequest {
            action: MockAction::Clear,
            agent_id: None,
            task_id: None,
            window_hint: None,
        })?;
    }
    state.quota_poller.configure(&config);
    quota::reconcile(&config, &mut runtime.quotas);
    runtime.config = config;
    runtime.publish(&app, state.platform.autostart_enabled())
}

#[tauri::command]
fn refresh_quotas(state: State<'_, AppState>) -> bool {
    state.quota_poller.request()
}

#[tauri::command]
fn swap_agents(
    app: AppHandle,
    state: State<'_, AppState>,
    from: String,
    to: String,
) -> Result<(), String> {
    let mut runtime = state.runtime.lock().map_err(string_error)?;
    let mut config = runtime.config.clone();
    if config.swap_agents(&from, &to) {
        config
            .save(&state.data_dir.join("config.json"))
            .map_err(string_error)?;
        runtime.config = config;
        runtime.publish(&app, state.platform.autostart_enabled())?;
    }
    Ok(())
}

#[tauri::command]
fn swap_tasks(
    app: AppHandle,
    state: State<'_, AppState>,
    from: String,
    to: String,
) -> Result<(), String> {
    let mut runtime = state.runtime.lock().map_err(string_error)?;
    if runtime.tasks.swap_tasks(&from, &to) {
        runtime.publish(&app, state.platform.autostart_enabled())?;
    }
    Ok(())
}

#[tauri::command]
fn set_autostart(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, String> {
    state.platform.set_autostart(enabled)?;
    let actual = state.platform.autostart_enabled();
    let runtime = state.runtime.lock().map_err(string_error)?;
    runtime.publish(&app, actual)?;
    Ok(actual)
}

#[tauri::command]
fn set_dock(
    app: AppHandle,
    state: State<'_, AppState>,
    edge: String,
    position: f64,
) -> Result<(), String> {
    update_config(
        app,
        state,
        serde_json::json!({ "dock": { "edge": edge, "position": position } }),
    )
}

#[tauri::command]
fn reset_quotes(
    app: AppHandle,
    state: State<'_, AppState>,
    agent_id: String,
) -> Result<(), String> {
    if !config::AGENTS.contains(&agent_id.as_str()) {
        return Err("未知的 Agent".into());
    }
    let quotes = config::default_agent(&agent_id).quotes;
    update_config(
        app,
        state,
        serde_json::json!({ "agents": { (agent_id): { "quotes": quotes } } }),
    )
}

#[derive(Deserialize)]
struct InputRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[cfg(target_os = "linux")]
fn apply_input_regions(
    window: &WebviewWindow,
    regions: &[InputRect],
    viewport_width: u32,
    viewport_height: u32,
) -> Result<(), String> {
    use gtk::prelude::WidgetExt;
    let gtk_window = window.gtk_window().map_err(string_error)?;
    let surface = gtk_window.window().ok_or("桌宠窗口尚未创建")?;
    let region = gtk::cairo::Region::create();
    // WebKit CSS pixels can differ from GDK logical pixels with fractional scaling.
    let scale_x = f64::from(surface.width()) / f64::from(viewport_width.max(1));
    let scale_y = f64::from(surface.height()) / f64::from(viewport_height.max(1));
    for rect in regions {
        if rect.width > 0 && rect.height > 0 {
            let x = (f64::from(rect.x) * scale_x).floor() as i32;
            let y = (f64::from(rect.y) * scale_y).floor() as i32;
            let right = (f64::from(rect.x.saturating_add(rect.width)) * scale_x).ceil() as i32;
            let bottom = (f64::from(rect.y.saturating_add(rect.height)) * scale_y).ceil() as i32;
            region
                .union_rectangle(&gtk::cairo::RectangleInt::new(
                    x,
                    y,
                    right.saturating_sub(x),
                    bottom.saturating_sub(y),
                ))
                .map_err(string_error)?;
        }
    }
    surface.input_shape_combine_region(&region, 0, 0);
    Ok(())
}

#[tauri::command]
fn set_input_regions(
    window: WebviewWindow,
    regions: Vec<InputRect>,
    viewport_width: u32,
    viewport_height: u32,
) -> Result<(), String> {
    if window.label() != "overlay" {
        return Err("仅桌宠窗口可以设置透明区".into());
    }
    #[cfg(target_os = "linux")]
    return apply_input_regions(&window, &regions, viewport_width, viewport_height);
    #[cfg(target_os = "windows")]
    {
        window.state::<AppState>().overlay_input.set_regions(
            regions,
            viewport_width,
            viewport_height,
        );
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    return window
        .set_ignore_cursor_events(regions.is_empty())
        .map_err(string_error);
}

#[tauri::command]
async fn focus_task(app: AppHandle, task_id: String) -> Result<FocusResult, String> {
    focus_target(app, move |runtime| {
        let task = runtime.tasks.get(&task_id)?;
        let mut hint = task.window_hint.clone().unwrap_or_default();
        hint.agent_id = Some(task.agent_id.clone());
        hint.cli = task.source == "cli";
        if task.source == "desktop" && task.agent_id == "codex" {
            hint.desktop_conversation_id = task.task_id.strip_prefix("codex:").map(str::to_owned);
        }
        hint.project_name = Some(task.project_name.clone());
        if !hint.cli && hint.title.is_none() {
            hint.title = Some(task.title.clone());
        }
        Some(hint)
    })
    .await
}

#[tauri::command]
async fn focus_agent(app: AppHandle, agent_id: String) -> Result<FocusResult, String> {
    focus_target(app, move |runtime| {
        runtime
            .config
            .agents
            .contains_key(&agent_id)
            .then_some(WindowHint {
                agent_id: Some(agent_id),
                ..Default::default()
            })
    })
    .await
}

async fn focus_target(
    app: AppHandle,
    target: impl FnOnce(&Runtime) -> Option<WindowHint> + Send + 'static,
) -> Result<FocusResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let hint = {
            let runtime = state.runtime.lock().map_err(string_error)?;
            let Some(mut hint) = target(&runtime) else {
                return Ok(FocusResult::unavailable("该任务或 Agent 已不可用。"));
            };
            if let Some(agent) = hint
                .agent_id
                .as_ref()
                .and_then(|id| runtime.config.agents.get(id))
            {
                hint.terminal_match = Some(agent.terminal_match.clone());
                hint.launch_command = Some(agent.launch_command.clone());
            }
            hint
        };
        Ok(state.platform.focus_window(&hint))
    })
    .await
    .map_err(string_error)?
}

#[tauri::command]
fn dismiss_task(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
    started_at: Option<u64>,
) -> Result<(), String> {
    let mut runtime = state.runtime.lock().map_err(string_error)?;
    if started_at.is_none()
        || runtime
            .tasks
            .get(&task_id)
            .is_some_and(|task| Some(task.started_at) == started_at)
    {
        runtime.tasks.dismiss(&task_id);
    }
    runtime.publish(&app, state.platform.autostart_enabled())
}

#[tauri::command]
fn mock_event(
    app: AppHandle,
    state: State<'_, AppState>,
    action: MockAction,
    agent_id: Option<String>,
    task_id: Option<String>,
    pid: Option<u32>,
    title: Option<String>,
) -> Result<(), String> {
    let mut runtime = state.runtime.lock().map_err(string_error)?;
    if !runtime.config.mock_enabled {
        return Err("请先在控制台启用模拟适配器".into());
    }
    let window_hint = (pid.is_some()
        || title.as_ref().is_some_and(|title| !title.trim().is_empty()))
    .then_some(WindowHint {
        pid,
        title,
        ..Default::default()
    });
    runtime.submit_mock(MockRequest {
        action,
        agent_id,
        task_id,
        window_hint,
    })?;
    runtime.publish(&app, state.platform.autostart_enabled())
}

#[tauri::command]
fn import_skin(app: AppHandle, agent_id: String) {
    let dialog = app.dialog().file();
    let dialog = if let Some(console) = app.get_webview_window("console") {
        dialog.set_parent(&console)
    } else {
        dialog
    };
    dialog.pick_folder(move |selection| {
        let Some(path) = selection.and_then(|path| path.into_path().ok()) else {
            return;
        };
        let result = add_skin(&app, &agent_id, &path);
        if let Err(error) = result {
            let _ = app.emit_to("console", "mopet:skin-error", error);
        }
    });
}

fn add_skin(app: &AppHandle, agent_id: &str, path: &Path) -> Result<(), String> {
    let state = app.state::<AppState>();
    let user_skins = state.data_dir.join("skins");
    skins::import_skin(&user_skins, agent_id, path).map_err(string_error)?;
    let library = SkinLibrary::scan(
        &user_skins,
        state.bundled_skins.as_deref(),
        state.dev_assets.as_deref(),
    );
    allow_skin_files(app, &library)?;
    let mut runtime = state.runtime.lock().map_err(string_error)?;
    runtime.skins = library;
    runtime.publish(app, state.platform.autostart_enabled())
}

#[tauri::command]
fn open_console(app: AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("console")
        .ok_or("控制台窗口不可用")?;
    window.unminimize().map_err(string_error)?;
    window.show().map_err(string_error)?;
    window.set_focus().map_err(string_error)?;
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(runtime) = state.runtime.lock() {
            let _ = runtime.publish(&app, state.platform.autostart_enabled());
        }
        let raise_app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            if let Some(state) = raise_app.try_state::<AppState>() {
                state.platform.raise_own_window("总控制台");
            }
        });
    }
    Ok(())
}

#[tauri::command]
fn size_console(window: WebviewWindow, pixel_ratio: f64) -> Result<(), String> {
    if window.label() != "console" || !pixel_ratio.is_finite() {
        return Err("无效的控制台尺寸请求".into());
    }
    let Some(monitor) = window.primary_monitor().map_err(string_error)? else {
        return Ok(());
    };
    let area = monitor.work_area().size;
    let ratio = pixel_ratio.clamp(0.75, 4.0);
    let size = |width: f64, height: f64| {
        tauri::PhysicalSize::new(
            ((width * ratio).round() as u32).min(area.width),
            ((height * ratio).round() as u32).min(area.height),
        )
    };
    window
        .set_min_size(Some(size(660.0, 440.0)))
        .map_err(string_error)?;
    window.set_size(size(760.0, 520.0)).map_err(string_error)?;
    window.center().map_err(string_error)
}

fn configure_overlay(overlay: &WebviewWindow) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(monitor) = overlay.primary_monitor()? {
        let area = monitor.work_area();
        overlay.set_size(area.size)?;
        overlay.set_position(area.position)?;
    }
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::{GtkWindowExt, WidgetExt};
        let gtk_window = overlay.gtk_window()?;
        gtk_window.set_type_hint(gtk::gdk::WindowTypeHint::Dock);
        gtk_window.set_focus_on_map(false);
        gtk_window.stick();
        gtk_window.realize();
        apply_input_regions(overlay, &[], 1, 1)?;
    }
    #[cfg(target_os = "windows")]
    platform::windows_overlay::configure(
        overlay,
        overlay.state::<AppState>().overlay_input.clone(),
    )?;
    #[cfg(not(target_os = "windows"))]
    overlay.show()?;
    Ok(())
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "打开 MoPet 总控制台", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 MoPet", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    TrayIconBuilder::with_id("mopet")
        .icon(
            app.default_window_icon()
                .ok_or(tauri::Error::AssetNotFound("icons/icon.png".into()))?
                .clone(),
        )
        .tooltip("MoPet")
        .menu(&menu)
        .show_menu_on_left_click(cfg!(target_os = "linux"))
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => {
                let _ = open_console(app.clone());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                let _ = open_console(tray.app_handle().clone());
            }
        })
        .build(app)?;
    Ok(())
}

fn user_home() -> PathBuf {
    std::env::var_os(if cfg!(target_os = "windows") {
        "USERPROFILE"
    } else {
        "HOME"
    })
    .map(PathBuf::from)
    .unwrap_or_default()
}

fn start_quota_poller(app: AppHandle) {
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        state
            .quota_poller
            .run(&user_home(), |generation, id, result| {
                let Ok(mut runtime) = state.runtime.lock() else {
                    return;
                };
                if !state.quota_poller.current(generation) {
                    return;
                }
                let result = quota::merge_result(runtime.quotas.get(id), result, state::now_ms());
                if runtime.quotas.get(id) != Some(&result) {
                    runtime.quotas.insert(id.into(), result);
                    let _ = runtime.publish(&app, state.platform.autostart_enabled());
                }
            });
    });
}

fn start_adapters(app: AppHandle) {
    let home = user_home();
    let now = state::now_ms();
    let http_app = app.clone();
    let http_address = server::start(move |event| {
        let state = http_app.state::<AppState>();
        if let Ok(mut runtime) = state.runtime.lock() {
            if runtime.apply_event(event) {
                let _ = runtime.publish(&http_app, state.platform.autostart_enabled());
            }
        };
    })
    .ok()
    .map(|address| format!("http://{address}"));
    if let Ok(mut runtime) = app.state::<AppState>().runtime.lock() {
        runtime.adapters.http_address = http_address;
        let _ = runtime.publish(&app, app.state::<AppState>().platform.autostart_enabled());
    }
    start_log_adapter(app.clone(), antigravity::adapter(&home, now), |status| {
        &mut status.antigravity
    });
    start_log_adapter(
        app.clone(),
        LogAdapter::<codex::Codex>::new(
            codex::session_root(&home),
            codex::locate,
            now,
        ),
        |status| &mut status.codex,
    );
    start_log_adapter(
        app.clone(),
        LogAdapter::<claude::Claude>::new(claude::root(&home), claude::locate, now),
        |status| &mut status.claude,
    );
    start_log_adapter(
        app,
        LogAdapter::<deepseek::DeepSeek>::new(deepseek::root(&home), deepseek::locate, now),
        |status| &mut status.deepseek,
    );
}

fn start_log_adapter<S: LogSession + Send + 'static>(
    app: AppHandle,
    mut adapter: LogAdapter<S>,
    status_field: fn(&mut AdapterStatus) -> &mut SourceStatus,
) {
    std::thread::spawn(move || loop {
        let events = adapter.poll(state::now_ms(), |tasks| {
            #[cfg(target_os = "linux")]
            platform::process::bind_cli(tasks);
            #[cfg(target_os = "windows")]
            platform::bind_cli(tasks);
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            let _ = tasks;
        });
        let status = SourceStatus {
            status: adapter.status,
            active: adapter.active_count(),
        };
        {
            let state = app.state::<AppState>();
            let Ok(mut runtime) = state.runtime.lock() else {
                break;
            };
            let field = status_field(&mut runtime.adapters);
            let mut changed = *field != status;
            *field = status;
            for event in events {
                changed |= runtime.apply_event(event);
            }
            if changed {
                let _ = runtime.publish(&app, state.platform.autostart_enabled());
            }
        }
        std::thread::sleep(Duration::from_millis(1600));
    });
}

fn start_maintenance(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(750));
        let state = app.state::<AppState>();
        let Ok(runtime) = state.runtime.lock() else {
            break;
        };
        let hide_fullscreen = runtime.config.dock.hide_fullscreen;
        drop(runtime);
        let suppress = hide_fullscreen && state.platform.fullscreen_active();
        #[cfg(target_os = "windows")]
        state.overlay_input.suppress(suppress);
        let Ok(mut runtime) = state.runtime.lock() else {
            break;
        };
        let expired = runtime.tasks.expire(state::now_ms());
        if expired || runtime.suppress_pets != suppress {
            runtime.suppress_pets = suppress;
            let _ = runtime.publish(&app, state.platform.autostart_enabled());
        }
    });
}

fn main() {
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let instance_guard = {
        let data_dir = config::data_dir().expect("无法定位 MoPet 配置目录");
        match instance::acquire_or_signal(&data_dir) {
            Ok(instance::InstanceLock::Primary(guard)) => Some(guard),
            Ok(instance::InstanceLock::Secondary) => return,
            Err(error) => {
                eprintln!("MoPet 单实例保护初始化失败：{error}");
                None
            }
        }
    };
    #[cfg(target_os = "linux")]
    {
        let session = std::env::var("XDG_SESSION_TYPE");
        let x11 = std::env::var("GDK_BACKEND").is_ok_and(|backend| backend == "x11")
            || session.is_ok_and(|kind| kind == "x11")
            || (std::env::var_os("DISPLAY").is_some()
                && std::env::var_os("WAYLAND_DISPLAY").is_none());
        if x11 && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
            // Set before GTK/WebKit initialization. DMABUF presentation halved the frame
            // rate of the transparent overlay on GNOME X11 at 1.6x scale.
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            update_config,
            refresh_quotas,
            swap_agents,
            swap_tasks,
            set_autostart,
            set_dock,
            reset_quotes,
            set_input_regions,
            focus_task,
            focus_agent,
            dismiss_task,
            mock_event,
            import_skin,
            open_console,
            size_console
        ])
        .setup(move |app| {
            let data_dir = config::data_dir()?;
            let bundled_skins = app
                .path()
                .resource_dir()
                .ok()
                .map(|dir| dir.join("skins"));
            let dev_assets = cfg!(debug_assertions)
                .then(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets"));
            let config = Config::load(&data_dir.join("config.json"))?;
            let quota_poller = quota::Poller::new(&config);
            let mut quotas = quota::Quotas::new();
            quota::reconcile(&config, &mut quotas);
            let skins = SkinLibrary::scan(
                &data_dir.join("skins"),
                bundled_skins.as_deref(),
                dev_assets.as_deref(),
            );
            allow_skin_files(app.handle(), &skins)?;
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            let instance_cleanup = instance_guard.map(|guard| {
                let wake_handle = app.handle().clone();
                guard.spawn_wake_listener(move || {
                    let app_handle = wake_handle.clone();
                    let _ = wake_handle.run_on_main_thread(move || {
                        let _ = open_console(app_handle);
                    });
                })
            });
            app.manage(AppState {
                data_dir,
                bundled_skins,
                dev_assets,
                platform: platform::current(),
                quota_poller,
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                instance_cleanup: Mutex::new(instance_cleanup),
                #[cfg(target_os = "windows")]
                overlay_input: Default::default(),
                runtime: Mutex::new(Runtime {
                    config,
                    skins,
                    tasks: TaskManager::default(),
                    mock: MockAdapter::default(),
                    suppress_pets: false,
                    adapters: AdapterStatus::default(),
                    quotas,
                }),
            });
            setup_tray(app.handle())?;
            if let Some(console) = app.get_webview_window("console") {
                let settings = console.clone();
                console.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = settings.hide();
                    }
                });
            }
            if let Some(overlay) = app.get_webview_window("overlay") {
                configure_overlay(&overlay)?;
            }
            start_adapters(app.handle().clone());
            start_quota_poller(app.handle().clone());
            start_maintenance(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("MoPet 无法启动")
        .run(|app_handle, event| {
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            if let tauri::RunEvent::Exit = event {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    if let Ok(mut cleanup) = state.instance_cleanup.lock() {
                        cleanup.take();
                    }
                }
            }
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            let _ = (app_handle, event);
        });
}
